import Foundation
import Observation

/// The electronics workspace: one viaform-pcb project seen as a schematic or as a board.
/// The flow is the KiCad one: place parts and wire pins in the schematic, update the board,
/// place footprints, route the airwires, check the rules, export a `.kicad_pcb`.
@Observable
final class PCBModel {
    enum Sheet: String, CaseIterable { case schematic = "Schematic", board = "Board" }

    enum Tool: Equatable {
        case select
        case place(String)
        case wire
        case route
        /// Click points of a board outline polygon; Return or a double click closes it.
        case outline
        /// Click to place a round cutout of `cutoutRadius`.
        case cutout
        /// Click points of a copper zone on `layer` for `zoneNet`.
        case zone
    }

    /// The fabrication files `exportFabrication` can write.
    enum PCBOutput: String, CaseIterable, Hashable {
        case gerber, drill, placement, bom, kicad
    }

    private(set) var engine: PCBEngine
    var project: PCBProject?
    var checks: PCBChecks?
    /// The window's design, set by `ProjectFiles.register`: the checks' evidence goes to its compat model.
    @ObservationIgnored weak var compatDesign: DesignModel?
    @ObservationIgnored private var lastEvidence = ""
    var revision = 0
    /// The PCB revision the 3D design's board was built from; nil when it was never sent.
    var linkedRevision: Int?
    var undoCount = 0
    var redoCount = 0
    var sheet: Sheet = .schematic
    var tool: Tool = .select { didSet { pending = nil; if tool != oldValue { draft = [] } } }
    /// The polygon being drawn with the outline or zone tool, in millimetres.
    var draft: [PCBPoint] = []
    var zoneNet: Int?
    var zoneSettings = PCBZoneSettings(clearance: 0.2, thermalGap: 0.5, spokeWidth: 0.5, minWidth: 0.25)
    var cutoutRadius = 1.6
    /// The running autoroute, polled every 0.1 s; nil when none runs.
    var routing: PCBRouteStatus?
    var layer = "F.Cu"
    var trackWidth = 0.4
    var selection: Int?
    /// The first pin of a wire, or the first pad of a route, waiting for the second click.
    var pending: (object: Int, pin: String)?
    var message: String?
    var messageIsError = false

    static let partKinds = ["resistor", "capacitor", "led", "connector"]

    init(sample: Bool = false) {
        engine = PCBEngine(sample: sample)
        refresh()
    }

    func refresh() {
        if let i = engine.inspect() {
            project = i.project
            revision = i.revision
            undoCount = i.history.undo
            redoCount = i.history.redo
        }
        checks = engine.checks()
        if compatDesign != nil {
            nonisolated(unsafe) weak var owner = self
            Task { @MainActor in owner?.recordEvidence() }
        }
    }

    /// The board's ERC and DRC reply as evidence for the board item (VF-42). The engine derives the
    /// result and the numbers; an unchanged reply is not sent twice, and with no board item (or
    /// nothing saved yet) nothing is recorded. The board's version is the one in the saved file,
    /// so a board with unsaved edits records nothing (the save sends it again).
    @MainActor func recordEvidence() {
        guard let design = compatDesign, let c = checks else { return }
        let compat = CompatModel.of(design)
        guard let board = compat.firstItem(kind: "board"), !ProjectFiles.unsaved(design).board else { return }
        func list(_ f: [PCBChecks.Finding]) -> [[String: Any]] {
            f.map { ["code": $0.code, "message": $0.message, "severity": $0.severity] }
        }
        let reply: [String: Any] = ["erc": list(c.erc), "drc": list(c.drc)]
        let key = board + String(decoding: (try? JSONSerialization.data(withJSONObject: reply, options: [.sortedKeys])) ?? Data(), as: UTF8.self)
        guard key != lastEvidence else { return }
        lastEvidence = key
        Task { await compat.addEvidence([["check": "pcb.checks", "items": [board], "checks": reply]], quiet: true) }
    }

    @discardableResult
    func run(_ id: String, _ params: [String: Any] = [:]) -> Any? {
        do {
            let r = try engine.execute(id, params)
            message = nil
            refresh()
            return r
        } catch {
            message = error.localizedDescription
            messageIsError = true
            return nil
        }
    }

