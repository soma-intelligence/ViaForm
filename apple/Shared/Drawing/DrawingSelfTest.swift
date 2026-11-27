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

        // Pencil strokes: a section line with one corner, a circle around a detail.
        var pen = ToolMachine(tool: .sectionView, sheet: sheet, parent: base)
        let stroke: [CGPoint] = (0..<40).map { i in i < 20 ? CGPoint(x: 100 + Double(i) * 2, y: 152) : CGPoint(x: 138, y: 152 - Double(i - 19) * 1.5) }
        _ = pen.stroke(stroke, hit: PickHit(view: base))
        let placed = pen.click(at: CGPoint(x: 200, y: 60), hit: nil)
        if case .command(let op, let p) = placed {
            out.append((op == "view.section" && (p["line"] as? [[Double]])?.count == 3, "Drawing: a Pencil stroke with one corner asks for a section with a 3-point line (\((p["line"] as? [[Double]])?.count ?? 0))"))
        } else {
            out.append((false, "Drawing: a Pencil stroke with one corner asks for a section with a 3-point line (\(placed))"))
        }
        var loop = ToolMachine(tool: .detailView, sheet: sheet, parent: base)
        let ring: [CGPoint] = (0..<48).map { i in let a = Double(i) / 48 * 2 * .pi; return CGPoint(x: 120 + 8 * cos(a) + (i % 2 == 0 ? 0.2 : -0.2), y: 150 + 8 * sin(a)) }
        _ = loop.stroke(ring, hit: PickHit(view: base))
        let detail = loop.click(at: CGPoint(x: 300, y: 150), hit: nil)
        if case .command(let op, let p) = detail, let r = p["radius_mm"] as? Double {
            out.append((op == "view.detail" && abs(r - 8) / 8 < 0.05, "Drawing: a Pencil circle asks for a detail with the fitted radius (\(String(format: "%.2f", r)) of 8)"))
            let made = m.run(op, p)?["view"] as? String
            out.append((made != nil && (m.scene?.views.contains { $0.id == made } ?? false), "Drawing: the detail view lands on the sheet \(m.message ?? "")"))
        } else {
            out.append((false, "Drawing: a Pencil circle asks for a detail with the fitted radius (\(detail))"))
        }

        // A design change updates the views in the background, then takes them in.
        design.run("solid.box", ["length": 6, "width": 6, "height": 25, "body_name": "Post"])
        m.syncRevision()
        let started = m.isUpdating
        m.waitForUpdate()
        let posts = m.scene?.views.first?.rect ?? .zero
        out.append((started && !m.isUpdating && posts.height > 24, "Drawing: a design change updates the views in the background (\(started), height \(Int(posts.height.rounded()))) \(m.message ?? "")"))
        // Stop: several views of a curved part, so the update is still running when Stop lands;
        // the update must end cancelled (not finished) and the sheet keep its last views.
        let stop = DesignModel()
        stop.run("solid.cylinder", ["radius": 20, "height": 30, "body_name": "Drum"])
        let sm = DrawingModel.of(stop)
        sm.open()
        let sbase = sm.run("view.base", ["sheet": sm.sheetID ?? "", "orientation": "front", "scale": "1:2", "at": [100, 180]])?["view"] as? String ?? ""
        for at in [[200.0, 180.0], [100.0, 80.0], [200.0, 80.0]] { sm.run("view.projected", ["parent": sbase, "at": at]) }
        let kept = sm.scene?.items.count ?? 0
        stop.run("solid.cylinder", ["radius": 6, "height": 50, "base": [40, 0, 0], "body_name": "Pin", "operation": "new_body"])
        sm.syncRevision()
        let running = sm.isUpdating
        sm.stopUpdate()
        sm.waitForUpdate()
        let ended = !sm.isUpdating
        let cancelled = sm.message == String(localized: "Update stopped: the views show the last update") && !sm.messageIsError
        let same = (sm.scene?.items.count ?? -1) == kept
        out.append((running && ended && cancelled && same,
                    "Drawing: Stop cancels the running update and keeps the last views (running \(running), \(sm.message ?? "finished first"), \(kept) items kept: \(same))"))

        out += dimensionChecks()
        out += bomChecks()
        out += projectChecks()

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
        out.append((off.isEmpty, "Drawing Mac: every ribbon tool is enabled (disabled: \(off))"))
        DrawingModel.of(design).open()
        out.append((DrawingModel.of(design).isOpen, "Drawing Mac: New Drawing from Design opens the workspace"))
        DrawingModel.of(design).close()
        #endif
        #if os(iOS)
        out.append((TouchDrawingColumn.entries().allSatisfy(\.enabled), "Drawing iPad: every tool of the column is enabled"))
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

    /// Milestone M4: the Dimension tool infers its kind, orphans reach Review.
    static func dimensionChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let circle = PickHit(view: "v", ref: EdgeRef(body: "B", edge: "e1", view: "v"), shape: "circle")
        let h1 = PickHit(view: "v", ref: EdgeRef(body: "B", edge: "e2", view: "v"), shape: "line", dir: [1, 0])
        let h2 = PickHit(view: "v", ref: EdgeRef(body: "B", edge: "e3", view: "v"), shape: "line", dir: [-1, 0])
        let up = PickHit(view: "v", ref: EdgeRef(body: "B", edge: "e4", view: "v"), shape: "line", dir: [0, 1])
        out.append((ToolMachine.inferKind([circle]) == .diameter, "Drawing: a circle picked infers a diameter"))
        out.append((ToolMachine.inferKind([h1, h2]) == .linear, "Drawing: two parallel edges infer a linear dimension"))
        out.append((ToolMachine.inferKind([h1, up]) == .angular, "Drawing: two crossing edges infer an angle"))
        var tm = ToolMachine(tool: .dimension(.linear), sheet: "s")
        _ = tm.click(at: CGPoint(x: 10, y: 10), hit: circle)
        if case .command(let op, let p) = tm.click(at: CGPoint(x: 30, y: 30), hit: PickHit(view: nil)) {
            out.append((op == "dim.add" && p["kind"] as? String == "diameter", "Drawing: circle then a click places a diameter dimension"))
        } else {
            out.append((false, "Drawing: circle then a click places a diameter dimension"))
        }

        // A dimension on the box, then the dimensioned edge filleted away: one orphan, red.
        let design = DesignModel()
        design.run("solid.box", ["length": 30, "width": 20, "height": 10, "body_name": "Block"])
        let m = DrawingModel(design: design)
        m.open()
        m.run("view.base", ["sheet": m.sheetID ?? "", "orientation": "front", "scale": "1:1", "at": [200, 150]])
        m.tool = .dimension(.linear)
        // The front view puts model (x, z) at paper (185 + x, 145 + z).
        m.click(at: CGPoint(x: 185, y: 150))
        m.click(at: CGPoint(x: 215, y: 150))
        m.click(at: CGPoint(x: 200, y: 170))
        let dims = m.scene?.items.filter { $0.owner.hasPrefix("dim:") } ?? []
        let reads30 = dims.contains { if case .text(_, _, _, _, _, let t, _) = $0 { return t == "30" } else { return false } }
        out.append((reads30, "Drawing: two clicked edges and a click place a 30 mm dimension \(m.message ?? "")"))
        m.tool = .select
        design.run("solid.fillet", ["edges": [[0, 0, 5]], "radius": 3])
        m.syncRevision()
        m.waitForUpdate()
        let red = m.scene?.items.filter { $0.owner.hasPrefix("dim:") }.allSatisfy { $0.layer == .orphan } ?? false
        out.append((m.orphans.count == 1 && red, "Drawing: a design edit that removes the dimensioned edge leaves one orphan, red (\(m.orphans.count)) \(m.message ?? "")"))
        if let o = m.orphans.first {
            m.delete(o)
            out.append((m.orphans.isEmpty, "Drawing: Delete in Review removes the orphan"))
        }

        // A view whose body is deleted from the design: one view orphan in Review, the other
        // view keeps drawing, no Reattach, Delete removes the view.
        let d2 = DesignModel()
        d2.run("solid.box", ["length": 30, "width": 20, "height": 10, "body_name": "Block"])
        d2.run("solid.box", ["length": 10, "width": 10, "height": 10, "corner": [50, 0, 0], "body_name": "Other", "operation": "new_body"])
        let m2 = DrawingModel(design: d2)
        m2.open()
        let gone = m2.run("view.base", ["sheet": m2.sheetID ?? "", "orientation": "front", "scale": "1:1", "at": [100, 150], "bodies": ["Block"]])?["view"] as? String ?? ""
        let kept = m2.run("view.base", ["sheet": m2.sheetID ?? "", "orientation": "front", "scale": "1:1", "at": [300, 150], "bodies": ["Other"]])?["view"] as? String ?? ""
        d2.run("solid.remove", ["bodies": ["Block"]])
        m2.syncRevision()
        m2.waitForUpdate()
        let vo = m2.orphans.filter(\.isView)
        out.append((vo.count == 1 && vo.first?.item == gone && vo.first?.why.contains("Block") == true && vo.first?.canReattach == false,
                    "Drawing: a view whose body is deleted is listed in Review as a view, without Reattach (\(m2.orphans.map(\.id))) \(m2.message ?? "")"))
        out.append((vo.first?.title == String(localized: "View \(gone)") && vo.first?.lastValue == nil,
                    "Drawing: the view orphan reads as a view with no last value (\(vo.first?.title ?? "none"))"))
        out.append((m2.scene?.views.contains { $0.id == kept } == true && !m2.messageIsError,
                    "Drawing: the other view keeps updating \(m2.message ?? "")"))
        if let o = vo.first {
            m2.reveal(o)
            out.append((m2.selection == [gone], "Drawing: Select in Review selects the orphan view (\(m2.selection))"))
            m2.delete(o)
            out.append((!m2.orphans.contains { $0.isView } && m2.scene?.views.contains { $0.id == gone } == false && m2.selection.isEmpty,
                        "Drawing: Delete View in Review removes the view \(m2.message ?? "")"))
        }
        return out
    }

    /// A4-1, A4-2, A4-6, A4-7: the drawing's own undo, its edits in the project's edited mark,
    /// every drawing kept through Save and Open, another project's drawing never carried over,
    /// and drawings that cannot be read never dropped by a save.
    static func projectChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let design = DesignModel()
        design.run("solid.box", ["length": 30, "width": 20, "height": 10, "body_name": "Block"])
        let bom = BomModel()
        let c = ProjectFiles.Context(design: design, pcb: PCBModel(sample: false), bom: bom, flow: FlowModel(service: RustFlow(), autosave: nil))
        let m = DrawingModel.of(design)
        let blank = ProjectFiles.Marks(c)
        m.open()
        let made = ProjectFiles.Marks(c)
        m.run("view.base", ["sheet": m.sheetID ?? "", "orientation": "front", "scale": "1:1", "at": [120, 150]])
        let drawn = ProjectFiles.Marks(c)
        m.run("drawing.get")
        out.append((made != blank && drawn != made && ProjectFiles.Marks(c) == drawn,
                    "A4-2 a new drawing and a drawing edit mark the project edited, a read does not (\(blank.drawing), \(made.drawing), \(drawn.drawing))"))

        // A4-1: the drawing's own history; the design's stays as it was.
        let designUndo = design.snapshot.undo
        let undoable = m.canUndo
        m.undo()
        let undone = m.scene?.views.count ?? -1
        m.redo()
        out.append((undoable && undone == 0 && m.scene?.views.count == 1 && design.snapshot.undo == designUndo,
                    "A4-1 Undo and Redo with a drawing open act on the drawing (views \(undone) then \(m.scene?.views.count ?? -1)), not the design"))

        // A4-7: Create Drawing on a body adds a sheet to the open drawing, nothing replaced.
        m.open(bodies: ["Block"])
        let firstViews = m.sheets.first?.views.count ?? 0
        out.append((m.sheets.count == 2 && firstViews == 1 && m.bodies == ["Block"],
                    "A4-7 Create Drawing over an open drawing adds a sheet (\(m.sheets.count) sheets, \(firstViews) view kept)"))

        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-drawings-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        func listed(_ url: URL) -> Int? { (try? DrawingEngine().callAny("list", ["path": url.path], design: nil) as? [Any])?.count }

        // A4-7: every drawing of a project comes back and is written again.
        let a = dir.appendingPathComponent("a.viaform")
        let savedA = AssembleSelfTest.wait { await ProjectFiles.save(a, in: c) }
        let second = DrawingEngine()
        _ = try? second.call("drawing.new", ["name": "Second"], design: nil)
        _ = try? second.call("save", ["path": a.path], design: nil)
        let openedA = AssembleSelfTest.wait { await ProjectFiles.open(a, in: c) }
        let b = dir.appendingPathComponent("b.viaform")
        let savedB = AssembleSelfTest.wait { await ProjectFiles.save(b, in: c) }
        out.append((savedA && openedA && m.hasDocument && m.others.count == 1 && savedB && listed(b) == 2,
                    "A4-7 a project's drawings all come back and are all saved again (\(m.others.count + (m.hasDocument ? 1 : 0)) open, \(listed(b) ?? -1) written)"))

        // A4-6: a project without a drawing, opened over one with drawings, has none, and its
        // save writes none.
        let plain = dir.appendingPathComponent("plain.viaform")
        let plainDesign = DesignModel()
        plainDesign.run("solid.box", ["length": 5, "width": 5, "height": 5, "body_name": "Cube"])
        _ = AssembleSelfTest.wait { await BomModel().saveProject(plain, design: plainDesign, pcb: PCBModel(sample: false)) }
        let openedPlain = AssembleSelfTest.wait { await ProjectFiles.open(plain, in: c) }
        let none = !m.hasDocument && m.others.isEmpty && !m.isOpen
        let savedPlain = AssembleSelfTest.wait { await ProjectFiles.save(plain, in: c) }
        out.append((openedPlain && none && savedPlain && listed(plain) == 0,
                    "A4-6 opening a project without a drawing drops the last one's, and its save writes none (\(listed(plain) ?? -1))"))
        ProjectFiles.newDesign(design, in: c)
        out.append((!m.hasDocument, "A4-6 New Design starts with no drawing"))

        #if os(macOS)
        // A4-6, A4-7: drawings that cannot be read are said, kept in the file, and a save over
        // it fails visibly instead of dropping them; Save As elsewhere still works.
        let bad = dir.appendingPathComponent("bad.viaform")
        try? FileManager.default.copyItem(at: b, to: bad)
        let junk = dir.appendingPathComponent("drawings", isDirectory: true)
        try? FileManager.default.createDirectory(at: junk, withIntermediateDirectories: true)
        try? Data("not a drawing".utf8).write(to: junk.appendingPathComponent("zz.json"))
        let zip = Process()
        zip.executableURL = URL(fileURLWithPath: "/usr/bin/zip")
        zip.currentDirectoryURL = dir
        zip.arguments = ["-q", bad.lastPathComponent, "drawings/zz.json"]
        try? zip.run()
        zip.waitUntilExit()
        let openedBad = AssembleSelfTest.wait { await ProjectFiles.open(bad, in: c) }
        let flagged = m.unreadable != nil && m.messageIsError
        let savedOver = AssembleSelfTest.wait { await ProjectFiles.save(bad, in: c) }
        let reason = bom.message ?? ""
        let stillThere = listed(bad) == nil && (try? Data(contentsOf: bad)).map { $0.range(of: Data("drawings/zz.json".utf8)) != nil } == true
        let elsewhere = dir.appendingPathComponent("copy.viaform")
        let savedCopy = AssembleSelfTest.wait { await ProjectFiles.save(elsewhere, in: c) }
        out.append((zip.terminationStatus == 0 && openedBad && flagged && !savedOver && !reason.isEmpty && stillThere && savedCopy,
                    "A4-6 unreadable drawings are said, kept, and a save over them fails with the reason (\(reason))"))
        #endif
        return out
    }

    /// Milestone M5: the parts list and balloons on a two-body design, and the PDF.
    static func bomChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let design = DesignModel()
        design.run("solid.box", ["length": 30, "width": 20, "height": 10, "body_name": "Block"])
        design.run("solid.cylinder", ["radius": 10, "height": 60, "base": [60, 10, 0], "body_name": "Shaft", "operation": "new_body"])
        let m = DrawingModel(design: design)
        m.bomRows = { [["item": 1, "part": "VF-001", "qty": 1, "bodies": ["Block"]], ["item": 2, "part": "VF-002", "qty": 1, "bodies": ["Shaft"]]] }
        m.open()
        guard let r = m.run("view.base", ["sheet": m.sheetID ?? "", "orientation": "front", "scale": "1:1", "at": [200, 150]]), let v = r["view"] as? String else {
            return [(false, "Drawing: BOM design view \(m.message ?? "")")]
        }
        m.tool = .bomTable
        m.click(at: CGPoint(x: 30, y: 280))
        let rows = (try? m.engine.call("drawing.get", design: nil)["drawing"] as? [String: Any]).flatMap { ($0["sheets"] as? [[String: Any]])?.first?["tables"] as? [[String: Any]] }?.first?["rows"] as? [Any]
        out.append((rows?.count == 2, "Drawing: the Table tool places a two-row parts list (\(rows?.count ?? 0)) \(m.message ?? "")"))
        // Paper points of model points through the view's frame (front: x right, z up).
        guard let box = m.scene?.views.first(where: { $0.id == v })?.rect else { return out }
        // The view spans model x 0..70 and z 0..60: paper = box origin + model offset.
        let paper = { (x: Double, z: Double) in CGPoint(x: box.minX + x, y: box.minY + z) }
        m.tool = .balloon
        m.click(at: paper(64, 60))
        m.click(at: CGPoint(x: box.midX + 20, y: box.maxY + 25))
        m.tool = .balloon
        m.click(at: paper(15, 10))
        m.click(at: CGPoint(x: box.minX - 30, y: box.minY - 10))
        func balloons() -> [[String: Any]] {
            ((try? m.engine.call("drawing.get", design: nil)["drawing"] as? [String: Any]).flatMap { ($0["sheets"] as? [[String: Any]])?.first?["balloons"] as? [[String: Any]] }) ?? []
        }
        let first = balloons()
        let shaftItem = first.first { ($0["r"] as? [String: Any])?["body"] as? String == "Shaft" }?["item"] as? Int
        out.append((first.count == 2 && shaftItem == 2, "Drawing: a balloon on the shaft reads item 2 (\(String(describing: shaftItem))) \(m.message ?? "")"))
        m.renumberBalloons()
        let after = balloons().first { ($0["r"] as? [String: Any])?["body"] as? String == "Shaft" }?["item"] as? Int
        out.append((after == 1, "Drawing: Renumber puts the shaft first when its balloon sits above (\(String(describing: after)))"))
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-bom-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let pdf = dir.appendingPathComponent("parts.pdf")
        m.exportPDF(to: pdf)
        let data = (try? Data(contentsOf: pdf)) ?? Data()
        out.append((data.count > 0 && data.prefix(8) == Data("%PDF-1.7".utf8), "Drawing: Export PDF of the assembly drawing writes a %PDF-1.7 file (\(data.count) bytes)"))
        return out
    }
}
