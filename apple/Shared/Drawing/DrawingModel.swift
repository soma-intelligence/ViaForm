import CoreGraphics
import Foundation
import Observation

/// A dimension, annotation or balloon whose references are gone (drawn red until reattached or
/// deleted), found only through a name worked out from geometry, or a view whose body is gone
/// from the design (it keeps its last lines): the Review list.
struct Orphan: Equatable, Identifiable, Sendable {
    /// The owner: `dim:d3`, `annot:a2`, `balloon:b1`, `view:v1`.
    var id: String
    var kind = "dim"
    var why = ""
    var lastValue: String?

    /// The item's own id (`d3`).
    var item: String { id.split(separator: ":", maxSplits: 1).last.map(String.init) ?? id }
    /// Only dimensions take new references; the others are deleted and placed again. A view
    /// comes back by itself when its body does (undo in the design), so it has no Reattach.
    var canReattach: Bool { kind == "dim" }
    var isView: Bool { kind == "view" }
    /// The row's name in Review: "View v1", "Dimension d3".
    var title: String {
        switch kind {
        case "view": String(localized: "View \(item)")
        case "annot": String(localized: "Annotation \(item)")
        case "balloon": String(localized: "Balloon \(item)")
        default: String(localized: "Dimension \(item)")
        }
    }
    /// The row's SF Symbol.
    var symbol: String {
        switch kind {
        case "view": "rectangle.dashed"
        case "annot": "text.bubble"
        case "balloon": "circle.dashed"
        default: "ruler"
        }
    }
    /// What Delete says: a view goes with its dimensions and annotations.
    var deleteTitle: String { isView ? String(localized: "Delete View") : String(localized: "Delete") }
}

/// A sheet of the open drawing as the browser and the sheet strip list it.
struct DrawingSheetInfo: Equatable, Identifiable, Sendable {
    var id: String
    var name: String
    var size: String
    var views: [String]
}

/// The drawing of one design window: Drawing is a document mode over the design (File > New
/// Drawing on the Mac, Create Drawing on a body on the iPad), not a stage. One model per design,
/// found with `of(_:)`; the engine holds the document, this model what the workspace shows.
@Observable
@MainActor
final class DrawingModel {
    private final class Slot {
        weak var design: DesignModel?
        let model: DrawingModel
        init(_ d: DesignModel, _ m: DrawingModel) { design = d; model = m }
    }
    private static var registry: [ObjectIdentifier: Slot] = [:]

    /// The drawing model of `design`, made on first use.
    static func of(_ design: DesignModel) -> DrawingModel {
        registry = registry.filter { $0.value.design != nil }
        if let s = registry[ObjectIdentifier(design)] { return s.model }
        let m = DrawingModel(design: design)
        registry[ObjectIdentifier(design)] = Slot(design, m)
        return m
    }

    /// The drawing model of `design` when one was made.
    static func existing(_ design: DesignModel) -> DrawingModel? { registry[ObjectIdentifier(design)]?.model }

    @ObservationIgnored weak var design: DesignModel?
    /// The shown drawing's engine; a new one when the model starts over (`reset`).
    @ObservationIgnored private(set) var engine = DrawingEngine()
    @ObservationIgnored private var revision: Int?
    /// The other drawings the opened project holds, each in an engine of its own, written back
    /// with the shown one at save so none is lost.
    @ObservationIgnored private(set) var others: [DrawingEngine] = []
    /// The project whose drawings could not be read, and why: a save over it is refused, so
    /// its drawings stay in the file.
    @ObservationIgnored var unreadable: (path: String, reason: String)?
    /// The shown document as last read (`drawing.get`), to tell an edit from a no-op.
    @ObservationIgnored private var lastDoc: Data?