    func undo() { run("undo") }
    func redo() { run("redo") }

    // MARK: Lookups

    var nets: [Int: String] { Dictionary(uniqueKeysWithValues: (project?.nets ?? []).map { ($0.id, $0.name) }) }

    func component(_ id: Int) -> PCBComponent? { project?.components.first { $0.id == id } }
    func footprint(_ id: Int) -> PCBFootprint? { project?.board.footprints.first { $0.id == id } }

    /// The schematic pin nearest to `p`, within `radius` millimetres.
    func pin(near p: PCBPoint, radius: Double) -> (PCBComponent, PCBPin)? {
        var best: (PCBComponent, PCBPin, Double)?
        for c in project?.components ?? [] {
            for pin in c.pins {
                let d = c.pinPosition(pin).distance(to: p)
                if d < radius, d < (best?.2 ?? .infinity) { best = (c, pin, d) }
            }
        }
        return best.map { ($0.0, $0.1) }
    }

    /// The board pad nearest to `p`, within its own radius plus `slack`.
    func pad(near p: PCBPoint, slack: Double) -> (PCBFootprint, PCBPad)? {
        var best: (PCBFootprint, PCBPad, Double)?
        for f in project?.board.footprints ?? [] {
            for pad in f.pads {
                let d = f.padPosition(pad).distance(to: p)
                if d < pad.diameter / 2 + slack, d < (best?.2 ?? .infinity) { best = (f, pad, d) }
            }
        }
        return best.map { ($0.0, $0.1) }
    }

    /// The object under `p` on the current sheet: a component body or a footprint.
    func object(at p: PCBPoint) -> Int? {
        switch sheet {
        case .schematic:
            return project?.components.min { $0.position.distance(to: p) < $1.position.distance(to: p) }
                .flatMap { $0.position.distance(to: p) < 6 ? $0.id : nil }
        case .board:
            return project?.board.footprints.min { $0.position.distance(to: p) < $1.position.distance(to: p) }
                .flatMap { $0.position.distance(to: p) < 5 ? $0.id : nil }
        }
    }

    // MARK: Clicks

    /// One click on the sheet, in millimetres.
    func click(at p: PCBPoint, scale: Double) {
        let slack = 8 / max(scale, 0.01)
        switch tool {
        case .select:
            selection = object(at: p)
        case let .place(kind):
            let snapped = PCBPoint(x: (p.x / 2.54).rounded() * 2.54, y: (p.y / 2.54).rounded() * 2.54)
            if let r = run("component.add", ["kind": kind, "position": ["x": snapped.x, "y": snapped.y]]) as? [String: Any],
               let id = (r["result"] as? [String: Any])?["id"] as? Int { selection = id }
        case .wire:
            guard let (c, pin) = pin(near: p, radius: max(slack, 1.5)) else { return }
            if let first = pending {
                if first.object != c.id || first.pin != pin.number {
                    run("wire.connect", ["from": ["component": first.object, "pin": first.pin], "to": ["component": c.id, "pin": pin.number]])
                }
                pending = nil
            } else {
                pending = (c.id, pin.number)
            }
        case .outline, .zone:
            draft.append(PCBPoint(x: (p.x * 100).rounded() / 100, y: (p.y * 100).rounded() / 100))
        case .cutout:
            addCutout(at: p)
        case .route:
            guard let (f, pad) = pad(near: p, slack: slack) else { return }
            if let first = pending {
                if first.object != f.id || first.pin != pad.number {
                    run("track.route", ["from": ["footprint": first.object, "pad": first.pin], "to": ["footprint": f.id, "pad": pad.number],
                                        "width": trackWidth, "layer": layer])
                }
                pending = nil
            } else {
                pending = (f.id, pad.number)
            }
        }
    }

    /// Ends a drag of the selected part: components on the schematic, footprints on the board.
    func move(_ id: Int, to p: PCBPoint) {
        let at = ["x": (p.x * 100).rounded() / 100, "y": (p.y * 100).rounded() / 100]
        run(sheet == .schematic ? "component.move" : "footprint.move", ["id": id, "position": at])
    }

