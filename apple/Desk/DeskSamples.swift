#if os(macOS)
import Foundation
import simd

/// The showcase products built from the engine's own commands, for the Mac window's samples and
/// screenshots. The hand and the arm are sample projects (`SampleProjects`).
///
/// `--drone`: a 3 inch frame (centre plate, four arms, motor bells), the sample board sent to
/// 3D and mounted on the plate.
/// `--select=<body>` selects a body, `--pick-top=<body>` picks its top face, `--tool=<tool>`
/// arms a tool (raw value, for example pressPull).
enum DeskSamples {
    @MainActor
    static func drone(_ model: DesignModel, pcb: PCBModel) {
        model.newDesign()
        guard let b = pcb.project?.board else { return }
        // The plate leaves 6 mm each side of the board along x and 4 mm along y.
        let plate = (x: b.width + 12, y: b.height + 8, z: 3.0)
        let arm = 64.0
        var steps: [(String, [String: Any])] = [
            ("component.activate", ["component": "root"]),
            ("component.create", ["name": "Frame"]),
            ("solid.box", ["length": plate.x, "width": plate.y, "height": plate.z, "corner": [-plate.x / 2, -plate.y / 2, 0], "body_name": "Frame"]),
            ("solid.box", ["length": arm * 2 + plate.x, "width": 8, "height": plate.z, "corner": [-arm - plate.x / 2, -4, 0], "body_name": "Arms X"]),
            ("solid.box", ["length": 8, "width": arm * 2 + plate.y, "height": plate.z, "corner": [-4, -arm - plate.y / 2, 0], "body_name": "Arms Y"]),
        ]
        for (i, c) in [(arm + plate.x / 2, 0.0), (-arm - plate.x / 2, 0.0), (0.0, arm + plate.y / 2), (0.0, -arm - plate.y / 2)].enumerated() {
            steps.append(("component.activate", ["component": "root"]))
            steps.append(("component.create", ["name": "Motor \(i + 1)"]))
            steps.append(("solid.cylinder", ["base": [c.0, c.1, plate.z], "axis": [0, 0, 1], "radius": 7, "height": 9, "operation": "new"]))
        }
        steps.append(("component.activate", ["component": "root"]))
        for (id, p) in steps { model.run(id, p, quiet: true) }
        pcb.sendTo3D(model)
        PCBLink.mount(pcb, in: model, body: "Frame", at: [0, 0, plate.z], normal: [0, 0, 1])
        pcb.message = nil
        model.message = nil
        model.setView(.iso)
        model.zoomToFit()
    }

    /// Selection and tool flags, after a sample is built.
    @MainActor
    static func applySelectionFlags(_ model: DesignModel) {
        let args = ProcessInfo.processInfo.arguments
        if let b = args.first(where: { $0.hasPrefix("--select=") })?.dropFirst(9) {
            model.selectedBodies = [String(b)]
        }
        if let b = args.first(where: { $0.hasPrefix("--pick-top=") })?.dropFirst(11) {
            pickTop(String(b), model)
        }
        if let t = args.first(where: { $0.hasPrefix("--tool=") })?.dropFirst(7), let tool = Tool(rawValue: String(t)) {
            model.tool = tool
        }
        // Opens the typed form of one engine command, for screenshots (e.g. --command=solid.fillet).
        if let id = args.first(where: { $0.hasPrefix("--command=") })?.dropFirst(10),
           let info = CADEngine.commands.first(where: { $0.id == String(id) }) {
            model.genericCommand = info
        }
    }

    /// Picks the top face of a body (the triangle facing +z the highest up), as a click would.
    @MainActor
    static func pickTop(_ body: String, _ model: DesignModel) {
        let scene = model.scene
        var best: Pick?
        var bestZ = -Double.infinity
        for (mi, m) in scene.meshes.enumerated() where m.body == body {
            var i = 0
            while i + 2 < m.indices.count {
                let a = m.positions[Int(m.indices[i])], b = m.positions[Int(m.indices[i + 1])], c = m.positions[Int(m.indices[i + 2])]
                let n = simd_normalize(simd_cross(b - a, c - a))
                let z = Double(max(a.z, b.z, c.z))
                if n.z > 0.99, z > bestZ {
                    bestZ = z
                    let centre = (a + b + c) / 3
                    best = .face(mesh: mi, face: m.triFace[i / 3], point: SIMD3(Double(centre.x), Double(centre.y), Double(centre.z)),
                                 normal: SIMD3(Double(n.x), Double(n.y), Double(n.z)))
                }
                i += 3
            }
        }
        if let best { model.selection = [best] }
    }
}
#endif