    var isOpen = false
    var name = "Drawing"
    var sheets: [DrawingSheetInfo] = []
    var sheetID: String?
    var scene: SheetScene?
    var selection: Set<String> = []
    var tool: DrawingTool = .select { didSet { if tool != oldValue { armTool() } } }
    var machine = ToolMachine()
    var message: String?
    var messageIsError = false
    var orphans: [Orphan] = []
    /// The dimension, annotation or balloon selected on the sheet (`dim:d2`), for its card.
    var selectedItem: String?
    /// The orphan dimension being reattached: edges clicked go to `reattachPicks`.
    var reattaching: Orphan?
    private(set) var reattachPicks: [EdgeRef] = []
    /// The parts list rows of the project BOM. The window sets it from its BOM; without one, a
    /// row per shown body (part = body name, qty 1).
    @ObservationIgnored var bomRows: (() -> [[String: Any]])?
    /// Bodies the drawing was made for (Create Drawing on a body); empty for every shown body.
    var bodies: [String] = []
    /// Projection and standard, for the browser's Document Settings.
    var projection = "first"
    var standard = "iso"
    var units = "mm"
    /// True once a drawing exists in the engine (made or opened).
    private(set) var hasDocument = false
    /// Bumped by every change to the drawings (an edit, undo, redo, a new drawing or sheet):
    /// the project's "edited" mark counts it (`ProjectFiles.Marks`).
    private(set) var editRevision = 0
    /// Steps the engine can undo and redo (Command-Z while the drawing is open).
    private(set) var undoDepth = 0
    private(set) var redoDepth = 0
    var canUndo: Bool { hasDocument && undoDepth > 0 }
    var canRedo: Bool { hasDocument && redoDepth > 0 }
    /// Every drawing the project's save writes: the shown one, then the others.
    var documentEngines: [DrawingEngine] { (hasDocument ? [engine] : []) + others }
    /// A background update of the views is running ("Updating views 3 of 7" in `updateLabel`).
    private(set) var isUpdating = false
    private(set) var updateLabel = ""
    @ObservationIgnored private var job: DrawingUpdateJob?
    @ObservationIgnored private var pollTask: Task<Void, Never>?

    init(design: DesignModel) {
        self.design = design
    }

    /// Opens the drawing workspace: a new A3 drawing the first time, the same drawing after.
    /// Create Drawing on other bodies adds a sheet for them to the open drawing (nothing drawn
    /// is replaced).
    func open(bodies: [String] = []) {
        if !hasDocument {
            self.bodies = bodies
            do {
                try engine.call("drawing.new", ["name": bodies.first ?? String(localized: "Drawing")], design: nil)
                hasDocument = true
                undoDepth = 0
                redoDepth = 0
                editRevision += 1
            } catch {
                say(error)
                return
            }
            sheetID = nil
        } else if !bodies.isEmpty && bodies != self.bodies {
            self.bodies = bodies
            isOpen = true
            if let id = run("sheet.add", ["name": bodies.joined(separator: ", ")])?["sheet"] as? String {
                show(sheet: id)
                say(String(localized: "Added a sheet for \(bodies.joined(separator: ", ")) to the open drawing"))
            }
            return
        }
        isOpen = true
        reload()
    }

    func close() {
        isOpen = false
        tool = .select
    }

    /// Starts over with no drawing (a new design, or a project opened over this one): the
    /// shown drawing, the others and their undo go; the next save writes none of them.
    func reset() {
        job?.cancel()
        job = nil
        pollTask?.cancel()
        pollTask = nil
        isUpdating = false
        updateLabel = ""
        engine = DrawingEngine()
        others = []
        unreadable = nil
        lastDoc = nil
        hasDocument = false
        isOpen = false
        tool = .select
        name = "Drawing"
        sheets = []
        sheetID = nil
        scene = nil
        selection = []
        selectedItem = nil
        reattaching = nil
        reattachPicks = []
        orphans = []
        bodies = []
        revision = nil
        message = nil
        undoDepth = 0
        redoDepth = 0
        editRevision += 1
    }

    /// Undo and Redo of the drawing (Command-Z while it is open).
    func undo() { step("undo") }
    func redo() { step("redo") }

    private func step(_ op: String) {
        guard op == "undo" ? canUndo : canRedo else { return }
        guard run(op) != nil else { return }
        if op == "undo" { undoDepth -= 1; redoDepth += 1 } else { redoDepth -= 1; undoDepth += 1 }
        editRevision += 1
    }

    /// Ops that only read: they never make an undo step (the engine's `reads_only`).
    private static let readOnly: Set<String> = ["drawing.get", "commands", "orphans", "sheet.scene", "sheet.pick", "export.pdf",
                                                "export.dxf", "save", "list", "undo", "redo", "update"]

