import SceneKit
import SwiftUI
import simd

/// The Stress test in 3D: the part (plain, or coloured by the chosen field after a run), its
/// fixtures' faces in the support colour, its loads' faces in the load colour with arrow glyphs,
/// and a marker where the shown case is critical. Camera, lights and backdrop are a
/// [`GenerateScene`] of its own (orbit, pan, zoom and framing as in Generate); the content hangs
/// under its z-up root, world mm.
@MainActor
final class StressScene {
    let base: GenerateScene
    private let partNode = SCNNode()
    private let facesNode = SCNNode()
    private let markerNode = SCNNode()
    private var shownPart: (mesh: Int, preview: Int, result: Bool)?
    private var shownOverlay: Int?
    private var framedMesh: Int?

    static let partName = "stress.part"

    init(theme: ViewportTheme) {
        base = GenerateScene(theme: theme)
        partNode.name = Self.partName
        [partNode, facesNode, markerNode].forEach(base.root.addChildNode)
    }

    /// Brings the scene up to date with the model.
    func update(_ model: StressModel) {
        let result = model.showResult && model.preview != nil
        if shownPart == nil || shownPart! != (model.meshVersion, model.previewVersion, result) {
            shownPart = (model.meshVersion, model.previewVersion, result)
            partNode.childNodes.forEach { $0.removeFromParentNode() }
            partNode.geometry = nil
            if result, let p = model.preview, !p.isEmpty {
                partNode.geometry = p.geometry()
            } else if let m = model.mesh {
                partNode.geometry = StressModel.plain(m).geometry()
            }
        }
        if framedMesh != model.meshVersion {
            framedMesh = model.meshVersion
            home(model)
        }
        var h = Hasher()
        h.combine(model.meshVersion)
        h.combine(model.fixtures)
        h.combine(model.cases)
        h.combine(model.activeCase)
        h.combine(model.selected)
        h.combine(model.placing)
        h.combine(result)
        h.combine(model.previewVersion)
        h.combine(model.shownCase)
        let key = h.finalize()
        if shownOverlay != key {
            shownOverlay = key
            buildOverlay(model, faint: result)
        }
    }

    func home(_ model: StressModel) {
        let (lo, hi) = model.bounds
        base.yaw = -0.9
        base.pitch = 0.55
        base.fit(lo, hi)
    }

    private var scale: Double = 40

    private func buildOverlay(_ model: StressModel, faint: Bool) {
        facesNode.childNodes.forEach { $0.removeFromParentNode() }
        markerNode.childNodes.forEach { $0.removeFromParentNode() }
        guard let mesh = model.mesh else { return }
        let (lo, hi) = model.bounds
        scale = max(simd_length(hi - lo), 1)
        if !model.automatic {
            for f in model.fixtures {
                guard let face = f.face else { continue }
                let on = model.selected == .fixture(f.id)
                facesNode.addChildNode(Self.faceNode(mesh, face.triangles, color: GenerateScene.supportColor,
                                                     alpha: on ? 0.85 : (faint ? 0.25 : 0.6), lift: scale * 0.002))
                facesNode.addChildNode(Self.fixtureGlyph(face, scale: scale, opacity: faint && !on ? 0.4 : 1))
            }
            for (ci, c) in model.cases.enumerated() {
                let other = ci != model.activeCase
                for l in c.loads {
                    guard let face = l.face else { continue }
                    let on = model.selected == .load(l.id)
                    let a = on ? 0.85 : ((faint || other) ? 0.2 : 0.6)
                    facesNode.addChildNode(Self.faceNode(mesh, face.triangles, color: GenerateScene.loadColor, alpha: a, lift: scale * 0.003))
                    facesNode.addChildNode(Self.loadGlyph(l, mesh: mesh, scale: scale, opacity: (other || faint) && !on ? 0.35 : 1))
                }
            }
        }
        // Where the shown case is critical.
        if faint, let r = model.shownResult, r.criticalAt.x.isFinite {
            let m = GenerateScene.material(SIMD3(1, 1, 1), alpha: 1)
            let s = SCNSphere(radius: scale * 0.018)
            s.materials = [m]
            let dot = SCNNode(geometry: s)
            dot.simdPosition = SIMD3<Float>(r.criticalAt)
            let halo = SCNSphere(radius: scale * 0.04)
            halo.materials = [GenerateScene.material(SIMD3(0.9, 0.15, 0.2), alpha: 0.45)]
            let ringNode = SCNNode(geometry: halo)
            ringNode.simdPosition = SIMD3<Float>(r.criticalAt)
            [dot, ringNode].forEach {
                $0.renderingOrder = 30
                $0.geometry?.firstMaterial?.readsFromDepthBuffer = false
                markerNode.addChildNode($0)
            }
        }
    }

