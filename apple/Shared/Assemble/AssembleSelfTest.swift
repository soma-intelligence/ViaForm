import Foundation
import simd

/// Track A2 on both platforms: Assemble on the user's own design.
enum AssembleSelfTest {
    /// `--assemble-selftest`: runs only these checks once the window is up (the iPad's full
    /// `--selftest` runs before its window), prints them and quits (0 when all pass).
    @MainActor static func runIfAsked() {
        guard ProcessInfo.processInfo.arguments.contains("--assemble-selftest") else { return }
        let results = checks()
        for (ok, what) in results { print(ok ? "PASS" : "FAIL", what) }
        let failed = results.filter { !$0.0 }.count
        print(failed == 0 ? "ALL PASS" : "\(failed) FAILED")
        fflush(stdout)
        exit(failed == 0 ? 0 : 1)
    }

    @MainActor static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let design = DesignModel()
        design.newDesign()
        for (id, p) in Self.chainSteps { design.run(id, p, quiet: true) }
        let flow = FlowModel()
        let asm = AssembleModel()
        asm.attach(design: design, flow: flow)
        out.append((asm.product == .design && asm.joints.count == 2, "A2 the open design's joints are the assembly's (\(asm.joints.count))"))
        out.append((asm.joints.allSatisfy { $0.parent != $0.child } && asm.mateWarnings.isEmpty, "A2 mate on a user design gives no warning \(asm.mateWarnings)"))
        let before = design.scene.meshes.first { $0.body == "Arm Block" }?.positions.first
        asm.setJoint("rev1", value: 30)
        let after = design.scene.meshes.first { $0.body == "Arm Block" }?.positions.first
        out.append((before != after, "A2 driving a joint in Assemble moves the design"))
        asm.computeMass()
        let massOffMain = asm.isBusy && asm.mass == nil
        asm.waitForChecks()
        out.append(((asm.mass?.totalKg ?? 0) > 0, "A2 mass properties come from the user's bodies"))
        out.append((massOffMain && !asm.isBusy, "A2-8 mass properties run on a worker: the call returns at once, busy until done"))
        // Stop (Command-.) ends a running check: busy no more, its result dropped.
        asm.checkInterference()
        let checking = asm.isBusy && asm.checkLabel != nil
        asm.stopWork()
        let stopped = !asm.isBusy && asm.checkLabel == nil
        let until = Date().addingTimeInterval(3)
        while Date() < until && asm.interference == nil { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        out.append((checking && stopped && asm.interference == nil, "A2-8 Stop ends an interference check and drops its result (checking \(checking), stopped \(stopped))"))
        design.run("joint.delete", ["joint": "Rev2"])
        asm.syncFromDesign()
        out.append((asm.joints.count == 1, "A2 a joint deleted in the design leaves the assembly"))
        design.undo()
        asm.syncFromDesign()
        out.append((asm.joints.count == 2, "A2 undo in the design brings the joint back into the assembly"))
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-a2-selftest.viaform")
        // Writes a real project first (design and board), then the assembly into it.
        _ = Self.wait { await Self.saveProject(design, to: url) }
        asm.editJoint("rev1", ["motor": ["part": "lib:feetech/STS3215"]])
        out.append((asm.saveInto(url) == nil, "A2 assembly.json is written into the project"))
        let reopened = AssembleModel()
        reopened.attach(design: design, flow: flow)
        reopened.openFrom(url)
        out.append((reopened.joints.first?.motor?.part == "lib:feetech/STS3215", "A2 a reopened project keeps the motors typed in Assemble"))
        reopened.editJoint("rev1", ["damping": 0.5])
        reopened.undo()
        out.append((reopened.joints.count == 2, "A2 undo in Assemble mates to the design again (\(reopened.joints.count) joints)"))
        reopened.close()
        out.append((reopened.product == .design && reopened.joints.count == 2 && reopened.joints.first?.motor == nil && !reopened.canUndo,
                    "A2 close empties the assembly: motors and history go, the design's joints are mated again"))
        // Joint dialog (A2, Fusion's Joint on the Mac, the same session on the iPad).
        let d2 = DesignModel()
        d2.newDesign()
        for (id, p) in Self.twoPartSteps { d2.run(id, p, quiet: true) } // Base and Arm, no joint
        let s = JointSession.of(d2)
        d2.genericCommand = d2.commands.first { $0.id == "joint.create" }
        s.ensureStarted()
        out.append((s.kind == .joint && s.name == "Rev1", "A2 Joint starts as Revolute named Rev1 (\(s.name))"))
        out.append((s.missingInput() != nil, "A2 OK waits for both parts"))
        let timelineBefore = d2.snapshot.timeline.count
        if let top = Self.facePick(d2, body: "Base Block", normal: [0, 0, 1]) { s.take(top) }
        if let bottom = Self.facePick(d2, body: "Arm Block", normal: [0, 0, -1]) { s.take(bottom) }
        out.append((s.applied && s.error == nil && DesignJointList.load(d2).count == 1, "A2 the joint previews once both parts are picked \(s.error ?? "")"))
        s.type = .slider
        out.append((s.command()?.1["type"] as? String == "slider" && s.name == "Slider1", "A2 the Motion tab type changes the preview and the name (\(s.name))"))
        let serialBefore = d2.lastRun?.serial ?? 0
        s.commit()
        out.append((DesignJointList.load(d2).map(\.name) == ["Slider1"] && d2.genericCommand == nil, "A2 OK keeps one joint \(DesignJointList.load(d2).map(\.name))"))
        out.append(((d2.lastRun?.serial ?? 0) > serialBefore && d2.lastRun?.id == "joint.create" && d2.lastRun?.ok == true,
                    "A2-1 OK runs through the model, so its run serial moves (\(serialBefore) to \(d2.lastRun?.serial ?? 0), \(d2.lastRun?.id ?? "none"))"))
        d2.undo()
        out.append((DesignJointList.load(d2).isEmpty && d2.snapshot.timeline.count == timelineBefore, "A2 one undo takes the joint back, animation left no step"))
        // Same part twice: refused, nothing kept.
        d2.genericCommand = d2.commands.first { $0.id == "joint.create" }
        s.ensureStarted()
        if let top = Self.facePick(d2, body: "Base Block", normal: [0, 0, 1]) { s.take(top) }
        if let side = Self.facePick(d2, body: "Base Block", normal: [1, 0, 0]) { s.take(side) }
        out.append((s.error != nil && !s.applied, "A2 a joint on one part twice is refused: \(s.error ?? "no message")"))
        s.cancel()
        out.append((DesignJointList.load(d2).isEmpty && d2.snapshot.timeline.count == timelineBefore, "A2 a joint on one part twice leaves no trace"))
        // A2-7: before the history moves, a joint preview goes: its checkpoint and its 30 Hz timer.
        d2.genericCommand = d2.commands.first { $0.id == "joint.create" }
        s.ensureStarted()
        if let top = Self.facePick(d2, body: "Base Block", normal: [0, 0, 1]) { s.take(top) }
        if let bottom = Self.facePick(d2, body: "Arm Block", normal: [0, 0, -1]) { s.take(bottom) }
        let animating = s.applied && s.isAnimating
        d2.abandonPreviews()
        out.append((animating && !s.holdsPreview && !s.isAnimating && d2.genericCommand == nil && DesignJointList.load(d2).isEmpty
                    && d2.snapshot.timeline.count == timelineBefore,
                    "A2-7 abandoning previews cancels the joint dialog, its checkpoint and its timer (was animating: \(animating))"))
        // As-built, Rigid Group, Drive, Motion Link, Limits, Contact Sets build their commands.
        out.append((Self.paramsOK(d2), "A2 every assemble dialog builds its engine command"))
        // The sample projects open as projects.
        out.append((SampleProjects.url(.arm) != nil && SampleProjects.url(.hand) != nil, "A2 the arm and hand samples ship in the app"))
        let sd = DesignModel(), sflow = FlowModel(), sasm = AssembleModel()
        let ctx = ProjectFiles.Context(design: sd, pcb: PCBModel(sample: false), bom: BomModel(), flow: sflow, assemble: sasm)
        sasm.attach(design: sd, flow: sflow)
        let readsBefore = sasm.projectReads
        let opened = Self.wait { await SampleProjects.open(.hand, in: ctx) }
        out.append((opened && sasm.joints.count == 17 && sasm.mateWarnings.isEmpty, "A2 the hand sample opens as a project with its 17 joints (\(sasm.joints.count)) \(sasm.mateWarnings)"))
        out.append((!sflow.isProjectFile, "A2 a sample opens untitled: Save asks where"))
        out.append((sasm.projectReads - readsBefore == 1 && sflow.product == SampleProjects.Name.hand.product,
                    "A2-11 a sample's assembly is read once and its pipeline is named after it (\(sasm.projectReads - readsBefore) reads, \(sflow.product))"))
        sasm.checkInterference()
        sasm.waitForChecks()
        out.append((sasm.interference?.isEmpty == true, "A2 the hand sample has no interference at home (\(sasm.interference?.count ?? -1))"))
        // A2-3: New Design and a design file opened leave nothing of the last project's assembly.
        ProjectFiles.newDesign(sd, in: ctx)
        out.append((sasm.joints.isEmpty && sasm.product == .design && sasm.interference == nil,
                    "A2-3 New Design leaves no assembly of the last project (\(sasm.joints.count) joints)"))
        _ = Self.wait { await SampleProjects.open(.hand, in: ctx) }
        let sc = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-a2-twopart.sc")
        try? FileManager.default.removeItem(at: sc)
        d2.save(to: sc)
        let handJoints = sasm.joints.count
        ProjectFiles.open(sc, design: sd, in: ctx)
        out.append((handJoints == 17 && sasm.joints.isEmpty && sd.snapshot.bodies.count == 2,
                    "A2-3 a design file opened over a project leaves no assembly of it (\(handJoints) then \(sasm.joints.count) joints)"))
        try? FileManager.default.removeItem(at: sc)
        out += undoChecks()
        #if os(iOS)
        // A2-6: while a joint dialog runs, the rail footer under the tool column is its tile.
        d2.genericCommand = d2.commands.first { $0.id == "joint.create" }
        let footer = TouchJointChrome.railFooter(d2, runningTool: true)
        d2.genericCommand = nil
        out.append((footer == .joint && TouchJointChrome.railFooter(d2, runningTool: false) == nil,
                    "A2-6 iPad: the rail footer is the joint panel while a joint dialog runs (\(String(describing: footer)))"))
        #endif
        #if os(macOS)
        // A2-5: Open Sample asks before replacing the open project; Cancel keeps it.
        var asked: String?
        AssembleRibbon.openSample(.arm, design: sd) { _, verb, _ in asked = verb }
        out.append((asked == String(localized: "Open Sample") && sasm.joints.isEmpty,
                    "A2-5 Open Sample goes through the discard check first (asked: \(asked ?? "no"))"))
        #endif
        return out
    }