    /// Runs one engine command and refreshes the sheet. False (and the message) on an error.
    @discardableResult
    func run(_ op: String, _ params: [String: Any] = [:]) -> [String: Any]? {
        do {
            let before = lastDoc
            let r = try engine.call(op, params, design: design)
            message = nil
            reload()
            if !Self.readOnly.contains(op), lastDoc != before {
                // The engine kept one undo step (it keeps 200).
                undoDepth = min(undoDepth + 1, 200)
                redoDepth = 0
                editRevision += 1
            }
            return r
        } catch {
            say(error)
            return nil
        }
    }

    /// Recomputes the views in the background when the design moved since the last look. A
    /// running update is stopped first; the sheet keeps showing the last good views meanwhile.
    func syncRevision() {
        guard hasDocument, let design else { return }
        let now = design.snapshot.revision
        guard revision != now else { return }
        revision = now
        job?.cancel()
        pollTask?.cancel()
        do {
            job = try engine.startUpdate(design: design)
        } catch {
            job = nil
            isUpdating = false
            say(error)
            return
        }
        isUpdating = true
        updateLabel = String(localized: "Updating views")
        pollTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                guard let self, !self.pollUpdate() else { return }
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }

    /// One look at the running update: progress into `updateLabel`, and once it ended, the views
    /// taken in (or the last good ones kept). True when no update is running any more.
    @discardableResult
    func pollUpdate() -> Bool {
        guard let job else { isUpdating = false; return true }
        let p = job.poll()
        if p.total > 0 && p.finished == nil {
            updateLabel = String(localized: "Updating views \(min(p.done + 1, p.total)) of \(p.total)")
        }
        guard let finished = p.finished else { return false }
        self.job = nil
        isUpdating = false
        updateLabel = ""
        do {
            try engine.finishUpdate(job)
            message = nil
            reload()
        } catch let e as DrawingError where e.code == "cancelled" || finished == "cancelled" {
            // Stopped: the views show the last update; the next design change starts again.
            revision = nil
            message = String(localized: "Update stopped: the views show the last update")
            messageIsError = false
        } catch {
            say(error)
        }
        return true
    }

    /// Stop: ends the running update; the sheet keeps the last good views.
    func stopUpdate() {
        job?.cancel()
    }

    /// Waits for the running update (self tests and scripts): polls until it ends or `timeout`.
    func waitForUpdate(timeout: TimeInterval = 60) {
        let end = Date().addingTimeInterval(timeout)
        while !pollUpdate() && Date() < end { Thread.sleep(forTimeInterval: 0.01) }
    }

    /// Reads the document and the shown sheet back from the engine.
    func reload() {
        guard hasDocument else { return }
        do {
            let r = try engine.call("drawing.get", design: nil)
            let d = r["drawing"] as? [String: Any] ?? [:]
            lastDoc = try? JSONSerialization.data(withJSONObject: d, options: [.sortedKeys])
            name = d["name"] as? String ?? name
            projection = d["projection"] as? String ?? projection
            standard = d["standard"] as? String ?? standard
            units = d["units"] as? String ?? units
            sheets = (d["sheets"] as? [[String: Any]] ?? []).map { s in
                DrawingSheetInfo(id: s["id"] as? String ?? "", name: s["name"] as? String ?? "",
                                 size: s["size"] as? String ?? "", views: (s["views"] as? [[String: Any]] ?? []).compactMap { $0["id"] as? String })
            }
            if sheetID == nil || !sheets.contains(where: { $0.id == sheetID }) { sheetID = sheets.first?.id }
            guard let sheetID else { scene = nil; return }
            scene = try engine.decode(SheetScene.self, "sheet.scene", ["sheet": sheetID], design: design)
            let listed = (try? engine.callAny("orphans", design: nil)) as? [[String: Any]] ?? []
            orphans = listed.map { o in
                let last: String? = (o["last_value"] as? Double).map { $0.formatted(.number.precision(.fractionLength(0...3))) } ?? o["last_value"] as? String
                return Orphan(id: o["owner"] as? String ?? "", kind: o["kind"] as? String ?? "dim", why: o["why"] as? String ?? "", lastValue: last)
            }
            selection = selection.filter { id in scene?.views.contains { $0.id == id } ?? false }
            machine.sheet = sheetID
        } catch {
            say(error)
        }
    }