    func rotateSelection() {
        guard let id = selection else { return }
        if sheet == .schematic, let c = component(id) {
            run("component.rotate", ["id": id, "degrees": (c.rotation + 90).truncatingRemainder(dividingBy: 360)])
        } else if let f = footprint(id) {
            run("footprint.rotate", ["id": id, "degrees": (f.rotation + 90).truncatingRemainder(dividingBy: 360)])
        }
    }

    func deleteSelection() {
        guard let id = selection else { return }
        run("object.delete", ["id": id])
        selection = nil
    }

    /// Schematic to board: footprints for new parts, nets onto pads.
    func updateBoard() {
        run("board.sync")
        sheet = .board
    }

    // MARK: Board shape, rules, classes, values, zones (one engine command each)

    private func points(_ ps: [PCBPoint]) -> [[String: Double]] { ps.map { ["x": $0.x, "y": $0.y] } }

    /// Closes the drawn polygon: the board outline, or a zone on `layer` for `zoneNet`.
    func finishPolygon() {
        guard draft.count >= 3 else { message = String(localized: "A polygon needs at least three points"); messageIsError = true; return }
        let ps = points(draft)
        switch tool {
        case .zone:
            guard let net = zoneNet ?? project?.nets.first?.id else { message = String(localized: "Pick a net for the zone"); messageIsError = true; return }
            if run("zone.add", ["net": net, "layer": layer, "points": ps, "clearance": zoneSettings.clearance, "thermal_gap": zoneSettings.thermalGap,
                                "spoke_width": zoneSettings.spokeWidth, "min_width": zoneSettings.minWidth]) != nil { draft = [] }
        default:
            if run("board.outline.set", ["points": ps]) != nil { draft = [] }
        }
    }

    /// Drops the polygon being drawn; nothing runs.
    func cancelPolygon() { draft = [] }

    func addCutout(at p: PCBPoint) {
        run("board.cutout.add", ["center": ["x": (p.x * 100).rounded() / 100, "y": (p.y * 100).rounded() / 100], "radius": cutoutRadius])
    }

    func setRules(_ values: [String: Double]) { run("rules.set", values) }

    func defineNetClass(name: String, clearance: Double, trackWidth: Double) {
        run("netclass.set", ["name": name, "clearance": clearance, "track_width": trackWidth])
    }

    /// `className` nil puts the net back on the default class.
    func setNetClass(net: Int, className: String?) {
        var p: [String: Any] = ["net": net]
        if let c = className { p["class"] = c }
        run("net.set_class", p)
    }

    func setValue(component: Int, value: String) { run("component.set", ["id": component, "value": value]) }

    func fillZones() { run("zone.fill") }

    // MARK: Autoroute job

    /// Routes a copy of the board off the main thread, then lands it as one undo step. With a
    /// pipeline handle the run also shows in the jobs list, whose Stop cancels it.
    func autoroute(flow: OpaquePointer?, params: [String: Any] = [:]) {
        do {
            try engine.routeStart(flow: flow, params)
        } catch {
            message = error.localizedDescription
            messageIsError = true
            return
        }
        routing = engine.routePoll()
        message = nil
        // The model lives on the main thread (the views and the self tests drive it from there);
        // the poll runs there too, so the reference crosses no thread. The loop belongs to this
        // engine: once `newProject` or `loadSample` replaced it, the loop ends without a word.
        nonisolated(unsafe) weak var owner = self
        let routed = engine
        Task { @MainActor in
            while let self = owner, self.engine === routed, let st = routed.routePoll() {
                self.routing = st
                if st.state == "running" {
                    try? await Task.sleep(for: .milliseconds(100))
                    continue
                }
                self.landRoute(st, on: routed)
                return
            }
        }
    }

