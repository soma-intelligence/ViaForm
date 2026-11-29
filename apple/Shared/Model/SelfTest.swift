import Foundation
import simd

/// `--selftest`: drives the model as a user would (clicks at screen points, tool values, done)
/// and prints what the engine reports, then quits. Run: `ViaForm --selftest`.
enum SelfTest {
    static func run() -> Never {
        if ProcessInfo.processInfo.arguments.contains("--a3-only") { RenderStageSelfTest.runA3Only() }
        let m = DesignModel()
        m.viewSize = CGSize(width: 1200, height: 800)
        var failures = 0
        func check(_ ok: Bool, _ what: String) {
            print(ok ? "PASS" : "FAIL", what, ok ? "" : "(\(m.message ?? "no message"))")
            if !ok { failures += 1 }
        }
        func screen(_ w: SIMD3<Double>) -> CGPoint { m.camera.project(w, size: m.viewSize) }

        // Sketch a rectangle on XY by clicks, then extrude it.
        m.startSketch("XY")
        check(m.sketchOpen, "sketch opens on XY")
        m.tool = .rectangle
        m.click(at: screen([0, 0, 0]), additive: false)
        m.click(at: screen([30, 20, 0]), additive: false)
        m.finishSketch()
        check(m.snapshot.sketches.first?.profiles == 1, "rectangle by two clicks makes one profile")
        m.tool = .extrude
        m.toolValue = 12
        check(m.hasPreview && m.snapshot.bodies.count == 1, "extrude previews a body")
        m.commitTool()
        let v0 = m.snapshot.bodies.first?.volume_mm3 ?? 0
        check(abs(v0 - 30 * 20 * 12) < 1, "extruded volume is 7200 mm³ (got \(v0))")

        // Press pull the top face by picking it on screen.
        m.zoomToFit()
        m.tool = .pressPull
        m.click(at: screen([15, 10, 12]), additive: true)
        check(m.selection.first?.isFace == true, "click picks the top face")
        m.toolValue = 8
        m.commitTool()
        let v1 = m.snapshot.bodies.first?.volume_mm3 ?? 0
        check(abs(v1 - 30 * 20 * 20) < 1, "press pull +8 gives 12000 mm³ (got \(v1))")

        // Fillet a top edge picked on screen.
        m.tool = .fillet
        m.click(at: screen([15, 0, 20]), additive: true)
        check(m.selection.first?.isEdge == true, "click near an edge picks it")
        m.toolValue = 3
        m.commitTool()
        let v2 = m.snapshot.bodies.first?.volume_mm3 ?? 0
        check(v2 < v1 && v2 > v1 - 100, "fillet removes a little material (got \(v2))")

        // Undo goes back one step; a primitive lands where clicked on the ground.
        m.undo()
        check(abs((m.snapshot.bodies.first?.volume_mm3 ?? 0) - v1) < 1, "undo restores the press pull result")
        m.tool = .cylinder
        m.toolValue = 10
        m.click(at: screen([-40, 0, 0]), additive: false)
        check(m.snapshot.bodies.count == 2, "cylinder placed on the ground")
        let scene = m.scene
        check(scene.meshes.count == 2 && scene.meshes.allSatisfy { !$0.edges.isEmpty }, "scene has two meshes with edges")

        // Electronics: the KiCad flow on viaform-pcb, by clicks in millimetres.
        let pcb = PCBModel()
        func pcbCheck(_ ok: Bool, _ what: String) {
            print(ok ? "PASS" : "FAIL", what, ok ? "" : "(\(pcb.message ?? "no message"))")
            if !ok { failures += 1 }
        }
        pcb.tool = .place("resistor")
        pcb.click(at: PCBPoint(x: 10.16, y: 10.16), scale: 10)
        pcb.tool = .place("led")
        pcb.click(at: PCBPoint(x: 30.48, y: 10.16), scale: 10)
        pcbCheck(pcb.project?.components.count == 2, "two parts placed by clicks")
        let parts = pcb.project?.components ?? []
        pcb.tool = .wire
        if parts.count == 2 {
            pcb.click(at: parts[0].pinPosition(parts[0].pins[1]), scale: 10)
            pcb.click(at: parts[1].pinPosition(parts[1].pins[0]), scale: 10)
            pcb.click(at: parts[0].pinPosition(parts[0].pins[0]), scale: 10)
            pcb.click(at: parts[1].pinPosition(parts[1].pins[1]), scale: 10)
        }
        pcbCheck(pcb.project?.wires.count == 2 && pcb.project?.nets.count == 2, "two wires by pin clicks make two nets")
        pcb.updateBoard()
        pcbCheck(pcb.project?.board.footprints.count == 2, "update board makes two footprints")
        pcbCheck((pcb.checks?.airwires.count ?? 0) == 2, "two airwires before routing")
        func waitUntil(timeout: Double, _ done: () -> Bool) {
            let end = Date().addingTimeInterval(timeout)
            while !done() && Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
        }
        pcb.autoroute(flow: nil, params: [:])
        waitUntil(timeout: 60) { pcb.routing == nil }
        pcbCheck(pcb.checks?.airwires.isEmpty == true && (pcb.project?.board.tracks.count ?? 0) >= 2, "autoroute leaves no airwire")
        let kicad = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-selftest.kicad_pcb")
        try? FileManager.default.removeItem(at: kicad)
        pcb.exportKiCad(to: kicad)
        let text = (try? String(contentsOf: kicad, encoding: .utf8)) ?? ""
        pcbCheck(text.hasPrefix("(kicad_pcb"), "KiCad board exported (\(text.count) chars)")
        pcb.undo()
        pcbCheck(pcb.redoCount == 1, "PCB undo works")

        // Pads follow the engine after a turn and a flip (the KiCad convention).
        let fc = PCBModel(sample: true)
        if let f = fc.project?.board.footprints.first {
            fc.run("footprint.rotate", ["id": f.id, "degrees": 90])
            fc.run("footprint.flip", ["id": f.id])
        }
        let ends = (fc.checks?.airwires ?? []).flatMap { [$0.from, $0.to] }
        let pads = (fc.project?.board.footprints ?? []).flatMap { f in f.pads.map { f.padPosition($0) } }
        pcbCheck(!ends.isEmpty && ends.allSatisfy { e in pads.contains { $0.distance(to: e) < 1e-6 } }, "pad positions match the engine after rotate and flip")

        // Board shape, rules, classes, values and zones through the model.
        fc.tool = .outline
        fc.draft = [PCBPoint(x: 0, y: 0), PCBPoint(x: 40, y: 0), PCBPoint(x: 40, y: 30), PCBPoint(x: 0, y: 30)]
        fc.finishPolygon()
        pcbCheck(fc.project?.board.outline?.count == 4 && fc.draft.isEmpty, "outline set from a drawn polygon")
        let cutouts = fc.project?.board.cutouts.count ?? 0
        fc.addCutout(at: PCBPoint(x: 5, y: 5))
        pcbCheck(fc.project?.board.cutouts.count == cutouts + 1, "cutout added")
        fc.setRules(["clearance": 0.25])
        pcbCheck(fc.project?.rules?.clearance == 0.25, "rules set")
        fc.setRules(["route_grid": 0.001])
        pcbCheck(fc.messageIsError && fc.message != nil && fc.project?.rules?.route_grid != 0.001, "bad rule refused with the engine message")
        fc.defineNetClass(name: "Power", clearance: 0.3, trackWidth: 0.6)
        pcbCheck(fc.project?.net_classes?.contains { $0.name == "Power" } == true, "net class defined")
        if let net = fc.project?.nets.first {
            fc.setNetClass(net: net.id, className: "Power")
            pcbCheck(fc.project?.nets.first { $0.id == net.id }?.class == "Power", "net put in a class")
        }
        if let c = fc.project?.components.first {
            fc.setValue(component: c.id, value: "10k")
            pcbCheck(fc.component(c.id)?.value == "10k", "part value set")
        }
        let zones = fc.project?.board.zones?.count ?? 0
        fc.tool = .zone
        fc.layer = "B.Cu"
        fc.zoneNet = fc.project?.nets.first?.id
        fc.draft = [PCBPoint(x: 1, y: 1), PCBPoint(x: 39, y: 1), PCBPoint(x: 39, y: 29), PCBPoint(x: 1, y: 29)]
        fc.finishPolygon()
        pcbCheck(fc.project?.board.zones?.count == zones + 1 && fc.project?.board.zones?.last?.layer == "B.Cu", "zone drawn on B.Cu")
        let rev = fc.revision
        fc.draft = [PCBPoint(x: 2, y: 2)]
        fc.cancelPolygon()
        pcbCheck(fc.draft.isEmpty && fc.revision == rev, "Esc drops the polygon without a command")
        // The canvas path: three clicks with the Zone tool, a double click closes it; Esc drops a draft.
        let zonesBefore = fc.project?.board.zones?.count ?? 0
        fc.tool = .zone
        for q in [PCBPoint(x: 3, y: 3), PCBPoint(x: 20, y: 3), PCBPoint(x: 20, y: 20)] { fc.canvasClick(at: q, scale: 10) }
        pcbCheck(fc.draft.count == 3, "canvas clicks add zone corners")
        fc.canvasClick(at: PCBPoint(x: 20, y: 20), scale: 10)
        pcbCheck(fc.project?.board.zones?.count == zonesBefore + 1 && fc.draft.isEmpty, "a double click closes the zone")
        let revEsc = fc.revision
        fc.canvasClick(at: PCBPoint(x: 5, y: 25), scale: 10)
        fc.escapeKey()
        pcbCheck(fc.draft.isEmpty && fc.revision == revEsc && fc.tool == .zone, "Esc drops the draft, keeps the tool, runs nothing")
        fc.escapeKey()
        pcbCheck(fc.tool == .select, "a second Esc goes back to Select")

        // Autoroute job: routes everything, one undo removes it; a cancel changes nothing.
        let job = PCBModel(sample: true)
        job.autoroute(flow: nil, params: [:])
        waitUntil(timeout: 60) { job.routing == nil }
        pcbCheck(job.checks?.airwires.isEmpty == true, "autoroute job routes the sample (\(job.message ?? ""))")
        job.undo()
        pcbCheck((job.checks?.airwires.count ?? 0) > 0, "one undo removes the whole route")
        let tracksBefore = job.project?.board.tracks.count
        job.autoroute(flow: nil, params: [:])
        job.cancelRoute()
        waitUntil(timeout: 60) { job.routing == nil }
        pcbCheck(job.project?.board.tracks.count == tracksBefore, "a cancelled autoroute leaves the board unchanged")

        // Fabrication outputs.
        let fab = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-selftest-fab-\(UUID().uuidString)")
        let files = job.exportFabrication(to: fab).map(\.lastPathComponent)
        pcbCheck(files.contains { $0.hasSuffix("F_SilkS.gbr") } && files.contains { $0.hasSuffix(".drl") } && files.contains { $0.hasSuffix("-pos.csv") }
                 && files.contains { $0.hasSuffix(".kicad_pcb") } && files.contains { $0.hasSuffix("-bom.csv") }, "fabrication files exported (\(files.count))")
        try? FileManager.default.removeItem(at: fab)


        // ECAD to MCAD: the sample board goes into a 3D design, onto an enclosure, then follows a change.
        let d = DesignModel()
        let board = PCBModel(sample: true)
        d.run("solid.box", ["length": 80, "width": 60, "height": 10, "corner": [-10, -50, 0], "body_name": "Enclosure"])
        let pushErr = PCBLink.push(board, into: d)
        pcbCheck(pushErr == nil && d.snapshot.bodies.contains { $0.name == "PCB Board" } && d.snapshot.bodies.contains { $0.name == "PCB R1" },
                 "board, copper and parts built in 3D \(pushErr ?? "")")
        pcbCheck(PCBLink.linkedRevision(d, board) == board.revision && !board.boardOutOfDate, "3D board tagged with the PCB revision")
        let mountErr = PCBLink.mount(board, in: d, body: "Enclosure", at: [30, -20, 10], normal: [0, 0, 1])
        let joints = (try? d.engine.execute("joint.list") as? [String: Any])?["joints"] as? [[String: Any]] ?? []
        pcbCheck(mountErr == nil && !joints.isEmpty, "board mounted on the enclosure with a rigid group \(mountErr ?? "")")
        let comps = (try? d.engine.execute("component.list") as? [String: Any])?["components"] as? [[String: Any]] ?? []
        let boardName = "PCB \(board.project?.name ?? "Board")"
        let tf = (comps.first { $0["name"] as? String == boardName }?["occurrences"] as? [[String: Any]])?.first?["transform"] as? [[Double]]
        let seat = tf.flatMap { $0.count == 4 ? Array($0[3].prefix(3)) : nil } ?? []
        // The board's centre (in the 3D frame, PCB y down becomes -y) lands on the picked point.
        let (cx, cy) = ((board.project?.board.width ?? 0) / 2, -(board.project?.board.height ?? 0) / 2)
        pcbCheck(seat.count == 3 && abs(seat[0] - (30 - cx)) < 1e-6 && abs(seat[1] - (-20 - cy)) < 1e-6 && abs(seat[2] - 10) < 1e-6,
                 "board seated on the enclosure top (at \(seat))")
        board.sheet = .board
        if let f = board.project?.board.footprints.first?.id { board.move(f, to: PCBPoint(x: 30, y: 30)) }
        pcbCheck(board.boardOutOfDate, "moving a footprint marks the 3D board out of date")
        let updErr = PCBLink.push(board, into: d)
        let joints2 = (try? d.engine.execute("joint.list") as? [String: Any])?["joints"] as? [[String: Any]] ?? []
        pcbCheck(updErr == nil && !board.boardOutOfDate && joints2.count == joints.count, "update keeps the assembly joint \(updErr ?? "")")

        // The same mount driven by a click, as the UI does it: a face of the enclosure's side.
        d.viewSize = CGSize(width: 1200, height: 800)
        d.setView(.front)
        d.zoomToFit()
        var shown = false
        board.startMount(d) { shown = true }
        d.click(at: d.camera.project([-5, -50, 3], size: d.viewSize), additive: false)
        pcbCheck(shown && d.facePick == nil && d.message?.contains("mounted") == true, "mount by clicking a face (\(d.message ?? ""))")

        // Generative design: a study as an engine job, and the sample projects' assemblies.
        for (ok, what) in MainActor.assumeIsolated({ GenerateSelfTest.checks() }) { check(ok, what) }
        for (ok, what) in MainActor.assumeIsolated({ MapsSelfTest.checks() }) { check(ok, what) } // P1-33 canvas maps
        for (ok, what) in MainActor.assumeIsolated({ MakeSelfTest.checks() }) { check(ok, what) } // A5 Make bundle
        for (ok, what) in MainActor.assumeIsolated({ StressSelfTest.checks() }) { check(ok, what) } // Stress test study
        for (ok, what) in MainActor.assumeIsolated({ FluidSelfTest.checks() }) { check(ok, what) } // VF-49 Fluid workspace

        // UI-UX-AUDIT P0-11: project save and open, BOM part import and the joint list off the main actor.
        for (ok, what) in MainActor.assumeIsolated({ BomSelfTest.checks() }) { check(ok, what) }
        for (ok, what) in MainActor.assumeIsolated({ DrawingSelfTest.checks() }) { check(ok, what) } // A4 drawings
        // P0-1, P0-2, P0-10 follow-ups: undo names, the edited mark, exact-step toasts.
        for (ok, what) in MainActor.assumeIsolated({ ProjectSelfTest.checks() }) { check(ok, what) }
        // P1-5 typed command forms, P1-12 body rename (CommonViews.swift).
        for (ok, what) in MainActor.assumeIsolated({ CommandFormSelfTest.checks() }) { check(ok, what) }
        for (ok, what) in UnitSettingsSelfTest.checks() { check(ok, what) } // P2-23 display units
        for (ok, what) in MainActor.assumeIsolated({ UnitStringsSelfTest.checks() }) { check(ok, what) } // P2-23 unit strings
        for (ok, what) in MainActor.assumeIsolated({ ViewportAccessibilitySelfTest.checks() }) { check(ok, what) }
        for (ok, what) in MainActor.assumeIsolated({ CameraFlightSelfTest.checks() }) { check(ok, what) }
        for (ok, what) in MainActor.assumeIsolated({ AboutCreditsSelfTest.checks() }) { check(ok, what) } // P3-14 credits
        // CAD UI gaps (docs/research/cad-ui/gaps.md), 2026-11-24.
        for (ok, what) in MainActor.assumeIsolated({ SketchSelfTest.checks() }) { check(ok, what) } // B-1 to B-5, B-9
        for (ok, what) in MainActor.assumeIsolated({ SketchCoreSelfTest.checks() }) { check(ok, what) } // B-6, B-8, B-11, B-12, M-6, M-8, M-9, M-16, T-7, T-8, T-11
        for (ok, what) in MainActor.assumeIsolated({ ParametersSelfTest.checks() }) { check(ok, what) } // B-10, B-14, M-21
        for (ok, what) in MainActor.assumeIsolated({ FeatureDialogSelfTest.checks() }) { check(ok, what) } // B-7, M-2, M-4
        for (ok, what) in MainActor.assumeIsolated({ RenderToolsSelfTest.checks() }) { check(ok, what) } // B-13, B-15
        for (ok, what) in MainActor.assumeIsolated({ RenderStageSelfTest.checks() }) { check(ok, what) } // A3 render queue
        for (ok, what) in MainActor.assumeIsolated({ TouchPanelsSelfTest.checks() }) { check(ok, what) } // T-1, T-13, T-14
        for (ok, what) in MainActor.assumeIsolated({ AssembleSelfTest.checks() }) { check(ok, what) } // A2 Assemble on the open design
        #if os(macOS)
        for (ok, what) in MainActor.assumeIsolated({ MacChromeSelfTest.checks() }) { check(ok, what) } // M-7, M-12, M-15, M-18, M-19
        for (ok, what) in MainActor.assumeIsolated({ MacBrowserSelfTest.checks() }) { check(ok, what) } // M-13, M-14
        for (ok, what) in MainActor.assumeIsolated({ MacSketchUISelfTest.checks() }) { check(ok, what) } // M-1, M-3, M-9, M-10, M-11
        for (ok, what) in MainActor.assumeIsolated({ MacDocsSelfTest.checks() }) { check(ok, what) } // M-20, sketch ribbon tools
        for (ok, what) in MainActor.assumeIsolated({ RenderWorkspaceMacSelfTest.checks() }) { check(ok, what) } // A3 Fusion Render
        for (ok, what) in MainActor.assumeIsolated({ MacAssembleSelfTest.checks() }) { check(ok, what) } // A2 Mac assemble chrome
        #endif
        #if os(iOS)
        for (ok, what) in MainActor.assumeIsolated({ TouchChromeSelfTest.checks() }) { check(ok, what) } // T-4, T-5, T-12, T-15
        for (ok, what) in MainActor.assumeIsolated({ TouchSketchUISelfTest.checks() }) { check(ok, what) } // T-2, T-12, T-14, T-17
        for (ok, what) in MainActor.assumeIsolated({ TouchSketchToolsSelfTest.checks() }) { check(ok, what) } // B-11 on touch
        for (ok, what) in MainActor.assumeIsolated({ TouchRenderStageSelfTest.checks() }) { check(ok, what) } // A3 Shapr3D Visualization
        for (ok, what) in MainActor.assumeIsolated({ TouchAssembleSelfTest.checks() }) { check(ok, what) } // A2 iPad assemble
        #endif
        #if os(macOS)
        let alertOK = MainActor.assumeIsolated { () -> Bool in
            let a = FileActions.failureAlert(url: URL(fileURLWithPath: "/tmp/x.viaform"), reason: "Disk full")
            return a.buttons.map { $0.title } == [String(localized: "Try Again"), String(localized: "Save As…"), String(localized: "Cancel")]
                && a.informativeText.hasPrefix("Disk full")
        }
        check(alertOK, "P0-4 a failed save offers Try Again (default), Save As, Cancel and says why")
        for (ok, what) in CompactLayoutSelfTest.checks() { check(ok, what) }
        #endif

        // Simulation: the Rust flight model (sim/), through the bridge.
        for (ok, what) in MainActor.assumeIsolated({ simulationChecks() }) { check(ok, what) }

        print(failures == 0 ? "ALL PASS" : "\(failures) FAILED")
        exit(failures == 0 ? 0 : 1)
    }