    /// A2-9 and A4-1: Command-Z on the design stages follows one rule on both platforms: the
    /// drawing while it is open, the assembly in Assemble when it was edited last, else the design.
    @MainActor static func undoChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let design = DesignModel()
        design.newDesign()
        for (id, p) in Self.chainSteps { design.run(id, p, quiet: true) }
        let asm = AssembleModel()
        asm.attach(design: design, flow: FlowModel(service: RustFlow(), autosave: nil))
        asm.editJoint("rev1", ["damping": 0.5])
        let afterAsmEdit = DesignUndoRoute.pick(design: design, assemble: asm, onAssembleStage: true)
        let elsewhere = DesignUndoRoute.pick(design: design, assemble: asm, onAssembleStage: false)
        design.run("solid.box", ["length": 4, "width": 4, "height": 4, "corner": [40, 40, 0], "body_name": "Late"], quiet: true)
        let afterDesignEdit = DesignUndoRoute.pick(design: design, assemble: asm, onAssembleStage: true)
        out.append((afterAsmEdit == .assembly && elsewhere == .design && afterDesignEdit == .design,
                    "A2-9 Undo in Assemble reaches the assembly after its edit, the design after a design command (\(afterAsmEdit), \(afterDesignEdit))"))
        let d = DrawingModel.of(design)
        d.open()
        let route = DesignUndoRoute.pick(design: design, assemble: asm, onAssembleStage: true)
        d.close()
        out.append((route == .drawing, "A4-1 Undo with a drawing open reaches the drawing (\(route))"))
        asm.waitForChecks()
        return out
    }

    /// A face pick at the centre of the face of `body` whose normal is `normal`.
    @MainActor static func facePick(_ m: DesignModel, body: String, normal: SIMD3<Float>) -> Pick? {
        for (mi, mesh) in m.scene.meshes.enumerated() where mesh.body == body {
            var lo = SIMD3<Float>(repeating: .infinity), hi = SIMD3<Float>(repeating: -.infinity)
            var face: UInt32?
            for t in 0..<min(mesh.triFace.count, mesh.indices.count / 3) {
                let a = mesh.positions[Int(mesh.indices[3 * t])], b = mesh.positions[Int(mesh.indices[3 * t + 1])], c = mesh.positions[Int(mesh.indices[3 * t + 2])]
                let n = simd_normalize(simd_cross(b - a, c - a))
                guard simd_dot(n, normal) > 0.99, face == nil || face == mesh.triFace[t] else { continue }
                face = mesh.triFace[t]
                for v in [a, b, c] { lo = simd_min(lo, v); hi = simd_max(hi, v) }
            }
            if let face {
                let p = SIMD3<Double>((lo + hi) / 2)
                return .face(mesh: mi, face: face, point: p, normal: SIMD3<Double>(normal))
            }
        }
        return nil
    }

    /// Each remaining assemble dialog, given minimal inputs, builds its engine command with the
    /// keys its params doc requires.
    @MainActor static func paramsOK(_ m: DesignModel) -> Bool {
        let s = JointSession.of(m)
        let wanted: [(String, [String])] = [
            ("joint.as_built", ["type", "a", "b"]), ("joint.rigid_group", ["occurrences"]), ("joint.drive", ["joint", "value"]),
            ("joint.motion_link", ["a", "b", "ratio"]), ("joint.limits", ["joint"]), ("contact.enable_sets", ["enabled"]),
            ("component.create", ["name"]),
        ]
        var ok = true
        for (id, keys) in wanted {
            guard let info = m.commands.first(where: { $0.id == id }) else { ok = false; continue }
            m.genericCommand = info
            s.ensureStarted()
            s.occurrences = ["Base:1", "Arm:1"]
            s.driveJoint = "Rev1"
            s.linkA = "Rev1"
            s.linkB = "Rev2"
            s.componentName = "Part"
            let cmd = s.command()
            ok = ok && cmd?.0 == id && keys.allSatisfy { cmd?.1[$0] != nil }
            s.cancel()
        }
        return ok
    }

    /// Base (grounded), Arm, Hand and two revolutes, as in core/tests/asm_design.rs.
    nonisolated(unsafe) static let chainSteps: [(String, [String: Any])] = {
        func o(_ occ: String, _ z: Double) -> [String: Any] { ["occurrence": occ, "point": [0, 0, z], "z": [1, 0, 0], "x": [0, 1, 0]] }
        return twoPartSteps + [
            ("component.create", ["name": "Hand", "grounded": false]),
            ("solid.box", ["length": 10, "width": 10, "height": 20, "corner": [-5, -5, 50], "body_name": "Hand Block"]),
            ("component.activate", ["component": "root"]),
            ("joint.create", ["type": "revolute", "a": o("Base", 10), "b": o("Arm", 10), "flip": true, "name": "Rev1"]),
            ("joint.create", ["type": "revolute", "a": o("Arm", 50), "b": o("Hand", 50), "flip": true, "name": "Rev2"]),
        ]
    }()

    /// Base (grounded) and Arm, no joint.
    nonisolated(unsafe) static let twoPartSteps: [(String, [String: Any])] = [
        ("component.create", ["name": "Base", "grounded": true]),
        ("solid.box", ["length": 20, "width": 20, "height": 10, "corner": [-10, -10, 0], "body_name": "Base Block"]),
        ("component.activate", ["component": "root"]),
        ("component.create", ["name": "Arm", "grounded": false]),
        ("solid.box", ["length": 10, "width": 10, "height": 40, "corner": [-5, -5, 10], "body_name": "Arm Block"]),
        ("component.activate", ["component": "root"]),
    ]

    /// Saves `design` as a project with a fresh board, the path `ProjectFiles.save` takes.
    @MainActor static func saveProject(_ design: DesignModel, to url: URL) async -> Bool {
        try? FileManager.default.removeItem(at: url)
        return await BomModel().saveProject(url, design: design, pcb: PCBModel(sample: false))
    }

    /// Runs an async call to completion on the main run loop (the self tests are synchronous).
    @MainActor static func wait<T>(_ work: @escaping @MainActor () async -> T) -> T {
        var result: T?
        Task { @MainActor in result = await work() }
        let deadline = Date().addingTimeInterval(60)
        while result == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002)) }
        return result!
    }
}