    /// Shows another sheet.
    func show(sheet id: String) {
        sheetID = id
        selection = []
        reload()
    }

    /// A click on the sheet at `p` (paper mm) with the armed tool.
    func click(at p: CGPoint) {
        if reattaching != nil {
            if let r = pickEdge(at: p)?.ref { reattachPicks.append(r) }
            if reattachPicks.count >= 2 { finishReattach() } else { say(String(localized: "Click the next edge, or Return to reattach to one")) }
            return
        }
        var hit = PickHit(view: scene?.view(at: p), owner: nil)
        if tool.picksEdges, let e = pickEdge(at: p) { hit = e }
        if tool == .select {
            selectedItem = scene?.owner(at: p, prefixes: ["dim:", "annot:", "balloon:", "table:"])
            selection = selectedItem == nil ? (hit.view.map { [$0] } ?? []) : []
            return
        }
        apply(machine.click(at: p, hit: hit))
    }

    /// The nearest edge under `p` (paper mm), with its shape, as `sheet.pick` answers it.
    func pickEdge(at p: CGPoint, tolerance: Double = 1.5) -> PickHit? {
        guard let sheetID else { return nil }
        guard let r = try? engine.call("sheet.pick", ["sheet": sheetID, "at": [Double(p.x), Double(p.y)], "tolerance_mm": tolerance], design: design),
              let hit = (r["hits"] as? [[String: Any]])?.first(where: { $0["kind"] as? String == "edge" }),
              let ref = hit["ref"] as? [String: Any], let body = ref["body"] as? String, let edge = ref["edge"] as? String, let view = ref["view"] as? String else { return nil }
        return PickHit(view: view, owner: hit["owner"] as? String, ref: EdgeRef(body: body, edge: edge, view: view), shape: hit["shape"] as? String, dir: hit["dir"] as? [Double])
    }

    /// Return or a double click with the armed tool: ends a section line, a boundary, an ordinate
    /// or chain pick, or a reattach to one edge.
    func finishTool() {
        if reattaching != nil { finishReattach(); return }
        apply(machine.finish())
    }

    /// Review: Reattach starts picking new edges for the orphan dimension.
    func reattach(_ o: Orphan) {
        guard o.canReattach else { return }
        reattaching = o
        reattachPicks = []
        tool = .select
        say(String(localized: "Click the edges the dimension measures now"))
    }

    private func finishReattach() {
        guard let o = reattaching else { return }
        let refs = reattachPicks.map(\.json)
        reattaching = nil
        reattachPicks = []
        guard !refs.isEmpty else { say(String(localized: "Reattach cancelled")); return }
        if run("dim.reattach", ["dim": o.item, "refs": refs]) != nil { say(String(localized: "Dimension reattached")) }
    }

    /// Review: Select shows an orphan view's sheet with the view selected.
    func reveal(_ o: Orphan) {
        guard o.isView, let s = sheets.first(where: { $0.views.contains(o.item) }) else { return }
        if s.id != sheetID { show(sheet: s.id) }
        selection = [o.item]
    }

    /// Review: Delete removes the orphan's dimension, annotation, balloon or view.
    func delete(_ o: Orphan) {
        switch o.kind {
        case "view":
            run("view.delete", ["view": o.item])
            selection.remove(o.item)
        case "annot": run("annot.delete", ["annot": o.item])
        case "balloon": run("balloon.delete", ["balloon": o.item])
        default: run("dim.delete", ["dim": o.item])
        }
        if selectedItem == o.id { selectedItem = nil }
    }

    /// The tolerance of the selected dimension, or of the next ones when none is selected.
    func setTolerance(_ tol: [String: Any]?) {
        machine.tolerance = tol
        if let id = selectedItem, id.hasPrefix("dim:"), let tol {
            run("dim.edit", ["dim": String(id.dropFirst(4)), "tol": tol])
        }
    }

    /// Renumbers the balloons of the shown sheet's first parts list, clockwise from the top.
    func renumberBalloons() {
        guard let t = tableIDs.first else { return }
        run("balloon.renumber", ["table": t])
    }