    @MainActor
    private static func simulationChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let sim = SimModel()
        out.append((sim.error == nil && sim.world?.obstacles.isEmpty == false, "simulation core loads a course \(sim.error ?? "")"))
        out.append(((sim.catalog?.weathers.count ?? 0) >= 5 && sim.parts?.parts.isEmpty == false, "simulation lists weathers and parts"))
        sim.runToEnd()
        out.append((sim.status?.finished == true && sim.status?.collided == false && sim.status?.crashed == false,
                    "trained drone flies the obstacle course: \(sim.outcome ?? "not finished")"))
        out.append((sim.trail.count > 100, "flight leaves a trail (\(sim.trail.count) points)"))
        sim.options.weather = 2
        sim.options.brain = "pid"
        sim.reset()
        out.append((sim.frame?.t == 0 && sim.trail.count == 1, "reset puts the drone back on the start"))
        var stress = SimOptions()
        stress.mission = "stress"
        stress.brain = "indi"
        stress.weather = 1
        let bench = SimEngine().episode(stress)
        out.append((bench?.crashed == false && (bench?.attitudeRms ?? 1) < 0.12,
                    "stabilized drone rides out the stress test on the realistic plant (attitude rms \(bench.map { String(format: "%.3f", $0.attitudeRms) } ?? "none"))"))
        // The race: the countdown holds the drone, then the sticks fly it.
        let race = SimModel()
        race.options.mission = "manual"
        race.reset()
        race.advance(3.2)
        race.sticks = SimSticks(z: 0.8)
        race.advance(1.5)
        out.append((race.race?.state == "flying" && (race.frame?.p[2] ?? 0) > 1, "manual race: countdown, then the throttle stick climbs (\(race.race?.state ?? "no race"))"))
        // Training: a short run reports its curve and a brain that flies.
        let training = SimTraining()
        training.iterations = 2
        training.population = 4
        training.episodes = 2
        training.runToEnd()
        out.append((training.history.count == 2 && training.brainJSON != nil, "training runs on the core and returns a brain (\(training.history.count) iterations)"))
        if let brain = training.brainJSON {
            let flown = SimModel()
            flown.options.mission = "hover"
            flown.flyTrained(brain)
            flown.reset()
            flown.runToEnd(limit: 20)
            out.append((flown.status?.crashed == false, "the trained brain holds a hover"))
        }
        // The generated frame, when the generative design has written one.
        let gen = SimModel()
        if let g = gen.generatedFrame {
            if case .failure(let e) = g.airframe {
                out.append((false, "generated frame reads: \(e.message)"))
            } else {
                gen.useGeneratedFrame = true
                gen.reset()
                gen.runToEnd(limit: 60)
                out.append((gen.airframe != nil && gen.status?.finished == true && gen.status?.collided == false && gen.status?.crashed == false,
                            "drone on the generated frame flies the obstacle course: \(gen.outcome ?? "not finished") (\(gen.airframe.map { String(format: "%.0f g, %.1f mm arm", $0.massKg * 1000, $0.armMm) } ?? "nominal"))"))
            }
        } else {
            print("SKIP no generated frame at docs/generative/drone-frame.json: the nominal drone flies")
        }
        // The drone from its sourced components, when the parts agent has written them.
        let real = SimModel()
        if let r = real.realParts {
            switch r.vehicle {
            case .failure(let e):
                out.append((false, "sourced components read: \(e.message)"))
            case .success(let v):
                real.useRealParts = true
                real.reset()
                real.runToEnd(limit: 60)
                out.append((real.status?.finished == true && real.status?.collided == false && real.status?.crashed == false && real.frame.map { $0.planIndex >= real.waypointCount - 1 } == true,
                            "real-parts drone flies the obstacle course: \(real.outcome ?? "not finished") (\(String(format: "%.0f g, T/W %.1f", v.massKg * 1000, v.thrustToWeight)), \(v.assembly ? "assembly" : "standard positions"))"))
                // What flew is the generated drone: its frame file and the assembly's placements,
                // not standard positions on the nominal frame. The assembly is read fresh here.
                if let asmText = r.assembly {
                    let parts = ((try? JSONSerialization.jsonObject(with: Data(asmText.utf8))) as? [String: Any])?["parts"] as? [[String: Any]] ?? []
                    let components = parts.filter { ($0["kind"] as? String) == "component" }
                    let motorRef = v.components.first { $0.category.lowercased().contains("motor") }?.ref
                    let flown = real.vehicle
                    let usesFrame = flown?.frame != nil && real.generatedFrame != nil
                    let placedAll = flown.map { $0.assembly && $0.placements == components.count && $0.placed >= components.count * 9 / 10 } ?? false
                    let motorsPlaced = motorRef.map { flown?.placedRefs.contains($0) == true } ?? false
                    out.append((usesFrame && placedAll && motorsPlaced,
                                "real-parts drone is the generated one: frame \(flown?.frame.map { String(format: "%@ %.1f g, %.1f mm arm", $0.name, $0.frameG, $0.armMm) } ?? "none"), \(flown?.placed ?? 0) of \(components.count) components placed by assembly.json (\(flown?.placements ?? 0) read), motors \(motorsPlaced ? "placed" : "at standard tips")"))
                } else {
                    out.append((false, "real-parts drone: no docs/generative/drone/assembly.json to place the components"))
                }
            }
        } else {
            print("SKIP no sourced components at docs/components/drone.json: the built-in parts list flies")
        }
        return out
    }
}