    /// Takes a finished, cancelled or failed route off `engine` (the current one by default).
    /// A poll from an engine that was replaced meanwhile is ignored.
    func landRoute(_ st: PCBRouteStatus, on routed: PCBEngine? = nil) {
        guard routed.map({ $0 === engine }) ?? true else { return }
        do {
            let r = try engine.routeFinish() as? [String: Any]
            refresh()
            switch st.state {
            case "done":
                let routed = r?["routed"] as? Int ?? 0, total = r?["connections"] as? Int ?? 0
                message = String(localized: "Routed \(routed) of \(total)")
                messageIsError = routed < total
            case "cancelled":
                message = String(localized: "Routing stopped; the board is unchanged")
                messageIsError = false
            default:
                message = st.error ?? String(localized: "Routing failed")
                messageIsError = true
            }
        } catch {
            refresh()
            message = error.localizedDescription
            messageIsError = true
        }
        routing = nil
    }

    func cancelRoute() { engine.routeCancel() }

    /// Puts in `next` in place of the engine: a running route of the old board is stopped and
    /// forgotten, so its poll loop ends and its plan never lands.
    private func replaceEngine(_ next: PCBEngine) {
        if routing != nil { engine.routeCancel() }
        routing = nil
        engine = next
    }

    /// Writes the chosen fabrication files into `dir`. Answers the files written.
    @discardableResult
    func exportFabrication(to dir: URL, outputs: Set<PCBOutput> = Set(PCBOutput.allCases)) -> [URL] {
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let name = Self.fileSafe((project?.name).flatMap { $0.isEmpty ? nil : $0 } ?? "board")
        var written: [URL] = []
        var failed: [String] = []
        for o in PCBOutput.allCases where outputs.contains(o) {
            let (id, params): (String, [String: Any]) = switch o {
            case .gerber: ("export.gerber", ["dir": dir.path])
            case .drill: ("export.drill", ["dir": dir.path])
            case .placement: ("export.pnp", ["path": dir.appendingPathComponent("\(name)-pos.csv").path])
            case .bom: ("export.bom", ["path": dir.appendingPathComponent("\(name)-bom.csv").path])
            case .kicad: ("file.export_kicad", ["path": dir.appendingPathComponent("\(name).kicad_pcb").path])
            }
            do {
                let reply = try engine.execute(id, params)
                // The Gerber and drill calls answer the files they wrote; the others write `path`.
                if let files = ((reply as? [String: Any])?["result"] as? [String: Any])?["files"] as? [String] {
                    written += files.map { dir.appendingPathComponent($0) }
                } else if let path = params["path"] as? String {
                    written.append(URL(fileURLWithPath: path))
                }
            } catch { failed.append(error.localizedDescription) }
        }
        // Overwritten files count too: the count is what this export wrote, not what is new.
        var seen = Set<String>()
        written = written.filter { seen.insert($0.standardizedFileURL.path).inserted }
        if failed.isEmpty {
            message = String(localized: "Exported \(written.count) fabrication files")
            messageIsError = false
        } else {
            message = failed.joined(separator: "; ")
            messageIsError = true
        }
        return written
    }

    /// `name` as one file name: path separators and characters fabs reject become `_`.
    static func fileSafe(_ name: String) -> String {
        let bad = CharacterSet(charactersIn: "/\\:*?\"<>|,").union(.controlCharacters)
        let safe = String(name.unicodeScalars.map { bad.contains($0) ? "_" : Character($0) })
        let trimmed = safe.trimmingCharacters(in: .whitespaces)
        return trimmed.isEmpty || trimmed.hasPrefix(".") ? "board" + trimmed : trimmed
    }

    func newProject() {
        replaceEngine(PCBEngine())
        selection = nil
        tool = .select
        sheet = .schematic
        refresh()
    }

    func loadSample() {
        replaceEngine(PCBEngine(sample: true))
        selection = nil
        refresh()
    }

    func open(_ url: URL) { run("file.open", ["path": url.path]); sheet = .schematic }
    func save(to url: URL) { if run("file.save", ["path": url.path]) != nil { message = "Saved \(url.lastPathComponent)"; messageIsError = false } }
    func exportKiCad(to url: URL) {
        if run("file.export_kicad", ["path": url.path]) != nil { message = "Exported \(url.lastPathComponent)"; messageIsError = false }
    }

    /// The 3D board exists but was built from an older revision.
    var boardOutOfDate: Bool { linkedRevision.map { $0 != revision } ?? false }

    var findings: [PCBChecks.Finding] { (checks?.erc ?? []) + (checks?.drc ?? []) }
}