    /// The parts lists on the shown sheet.
    var tableIDs: [String] {
        guard let d = try? engine.call("drawing.get", design: nil)["drawing"] as? [String: Any],
              let s = (d["sheets"] as? [[String: Any]])?.first(where: { $0["id"] as? String == sheetID }) else { return [] }
        return (s["tables"] as? [[String: Any]] ?? []).compactMap { $0["id"] as? String }
    }

    /// The rows the Table tool lists: the window's BOM, else one row per shown body.
    func currentBomRows() -> [[String: Any]] {
        if let rows = bomRows?(), !rows.isEmpty { return rows }
        var names: [String] = []
        for m in design?.scene.meshes ?? [] where !names.contains(m.body) { names.append(m.body) }
        return names.enumerated().map { i, n in ["item": i + 1, "part": n, "qty": 1, "bodies": [n]] }
    }

    /// A Pencil stroke (paper mm) with a stroke tool.
    func stroke(_ pts: [CGPoint]) {
        guard let first = pts.first else { return }
        apply(machine.stroke(pts, hit: PickHit(view: scene?.view(at: first), owner: nil)))
    }

    private func apply(_ step: ToolStep) {
        switch step {
        case .needMore(let hint):
            message = hint
            messageIsError = false
        case .cancel:
            tool = .select
        case .command(let op, let params):
            guard let r = run(op, params) else { return }
            if let v = r["view"] as? String { selection = [v] }
            if let d = r["dim"] as? String { selectedItem = "dim:\(d)" }
            // Projected views and dimensions keep their tool armed for the next one (Fusion).
            if op != "view.projected" && op != "dim.add" { tool = .select }
        }
    }

    /// Moves the selected view to `p` (aligned children follow along their axis).
    func moveSelected(to p: CGPoint) {
        guard let v = selection.first else { return }
        run("view.move", ["view": v, "at": [Double(p.x), Double(p.y)]])
    }

    func deleteSelected() {
        for v in selection { run("view.delete", ["view": v, "with_children": true]) }
        selection = []
    }

    /// Writes a PDF of every sheet to `url`.
    func exportPDF(to url: URL) { if run("export.pdf", ["path": url.path]) != nil { say(String(localized: "Saved \(url.lastPathComponent)")) } }

    /// Writes a DXF of the shown sheet to `url`.
    func exportDXF(to url: URL) {
        guard let sheetID else { return }
        if run("export.dxf", ["sheet": sheetID, "path": url.path]) != nil { say(String(localized: "Saved \(url.lastPathComponent)")) }
    }

    private func armTool() {
        machine.tool = tool
        machine.sheet = sheetID
        machine.parent = [.projectedView, .sectionView, .detailView, .partialView].contains(tool) ? selection.first : nil
        machine.reset()
        if tool == .baseView, !bodies.isEmpty { machine.baseParams["bodies"] = bodies }
        if tool == .bomTable { machine.bomRows = currentBomRows() }
        if tool != .select { selectedItem = nil }
        message = machine.hint.isEmpty ? nil : machine.hint
        messageIsError = false
    }

    func say(_ error: Error) {
        message = (error as? DrawingError)?.message ?? error.localizedDescription
        messageIsError = true
    }

    func say(_ text: String) {
        message = text
        messageIsError = false
    }

    /// `--drawing-demo`: waits for the loaded design to settle (a sample project opens after the
    /// window), then draws the demo sheet.
    func demoWhenLoaded() async {
        guard ProcessInfo.processInfo.arguments.contains("--drawing-demo"), let design else { return }
        let want = ProcessInfo.processInfo.arguments.first { $0.hasPrefix("--drawing-demo-bodies=") }?.split(separator: "=").last.map { String($0.split(separator: ",")[0]) }
        var last = -1, still = 0
        for _ in 0..<300 {
            let meshes = design.scene.meshes
            let ready = !meshes.isEmpty && (want == nil || meshes.contains { $0.body == want })
            still = ready && meshes.count == last ? still + 1 : 0
            last = meshes.count
            if still >= 10 { break }
            try? await Task.sleep(for: .milliseconds(100))
        }
        demo()
    }