    /// The picked triangles, lifted off the part a little so they never fight its surface.
    static func faceNode(_ m: StudyMesh, _ tris: [Int], color: SIMD3<Double>, alpha: Double, lift: Double) -> SCNNode {
        var pos: [SIMD3<Float>] = []
        pos.reserveCapacity(tris.count * 3)
        func at(_ i: UInt32) -> SIMD3<Float> { let k = Int(i) * 3; return SIMD3(m.positions[k], m.positions[k + 1], m.positions[k + 2]) }
        for t in tris where 3 * t + 2 < m.indices.count {
            let a = at(m.indices[3 * t]), b = at(m.indices[3 * t + 1]), c = at(m.indices[3 * t + 2])
            let n = simd_cross(b - a, c - a)
            let l = simd_length(n)
            let off = l > 0 ? n / l * Float(lift) : .zero
            pos += [a + off, b + off, c + off]
        }
        guard !pos.isEmpty else { return SCNNode() }
        let data = pos.withUnsafeBufferPointer { Data(buffer: $0) }
        let src = SCNGeometrySource(data: data, semantic: .vertex, vectorCount: pos.count, usesFloatComponents: true,
                                    componentsPerVector: 3, bytesPerComponent: 4, dataOffset: 0, dataStride: MemoryLayout<SIMD3<Float>>.stride)
        let el = SCNGeometryElement(indices: (0..<UInt32(pos.count)).map { $0 }, primitiveType: .triangles)
        let g = SCNGeometry(sources: [src], elements: [el])
        g.materials = [GenerateScene.material(color, alpha: alpha)]
        let node = SCNNode(geometry: g)
        node.renderingOrder = 10
        return node
    }

    /// Short ground hatches behind a held face: it reads as fixed, not loaded.
    static func fixtureGlyph(_ f: FacePick, scale: Double, opacity: Double) -> SCNNode {
        let group = SCNNode()
        let n = f.normal
        let helper = abs(n.z) < 0.9 ? Vec3(0, 0, 1) : Vec3(1, 0, 0)
        let e1 = simd_normalize(simd_cross(n, helper)), e2 = simd_cross(n, e1)
        let m = GenerateScene.material(GenerateScene.supportColor, alpha: opacity, constant: false)
        let r = scale * 0.08, len = scale * 0.05
        for k in 0..<6 {
            let t = Double(k) / 6 * 2 * .pi
            let p = f.center + (e1 * cos(t) + e2 * sin(t)) * r * 0.6
            group.addChildNode(GenerateScene.rod(p, p + n * len, radius: scale * 0.004, material: m))
        }
        return group
    }

    typealias FacePick = StressModel.FacePick

