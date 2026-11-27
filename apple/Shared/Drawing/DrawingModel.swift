import CoreGraphics
import Foundation
import Observation

/// A dimension or annotation whose references are gone (drawn red until reattached).
struct Orphan: Equatable, Identifiable, Sendable {
    var id: String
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
    @ObservationIgnored let engine = DrawingEngine()
    @ObservationIgnored private var revision: Int?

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
    /// Bodies the drawing was made for (Create Drawing on a body); empty for every shown body.
    var bodies: [String] = []
    /// Projection and standard, for the browser's Document Settings.
    var projection = "first"
    var standard = "iso"
    var units = "mm"
    /// True once a drawing exists in the engine (made or opened).
    private(set) var hasDocument = false

    init(design: DesignModel) {
        self.design = design
    }

    /// Opens the drawing workspace: a new A3 drawing the first time, the same drawing after.
    func open(bodies: [String] = []) {
        if !hasDocument || !bodies.isEmpty && bodies != self.bodies {
            self.bodies = bodies
            do {
                try engine.call("drawing.new", ["name": bodies.first ?? String(localized: "Drawing")], design: nil)
                hasDocument = true
            } catch {
                say(error)
                return
            }
            sheetID = nil
        }
        isOpen = true
        reload()
    }

    func close() {
        isOpen = false
        tool = .select
    }

    /// Runs one engine command and refreshes the sheet. False (and the message) on an error.
    @discardableResult
    func run(_ op: String, _ params: [String: Any] = [:]) -> [String: Any]? {
        do {
            let r = try engine.call(op, params, design: design)
            message = nil
            reload()
            return r
        } catch {
            say(error)
            return nil
        }
    }

    /// Recomputes the views when the design moved since the last look.
    func syncRevision() {
        guard hasDocument, let design else { return }
        let now = design.snapshot.revision
        guard revision != now else { return }
        revision = now
        run("update", ["revision": now])
    }

    /// Reads the document and the shown sheet back from the engine.
    func reload() {
        guard hasDocument else { return }
        do {
            let r = try engine.call("drawing.get", design: nil)
            let d = r["drawing"] as? [String: Any] ?? [:]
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
            orphans = scene?.orphans.map { Orphan(id: $0) } ?? []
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
        let hit = PickHit(view: scene?.view(at: p), owner: nil)
        if tool == .select {
            selection = hit.view.map { [$0] } ?? []
            return
        }
        switch machine.click(at: p, hit: hit) {
        case .needMore(let hint):
            message = hint
            messageIsError = false
        case .cancel:
            tool = .select
        case .command(let op, let params):
            if let r = run(op, params), let v = r["view"] as? String {
                selection = [v]
                if op == "view.base" { tool = .select }
            }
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
        machine.parent = tool == .projectedView ? selection.first : nil
        if tool == .baseView, !bodies.isEmpty { machine.baseParams["bodies"] = bodies }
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

    /// A demo sheet for screenshots (`--drawing-demo`): a base front view of every shown body at a
    /// fitted scale, the views right of and under it, and an isometric view in the corner.
    func demo() {
        open()
        guard let sheet = sheetID, let size = scene?.size else { return }
        guard let r = run("view.base", ["sheet": sheet, "orientation": "front", "scale": "1:1", "at": [size.width * 0.3, size.height * 0.62]]),
              let base = r["view"] as? String, var box = scene?.views.first(where: { $0.id == base })?.rect else { return }
        // Four views share the sheet: the largest preset scale that leaves room for them.
        let room = min(size.width * 0.32 / max(box.width, 1), size.height * 0.3 / max(box.height, 1))
        if room < 1, let pick = [(2.0, "1:2"), (5.0, "1:5"), (10.0, "1:10"), (20.0, "1:20")].first(where: { 1 / $0.0 <= room }) {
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
        _ = placed([right, min(below, box.midY - (right - box.midX))])
        selection = []
    }

    /// The document as saved in the project (`drawings/<id>.json`).
    func save(into url: URL) throws {
        guard hasDocument else { return }
        try engine.call("save", ["path": url.path], design: nil)
    }

    /// The first drawing saved in the project at `url`; false when it holds none.
    @discardableResult
    func open(from url: URL) throws -> Bool {
        let list = try engine.callAny("list", ["path": url.path], design: nil) as? [[String: Any]] ?? []
        guard let first = list.first?["id"] as? String else { return false }
        try engine.call("open", ["path": url.path, "id": first], design: nil)
        hasDocument = true
        sheetID = nil
        revision = nil
        reload()
        return true
    }
}