    /// A demo sheet for screenshots (`--drawing-demo`): a base front view of every shown body (or
    /// of `--drawing-demo-bodies=A,B`) at a fitted scale, the views right of and under it, and an
    /// isometric view. `--drawing-demo-level=3` adds a section and a detail, `4` two dimensions and
    /// `5` a parts list on the title block with a balloon per listed body.
    func demo() {
        let args = ProcessInfo.processInfo.arguments
        func flag(_ name: String) -> String? { args.first { $0.hasPrefix("--\(name)=") }.map { String($0.dropFirst(name.count + 3)) } }
        let level = flag("drawing-demo-level").flatMap { Int($0) } ?? 1
        let only = flag("drawing-demo-bodies").map { $0.split(separator: ",").map(String.init) } ?? []
        open()
        guard let sheet = sheetID, let size = scene?.size else { return }
        var params: [String: Any] = ["sheet": sheet, "orientation": "front", "scale": "1:1", "at": [size.width * 0.3, size.height * (level >= 3 ? 0.55 : 0.62)]]
        if !only.isEmpty { params["bodies"] = only }
        guard let r = run("view.base", params),
              let base = r["view"] as? String, var box = scene?.views.first(where: { $0.id == base })?.rect else { return }
        // Four views share the sheet (more room kept when a section and a detail join them): the
        // largest preset scale that fits.
        let share = level >= 3 ? (0.22, 0.2) : (0.32, 0.3)
        let room = min(size.width * share.0 / max(box.width, 1), size.height * share.1 / max(box.height, 1))
        var scale = (1.0, "1:1")
        if room < 1, let pick = [(2.0, "1:2"), (5.0, "1:5"), (10.0, "1:10"), (20.0, "1:20")].first(where: { 1 / $0.0 <= room }) {
            scale = pick
            run("view.edit", ["view": base, "scale": pick.1])
            run("sheet.edit", ["sheet": sheet, "scale": pick.1])
            box = scene?.views.first(where: { $0.id == base })?.rect ?? box
        }
        // Place each view, then slide it so a 15 mm gap separates it from the base view.
        func placed(_ at: [Double]) -> (String, CGRect)? {
            guard let v = run("view.projected", ["parent": base, "at": at])?["view"] as? String,
                  let r = scene?.views.first(where: { $0.id == v })?.rect else { return nil }
            return (v, r)
        }
        var right = box.maxX + 60, below = box.minY - 60
        if let (v, r) = placed([box.midX + max(box.width, 20) + 40, box.midY]) {
            right = box.maxX + 15 + r.width / 2
            run("view.move", ["view": v, "at": [right, box.midY]])
        }
        if let (v, r) = placed([box.midX, box.midY - max(box.height, 20) - 40]) {
            below = box.minY - 15 - r.height / 2
            run("view.move", ["view": v, "at": [box.midX, below]])
        }
        // Diagonal from the base view (more than 30 degrees off both axes), so it is isometric.
        // then slid clear of the right and the lower views.
        if let (v, r) = placed([right, min(below, box.midY - (right - box.midX))]) {
            let views = scene?.views.filter { $0.id != v } ?? []
            let x = (views.map(\.rect.maxX).max() ?? box.maxX) + 15 + r.width / 2
            run("view.move", ["view": v, "at": [x, min(below, box.minY - r.height / 2)]])
        }
        if level >= 3 {
            // Section A-A along the base view's middle, above it; detail B on its lower right corner.
            let y = Double(box.midY)
            let line: [[Double]] = [[Double(box.minX) - 5, y], [Double(box.maxX) + 5, y]]
            if let v = run("view.section", ["parent": base, "line": line, "at": [Double(box.midX), Double(box.maxY) + 20 + Double(box.height) / 2]])?["view"] as? String,
               let r = scene?.views.first(where: { $0.id == v })?.rect {
                run("view.move", ["view": v, "at": [Double(box.midX), Double(box.maxY) + 15 + Double(r.height) / 2]])
            }
            let radius = max(4, min(box.width, box.height) * 0.18)
            let detail = ["1:1": "2:1", "1:2": "1:1", "1:5": "2:5", "1:10": "1:5", "1:20": "1:10"][scale.1] ?? "2:1"
            run("view.detail", ["parent": base, "centre": [Double(box.maxX), Double(box.minY)], "radius_mm": Double(radius),
                                "at": [size.width * 0.84, size.height * 0.7], "scale": detail])
        }
        if level >= 4 {
            // Overall width under the base view, overall height on its left, when the edges are B-rep edges.
            func dim(_ a: CGPoint, _ b: CGPoint, at: [Double]) {
                guard let p = pickEdge(at: a), let q = pickEdge(at: b), p.ref != nil, q.ref != nil, p.ref != q.ref,
                      let kind = ToolMachine.inferKind([p, q]), let v = p.ref?.view else { return }
                run("dim.add", ["kind": kind.rawValue, "view": v, "refs": [p.ref!.json, q.ref!.json], "at": at])
            }
            dim(CGPoint(x: box.minX, y: box.midY), CGPoint(x: box.maxX, y: box.midY), at: [Double(box.midX), Double(box.minY) - 7])
            dim(CGPoint(x: box.midX, y: box.minY), CGPoint(x: box.midX, y: box.maxY), at: [Double(box.minX) - 9, Double(box.midY)])
        }
        if level >= 5 {
            // One edge per body found on a grid over the base view, a row and a balloon for each.
            var found: [(String, PickHit)] = []
            for j in 0...10 {
                for i in 0...14 where found.count < 8 {
                    let p = CGPoint(x: box.minX + box.width * Double(i) / 14, y: box.minY + box.height * Double(j) / 10)
                    if let h = pickEdge(at: p, tolerance: 1), let body = h.ref?.body, !found.contains(where: { $0.0 == body }) { found.append((body, h)) }
                }
            }
            let rows: [[String: Any]] = found.enumerated().map { i, f in ["item": i + 1, "part": f.0, "qty": 1, "bodies": [f.0]] }
            if !rows.isEmpty, let t = run("table.bom", ["sheet": sheet, "at": [size.width - 10 - 144, 30], "rows": rows])?["table"] as? String {
                for (i, f) in found.enumerated() {
                    // A column of balloons left of the view, 12 mm apart, from its top down.
                    let at = [Double(box.minX) - 24, Double(box.maxY) + 6 - Double(i) * 12]
                    run("balloon.add", ["view": base, "ref": f.1.ref!.json, "at": at])
                }
                run("balloon.renumber", ["table": t])
            }
        }
        selection = []
    }