    /// A force's arrow into its face, arrows over a pressed face, an arc about a torque's axis.
    static func loadGlyph(_ l: StressModel.Load, mesh: StudyMesh, scale: Double, opacity: Double) -> SCNNode {
        let m = GenerateScene.material(GenerateScene.loadColor, alpha: opacity, constant: false)
        let lc = GenerateScene.loadColor
        m.emission.contents = GenerateColor(red: lc.x * 0.35, green: lc.y * 0.35, blue: lc.z * 0.35, alpha: 1)
        let length = scale * 0.3
        guard let face = l.face else { return SCNNode() }
        switch l.kind {
        case .force:
            let d = l.force
            guard simd_length(d) > 0 else { return SCNNode() }
            return GenerateScene.arrow(tip: face.center, direction: d, length: length, material: m)
        case .pressure:
            let group = SCNNode()
            let d = l.value >= 0 ? -face.normal : face.normal
            // Up to five arrows on triangles spread over the face.
            let step = max(face.triangles.count / 5, 1)
            for t in stride(from: 0, to: face.triangles.count, by: step).prefix(5) {
                let c = StressEngine.faceFrame(mesh, triangles: [face.triangles[t]]).center
                group.addChildNode(GenerateScene.arrow(tip: c, direction: d, length: length * 0.4, material: m))
            }
            return group
        case .torque:
            let group = SCNNode()
            let axis = face.normal
            let helper = abs(axis.z) < 0.9 ? Vec3(0, 0, 1) : Vec3(1, 0, 0)
            let e1 = simd_normalize(simd_cross(axis, helper)), e2 = simd_cross(axis, e1)
            let radius = scale * 0.12
            let sign: Double = l.value >= 0 ? 1 : -1
            let sweep = 1.5 * Double.pi, steps = 24
            let c = face.center + axis * scale * 0.02
            func point(_ t: Double) -> Vec3 { c + (e1 * cos(sign * t) + e2 * sin(sign * t)) * radius }
            for k in 0..<steps {
                group.addChildNode(GenerateScene.rod(point(sweep * Double(k) / Double(steps)), point(sweep * Double(k + 1) / Double(steps)),
                                                     radius: length * 0.025, material: m))
            }
            let end = point(sweep)
            let tangent = (-e1 * sin(sign * sweep) + e2 * cos(sign * sweep)) * sign
            group.addChildNode(GenerateScene.arrow(tip: end + tangent * length * 0.2, direction: tangent, length: length * 0.25, material: m))
            return group
        }
    }

    /// The part's surface point and triangle under a view point, world mm.
    func hit(_ view: SCNView, _ p: CGPoint) -> (point: Vec3, triangle: Int?)? {
        let hits = view.hitTest(p, options: [.searchMode: SCNHitTestSearchMode.all.rawValue, .ignoreHiddenNodes: true])
        guard let h = hits.first(where: { $0.node === partNode }) else { return nil }
        let w = base.root.simdConvertPosition(SIMD3<Float>(Float(h.worldCoordinates.x), Float(h.worldCoordinates.y), Float(h.worldCoordinates.z)), from: nil)
        return (Vec3(w), h.faceIndex >= 0 ? h.faceIndex : nil)
    }
}

// MARK: Viewport

/// The Stress test's 3D view: a click or tap on the part places the armed fixture or load (or
/// picks one), any drag orbits. Mac: right or middle drag (or Shift) pans, the wheel and pinch
/// zoom. Touch: one finger orbits, two pan, pinch zooms.
@MainActor
struct StressViewport {
    let model: StressModel
    let scene: StressScene

    func makeCoordinator() -> Coordinator { Coordinator(model: model, scene: scene) }

    @MainActor
    final class Coordinator: NSObject {
        let model: StressModel
        let scene: StressScene
        var travelled: CGFloat = 0

        init(model: StressModel, scene: StressScene) {
            self.model = model
            self.scene = scene
        }

        func click(_ p: CGPoint, in view: SCNView) {
            let h = scene.hit(view, p)
            // The result's surface may number its triangles apart from the part's.
            let onPart = !(model.showResult && model.preview != nil)
            model.tap(at: h?.point, triangle: onPart ? h?.triangle : nil)
        }

        func orbit(by d: CGSize) {
            travelled += abs(d.width) + abs(d.height)
            scene.base.orbit(dx: d.width, dy: d.height)
        }

        func pan(by d: CGSize, in view: SCNView) {
            scene.base.pan(dx: d.width, dy: d.height, height: view.bounds.height)
        }
    }
}

#if os(macOS)
extension StressViewport: NSViewRepresentable {
    func makeNSView(context: Context) -> StressSCNView {
        let v = StressSCNView()
        v.scene = scene.base.scene
        v.pointOfView = scene.base.cameraNode
        v.antialiasingMode = .multisampling4X
        v.coordinator = context.coordinator
        v.preferredFramesPerSecond = 120
        return v
    }

    func updateNSView(_ v: StressSCNView, context: Context) {}
}

