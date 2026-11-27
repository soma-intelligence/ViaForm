import CoreGraphics
import Foundation

/// Self test checks of the Drawing mode (shared by the Mac and the iPad): the engine through the
/// model on a real design, the tool grammar and the scene decoding.
@MainActor
enum DrawingSelfTest {
    /// `--drawing-selftest`: runs only these checks once the window is up, prints them and quits
    /// (0 when all pass). The full `--selftest` runs them too.
    static func runIfAsked() {
        guard ProcessInfo.processInfo.arguments.contains("--drawing-selftest") else { return }
        let results = checks()
        for (ok, what) in results { print(ok ? "PASS" : "FAIL", what) }
        let failed = results.filter { !$0.0 }.count
        print(failed == 0 ? "ALL PASS" : "\(failed) FAILED")
        fflush(stdout)
        exit(failed == 0 ? 0 : 1)
    }

    static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let design = DesignModel()
        design.run("solid.box", ["length": 30, "width": 20, "height": 10, "body_name": "Block"])
        let m = DrawingModel.of(design)
        out.append((DrawingModel.of(design) === m, "Drawing: one drawing model per design"))
        m.open()
        out.append((m.isOpen && m.sheets.count == 1 && m.sheets.first?.size == "A3", "Drawing: New Drawing makes one A3 sheet (\(m.sheets.map(\.size)))"))
        out.append((m.scene.map { abs($0.size.width - 420) < 0.01 && abs($0.size.height - 297) < 0.01 } ?? false, "Drawing: the A3 sheet scene is 420 x 297 mm"))
        let sheet = m.sheetID ?? ""
        let r = m.run("view.base", ["sheet": sheet, "orientation": "front", "scale": "1:1", "at": [120, 150]])
        let box = m.scene?.views.first?.rect ?? .zero
        out.append((r != nil && m.scene?.views.count == 1 && abs(box.width - 30) < 0.2 && abs(box.height - 10) < 0.2,
                    "Drawing: a front base view of the 30 x 20 x 10 box is 30 x 10 on paper (\(Int(box.width.rounded())) x \(Int(box.height.rounded()))) \(m.message ?? "")"))
        let visible = m.scene?.items.filter { if case .path(.visible, _, _, let o) = $0 { return o.hasPrefix("view:") } else { return false } }.count ?? 0
        out.append((visible > 0, "Drawing: the base view draws visible lines (\(visible) paths)"))

        let base = m.scene?.views.first?.id ?? ""
        var tm = ToolMachine(tool: .projectedView, sheet: sheet, parent: base)
        let step = tm.click(at: CGPoint(x: 200, y: 150), hit: PickHit(view: nil))
        out.append((step == .command("view.projected", ["parent": base, "at": [200.0, 150.0]]), "Drawing: a click right of the base view asks for a projected view"))
        var picker = ToolMachine(tool: .projectedView, sheet: sheet)
        let first = picker.click(at: CGPoint(x: 120, y: 150), hit: PickHit(view: base))
        out.append((picker.parent == base && first != .cancel, "Drawing: with no view selected, the first click picks the parent"))
        if case .command(let op, let params) = step {
            m.run(op, params)
            out.append((m.scene?.views.count == 2, "Drawing: the projected view lands on the sheet (\(m.scene?.views.count ?? 0) views) \(m.message ?? "")"))
        }

        let json = #"{"size_mm":[297,210],"items":[{"type":"path","layer":"hidden","segs":[{"line":[[0,0],[1,1]]},{"arc":{"c":[0,0],"r":2,"a0":0,"a1":90}},{"cubic":[[0,0],[1,0],[1,1],[0,1]]}],"closed":false,"owner":"view:v1"},{"type":"text","layer":"text","at":[5,5],"height":3.5,"angle_deg":0,"anchor":"bottom_left","text":"A","owner":"sheet"},{"type":"fill","layer":"dim","rings":[[[0,0],[1,0],[0,1]]],"owner":"dim:d1"}],"views":[{"id":"v1","bbox":[0,0,10,5]}],"orphans":["d1"]}"#
        let decoded = try? JSONDecoder().decode(SheetScene.self, from: Data(json.utf8))
        out.append((decoded?.items.count == 3 && decoded?.items.first?.layer == .hidden && decoded?.orphans == ["d1"] && decoded?.view(at: CGPoint(x: 5, y: 2)) == "v1",
                    "Drawing: SheetScene decodes the engine's JSON"))

        // Save into a project and read it back.
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-drawing-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let pdf = dir.appendingPathComponent("box.pdf")
        m.exportPDF(to: pdf)
        let head = (try? Data(contentsOf: pdf))?.prefix(5)
        out.append((head == Data("%PDF-".utf8), "Drawing: Export PDF writes a PDF"))
        m.close()
        out.append((!m.isOpen, "Drawing: Close Drawing returns to the design"))
        #if os(macOS)
        let panels = DeskDrawingRibbon.panels()
        out.append((panels.map(\.name) == ["CREATE", "MODIFY", "GEOMETRY", "DIMENSIONS", "TEXT", "TABLES", "EXPORT"], "Drawing Mac: the ribbon lists its seven panels in order"))
        let off = panels.flatMap(\.items).filter { !$0.enabled }.map(\.title)
        let later = [DrawingTool.sectionView, .detailView, .partialView, .dimension(.linear), .bomTable].map(\.title)
        out.append((later.allSatisfy(off.contains) && panels[0].items.prefix(2).allSatisfy(\.enabled), "Drawing Mac: later tools show disabled, Base and Projected View enabled"))
        DrawingModel.of(design).open()
        out.append((DrawingModel.of(design).isOpen, "Drawing Mac: New Drawing from Design opens the workspace"))
        DrawingModel.of(design).close()
        #endif
        #if os(iOS)
        let col = TouchDrawingColumn.entries().map(\.title)
        let want = ["Search", "Views", "Base View", "Projected View", "Section View", "Detail View", "Partial View", "Annotate", "Dimension",
                    "Center Mark", "Centerline", "Hole Callout", "Text", "Tables", "Table", "Balloon", "Export", "Done"]
        out.append((col == want.map { String(localized: String.LocalizationValue($0)) }, "Drawing iPad: the tool column lists its items in order"))
        let solo = DesignModel()
        solo.run("solid.box", ["length": 10, "width": 10, "height": 10, "body_name": "Cube"])
        solo.selectedBodies = ["Cube"]
        let verb = TouchDrawingHost.createDrawing(solo)
        verb.run()
        let dm = DrawingModel.of(solo)
        out.append((verb.id == "drawing" && dm.isOpen && dm.bodies == ["Cube"], "Drawing iPad: Create Drawing on a body opens the drawing with that body (\(dm.bodies))"))
        dm.close()
        #endif
        return out
    }
}