    /// The document as saved in the project (`drawings/<id>.json`).
    func save(into url: URL) throws {
        guard hasDocument else { return }
        try engine.call("save", ["path": url.path], design: nil)
    }

    /// Every drawing saved in the project at `url` (`ids`, else all it lists): the first shown,
    /// the others kept for the next save. False when it holds none.
    @discardableResult
    func open(from url: URL, ids: [String]? = nil) throws -> Bool {
        let all = try ids ?? (engine.callAny("list", ["path": url.path], design: nil) as? [[String: Any]] ?? []).compactMap { $0["id"] as? String }
        guard let engines = try Self.openEngines(from: url, ids: all) else { return false }
        adopt(engines)
        return true
    }

    /// The drawings `ids` of the project at `url`, each in an engine of its own (the first is
    /// the one shown); nil when `ids` is empty. Reads files only, so it runs on any thread.
    struct Opened: @unchecked Sendable {
        let shown: DrawingEngine
        let others: [DrawingEngine]
    }

    nonisolated static func openEngines(from url: URL, ids: [String]) throws -> Opened? {
        guard let first = ids.first else { return nil }
        let shown = DrawingEngine()
        try shown.call("open", ["path": url.path, "id": first], design: nil)
        var rest: [DrawingEngine] = []
        for id in ids.dropFirst() {
            let e = DrawingEngine()
            try e.call("open", ["path": url.path, "id": id], design: nil)
            rest.append(e)
        }
        return Opened(shown: shown, others: rest)
    }

    /// Shows the drawings `openEngines` read.
    func adopt(_ opened: Opened) {
        engine = opened.shown
        others = opened.others
        unreadable = nil
        hasDocument = true
        sheetID = nil
        revision = nil
        undoDepth = 0
        redoDepth = 0
        editRevision += 1
        reload()
    }
}