final class StressSCNView: SCNView {
    var coordinator: StressViewport.Coordinator?
    private var last: CGPoint = .zero
    private var panning = false

    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        coordinator?.scene.base.resized(width: newSize.width, height: newSize.height)
    }

    private func point(_ e: NSEvent) -> CGPoint { convert(e.locationInWindow, from: nil) }

    override func mouseDown(with e: NSEvent) {
        last = point(e)
        panning = e.modifierFlags.contains(.shift)
        coordinator?.travelled = 0
    }

    override func mouseDragged(with e: NSEvent) {
        let p = point(e)
        let d = CGSize(width: p.x - last.x, height: p.y - last.y)
        last = p
        if panning { coordinator?.pan(by: d, in: self) } else { coordinator?.orbit(by: CGSize(width: d.width, height: -d.height)) }
    }

    override func mouseUp(with e: NSEvent) {
        if !panning, (coordinator?.travelled ?? 0) < 4 { coordinator?.click(point(e), in: self) }
        panning = false
    }

    override func rightMouseDown(with e: NSEvent) { last = point(e) }
    override func otherMouseDown(with e: NSEvent) { last = point(e) }
    override func rightMouseDragged(with e: NSEvent) { panDrag(e) }
    override func otherMouseDragged(with e: NSEvent) { panDrag(e) }

    private func panDrag(_ e: NSEvent) {
        let p = point(e)
        coordinator?.pan(by: CGSize(width: p.x - last.x, height: p.y - last.y), in: self)
        last = p
    }

    override func scrollWheel(with e: NSEvent) {
        let dy = e.hasPreciseScrollingDeltas ? e.scrollingDeltaY : e.scrollingDeltaY * 8
        coordinator?.scene.base.zoom(exp(-Double(dy) * 0.01))
    }

    override func magnify(with e: NSEvent) {
        coordinator?.scene.base.zoom(1 / max(1 + Double(e.magnification), 0.2))
    }
}
#else
extension StressViewport: UIViewRepresentable {
    func makeUIView(context: Context) -> StressSCNView {
        let v = StressSCNView()
        v.stressScene = scene
        v.scene = scene.base.scene
        v.pointOfView = scene.base.cameraNode
        v.antialiasingMode = .multisampling4X
        v.preferredFramesPerSecond = 120
        let c = context.coordinator
        let one = UIPanGestureRecognizer(target: c, action: #selector(Coordinator.oneFinger(_:)))
        one.maximumNumberOfTouches = 1
        let two = UIPanGestureRecognizer(target: c, action: #selector(Coordinator.twoFingers(_:)))
        two.minimumNumberOfTouches = 2
        let pinch = UIPinchGestureRecognizer(target: c, action: #selector(Coordinator.pinch(_:)))
        let tap = UITapGestureRecognizer(target: c, action: #selector(Coordinator.tap(_:)))
        [one, two, pinch, tap].forEach(v.addGestureRecognizer)
        two.delegate = c
        pinch.delegate = c
        return v
    }

    func updateUIView(_ v: StressSCNView, context: Context) {}
}

/// Tells the scene its shape, so the framing fits the view's width as well as its height.
final class StressSCNView: SCNView {
    weak var stressScene: StressScene?

    override func layoutSubviews() {
        super.layoutSubviews()
        stressScene?.base.resized(width: bounds.width, height: bounds.height)
    }
}

extension StressViewport.Coordinator: UIGestureRecognizerDelegate {
    @objc func oneFinger(_ g: UIPanGestureRecognizer) {
        guard let v = g.view else { return }
        let t = g.translation(in: v)
        orbit(by: CGSize(width: t.x, height: t.y))
        g.setTranslation(.zero, in: v)
    }

    @objc func twoFingers(_ g: UIPanGestureRecognizer) {
        guard let v = g.view as? SCNView else { return }
        let t = g.translation(in: v)
        pan(by: CGSize(width: t.x, height: -t.y), in: v)
        g.setTranslation(.zero, in: v)
    }

    @objc func pinch(_ g: UIPinchGestureRecognizer) {
        guard g.scale > 0 else { return }
        scene.base.zoom(1 / Double(g.scale))
        g.scale = 1
    }

    @objc func tap(_ g: UITapGestureRecognizer) {
        guard let v = g.view as? SCNView else { return }
        click(g.location(in: v), in: v)
    }

    nonisolated func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        true
    }
}
#endif
