import CoreGraphics
import SceneKit
import simd

/// The Fluid workspace in 3D: per case the domain box, the bodies (spinning about their motion
/// axis at a slowed rate, so blades read), the velocity slice of the result as a colour map, the
/// point probes and the FW-H surface. Two cases of a comparison sit side by side. Camera,
/// lights and backdrop are a `GenerateScene` of its own (z-up root, world mm).
@MainActor
final class FluidScene {
    let base: GenerateScene
    private let content = SCNNode()
    private var shownKey: String?
    /// Real rpm over shown rpm.
    static let slowdown = 400.0
    static let sliceName = "fluid.slice"
    static let bodyName = "fluid.body"

    /// STL meshes read once per path.
    private static var meshCache: [String: StudyMesh] = [:]

    init(theme: ViewportTheme) {
        base = GenerateScene(theme: theme)
        base.root.addChildNode(content)
    }

    struct Group {
        let caseJSON: [String: Any]
        let result: FluidResult?
    }

    /// Rebuilds the content when the cases or results changed.
    func update(_ groups: [Group], key: String) {
        guard key != shownKey else { return }
        shownKey = key
        content.childNodes.forEach { $0.removeFromParentNode() }
        var lo = SIMD3<Double>(repeating: .greatestFiniteMagnitude), hi = -lo
        var offset = 0.0
        for g in groups {
            let (node, glo, ghi) = Self.groupNode(g)
            let shift = offset - glo.x
            node.simdPosition = SIMD3(Float(shift), 0, 0)
            content.addChildNode(node)
            lo = simd_min(lo, glo + SIMD3(shift, 0, 0))
            hi = simd_max(hi, ghi + SIMD3(shift, 0, 0))
            offset += (ghi.x - glo.x) * 1.08
        }
        if lo.x <= hi.x { base.fit(lo, hi) }
    }

    func home() {
        if let (lo, hi) = bounds { base.fit(lo, hi) }
    }

    private var bounds: (SIMD3<Double>, SIMD3<Double>)? {
        let (a, b) = content.boundingBox
        guard a.x <= b.x else { return nil }
        return (SIMD3(Double(a.x), Double(a.y), Double(a.z)), SIMD3(Double(b.x), Double(b.y), Double(b.z)))
    }

    /// The nodes of one case, and the box they span (case units, mm).
    static func groupNode(_ g: Group) -> (SCNNode, SIMD3<Double>, SIMD3<Double>) {
        let node = SCNNode()
        let c = g.caseJSON
        let dom = c["domain"] as? [String: Any] ?? [:]
        let size = FluidJSON.vec3(dom["size"]) ?? SIMD3(100, 100, 100)
        let origin = FluidJSON.vec3(dom["origin"]) ?? -size / 2
        node.addChildNode(boxEdges(origin, origin + size))
        for b in c["bodies"] as? [[String: Any]] ?? [] {
            node.addChildNode(bodyNode(b))
        }
        if let r = g.result {
            if let s = r.slices.last, let n = sliceNode(s) { node.addChildNode(n) }
            for p in r.points { node.addChildNode(marker(p.position, color: SIMD3(1, 0.85, 0.2), radius: max(size.max() / 150, 0.5))) }
        }
        for s in (c["acoustics"] as? [String: Any])?["surfaces"] as? [[String: Any]] ?? [] {
            if let n = surfaceNode(s) { node.addChildNode(n) }
        }
        return (node, origin, origin + size)
    }

    // MARK: Bodies

    static func bodyNode(_ b: [String: Any]) -> SCNNode {
        let holder = SCNNode()
        holder.name = bodyName
        let insideOut = b["inside_out"] as? Bool ?? false
        let material = SCNMaterial()
        material.lightingModel = .physicallyBased
        material.diffuse.contents = CGColor(srgbRed: 0.78, green: 0.80, blue: 0.84, alpha: insideOut ? 0.25 : 1)
        material.metalness.contents = 0.2
        material.roughness.contents = 0.45
        material.isDoubleSided = true
        if insideOut { material.transparency = 0.25 }
        let shapes: [[String: Any]] = (b["geometry"] as? [[String: Any]]) ?? ((b["geometry"] as? [String: Any]).map { [$0] } ?? [])
        let motion = b["motion"] as? [String: Any]
        let center = FluidJSON.vec3(motion?["center"]) ?? .zero
        let spinner = SCNNode()
        spinner.simdPosition = SIMD3(Float(center.x), Float(center.y), Float(center.z))
        holder.addChildNode(spinner)
        for s in shapes {
            guard let n = shapeNode(s, material: material) else { continue }
            n.simdPosition -= SIMD3(Float(center.x), Float(center.y), Float(center.z))
            spinner.addChildNode(n)
        }
        if (motion?["type"] as? String) == "rotation", let rpm = FluidJSON.num(motion?["rpm"]), rpm != 0 {
            let axis = FluidJSON.vec3(motion?["axis"]) ?? SIMD3(0, 0, 1)
            let shownRevPerS = rpm / 60 / slowdown
            let spin = SCNAction.rotate(by: CGFloat(2 * Double.pi * (rpm > 0 ? 1 : -1)),
                                        around: SCNVector3(Float(axis.x), Float(axis.y), Float(axis.z)),
                                        duration: 1 / max(abs(shownRevPerS), 1e-3))
            spinner.runAction(.repeatForever(spin))
        }
        return holder
    }

    static func shapeNode(_ s: [String: Any], material: SCNMaterial) -> SCNNode? {
        switch s["type"] as? String {
        case "mesh":
            guard let m = mesh(s["mesh"] as? [String: Any] ?? [:]) else { return nil }
            let n = SCNNode(geometry: StressModel.plain(m).geometry())
            n.geometry?.materials = [material]
            if let t = s["transform"] as? [String: Any] {
                if let ax = FluidJSON.vec3(t["axis"]), let deg = FluidJSON.num(t["angle_deg"]) {
                    n.simdOrientation = simd_quatf(angle: Float(deg * .pi / 180), axis: simd_normalize(SIMD3(Float(ax.x), Float(ax.y), Float(ax.z))))
                }
                if let tr = FluidJSON.vec3(t["translation"]) { n.simdPosition = SIMD3(Float(tr.x), Float(tr.y), Float(tr.z)) }
                if let sc = FluidJSON.num(t["scale"]) { n.simdScale = SIMD3(repeating: Float(sc)) }
            }
            return n
        case "sphere":
            let g = SCNSphere(radius: CGFloat(FluidJSON.num(s["radius"]) ?? 10))
            g.materials = [material]
            let n = SCNNode(geometry: g)
            if let c = FluidJSON.vec3(s["center"]) { n.simdPosition = SIMD3(Float(c.x), Float(c.y), Float(c.z)) }
            return n
        case "box":
            guard let lo = FluidJSON.vec3(s["min"]), let hi = FluidJSON.vec3(s["max"]) else { return nil }
            let d = hi - lo
            let g = SCNBox(width: CGFloat(d.x), height: CGFloat(d.y), length: CGFloat(d.z), chamferRadius: 0)
            g.materials = [material]
            let n = SCNNode(geometry: g)
            let c = (lo + hi) / 2
            n.simdPosition = SIMD3(Float(c.x), Float(c.y), Float(c.z))
            return n
        case "cylinder":
            let r = FluidJSON.num(s["radius"]) ?? 10
            let len = FluidJSON.num(s["length"]) ?? r * 6
            let g = SCNCylinder(radius: CGFloat(r), height: CGFloat(len))
            g.materials = [material]
            let n = SCNNode(geometry: g)
            let axis = FluidJSON.vec3(s["axis"]) ?? SIMD3(0, 0, 1)
            n.simdOrientation = simd_quatf(from: SIMD3(0, 1, 0), to: simd_normalize(SIMD3(Float(axis.x), Float(axis.y), Float(axis.z))))
            if let c = FluidJSON.vec3(s["center"]) { n.simdPosition = SIMD3(Float(c.x), Float(c.y), Float(c.z)) }
            return n
        default:
            return nil
        }
    }

    /// A mesh reference of a case: an STL path, inline vertices and triangles.
    static func mesh(_ ref: [String: Any]) -> StudyMesh? {
        if let path = ref["path"] as? String {
            if let m = meshCache[path] { return m }
            guard let m = try? StressEngine.readSTL(URL(fileURLWithPath: path)) else { return nil }
            meshCache[path] = m
            return m
        }
        guard let v = ref["vertices"] as? [Any], let t = ref["triangles"] as? [Any] else { return nil }
        var m = StudyMesh()
        for p in v { let a = FluidJSON.nums(p); if a.count == 3 { m.positions += a.map(Float.init) } }
        for tri in t { let a = FluidJSON.nums(tri); if a.count == 3 { m.indices += a.map { UInt32(max($0, 0)) } } }
        return m.triangleCount > 0 ? m : nil
    }

    // MARK: Slice

    /// The slice as a textured quad in its plane: speed from 0 (dark) to its peak (bright),
    /// solids left clear.
    static func sliceNode(_ s: FluidResult.Slice) -> SCNNode? {
        guard let image = sliceImage(s) else { return nil }
        let (nu, nv) = s.dims
        let w = Double(nu) * s.spacing, h = Double(nv) * s.spacing
        let plane = SCNPlane(width: CGFloat(w), height: CGFloat(h))
        let m = SCNMaterial()
        m.diffuse.contents = image
        m.lightingModel = .constant
        m.isDoubleSided = true
        m.transparency = 0.92
        m.writesToDepthBuffer = true
        m.diffuse.magnificationFilter = .nearest
        plane.materials = [m]
        let node = SCNNode(geometry: plane)
        node.name = sliceName
        var u = SIMD3<Float>(0, 0, 0), v = SIMD3<Float>(0, 0, 0)
        u[s.axes.0] = 1
        v[s.axes.1] = 1
        let n = simd_cross(u, v)
        // The quad's centre: the first point is half a cell in from the corner.
        var c = SIMD3<Float>(Float(s.origin.x), Float(s.origin.y), Float(s.origin.z))
        c += u * Float(w / 2 - s.spacing / 2) + v * Float(h / 2 - s.spacing / 2)
        node.simdTransform = simd_float4x4(SIMD4(u, 0), SIMD4(v, 0), SIMD4(n, 0), SIMD4(c, 1))
        return node
    }

    /// The slice speeds as an RGBA image, row 0 at the top (the second axis' high end).
    nonisolated static func sliceImage(_ s: FluidResult.Slice) -> CGImage? {
        let (nu, nv) = s.dims
        guard nu > 0, nv > 0, s.speed.count >= nu * nv else { return nil }
        let top = max(s.maxSpeed, 1e-9)
        var px = [UInt8](repeating: 0, count: nu * nv * 4)
        for j in 0..<nv {
            for i in 0..<nu {
                let val = s.speed[j * nu + i]
                let o = ((nv - 1 - j) * nu + i) * 4
                guard val.isFinite else { continue }
                let rgb = FluidColors.map(Double(val / top))
                px[o] = UInt8(rgb.x * 255)
                px[o + 1] = UInt8(rgb.y * 255)
                px[o + 2] = UInt8(rgb.z * 255)
                px[o + 3] = 255
            }
        }
        guard let provider = CGDataProvider(data: Data(px) as CFData) else { return nil }
        return CGImage(width: nu, height: nv, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: nu * 4,
                       space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                       provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }

    // MARK: Decorations

    static func marker(_ p: SIMD3<Double>, color: SIMD3<Double>, radius: Double) -> SCNNode {
        let g = SCNSphere(radius: CGFloat(radius))
        let m = SCNMaterial()
        m.diffuse.contents = CGColor(srgbRed: color.x, green: color.y, blue: color.z, alpha: 1)
        m.lightingModel = .constant
        g.materials = [m]
        let n = SCNNode(geometry: g)
        n.simdPosition = SIMD3(Float(p.x), Float(p.y), Float(p.z))
        return n
    }

    /// The FW-H permeable surface as a faint wire cylinder or box.
    static func surfaceNode(_ s: [String: Any]) -> SCNNode? {
        let m = SCNMaterial()
        m.diffuse.contents = CGColor(srgbRed: 0.35, green: 0.75, blue: 1, alpha: 1)
        m.fillMode = .lines
        m.lightingModel = .constant
        m.transparency = 0.35
        switch s["type"] as? String {
        case "permeable_cylinder":
            let r = FluidJSON.num(s["radius"]) ?? 10, len = FluidJSON.num(s["length"]) ?? 10
            let g = SCNCylinder(radius: CGFloat(r), height: CGFloat(len))
            g.radialSegmentCount = 24
            g.heightSegmentCount = 1
            g.materials = [m]
            let n = SCNNode(geometry: g)
            let axis = FluidJSON.vec3(s["axis"]) ?? SIMD3(0, 0, 1)
            n.simdOrientation = simd_quatf(from: SIMD3(0, 1, 0), to: simd_normalize(SIMD3(Float(axis.x), Float(axis.y), Float(axis.z))))
            if let c = FluidJSON.vec3(s["center"]) { n.simdPosition = SIMD3(Float(c.x), Float(c.y), Float(c.z)) }
            return n
        case "permeable_box":
            guard let half = FluidJSON.vec3(s["half"]) else { return nil }
            let g = SCNBox(width: CGFloat(2 * half.x), height: CGFloat(2 * half.y), length: CGFloat(2 * half.z), chamferRadius: 0)
            g.materials = [m]
            let n = SCNNode(geometry: g)
            if let c = FluidJSON.vec3(s["center"]) { n.simdPosition = SIMD3(Float(c.x), Float(c.y), Float(c.z)) }
            return n
        default:
            return nil
        }
    }

    /// The domain's twelve edges as thin lines.
    static func boxEdges(_ lo: SIMD3<Double>, _ hi: SIMD3<Double>) -> SCNNode {
        var pts: [SCNVector3] = []
        for i in 0..<8 {
            pts.append(SCNVector3(Float(i & 1 == 0 ? lo.x : hi.x), Float(i & 2 == 0 ? lo.y : hi.y), Float(i & 4 == 0 ? lo.z : hi.z)))
        }
        let edges: [Int32] = [0, 1, 2, 3, 4, 5, 6, 7, 0, 2, 1, 3, 4, 6, 5, 7, 0, 4, 1, 5, 2, 6, 3, 7]
        let g = SCNGeometry(sources: [SCNGeometrySource(vertices: pts)],
                            elements: [SCNGeometryElement(indices: edges, primitiveType: .line)])
        let m = SCNMaterial()
        m.diffuse.contents = CGColor(srgbRed: 0.55, green: 0.6, blue: 0.68, alpha: 1)
        m.lightingModel = .constant
        g.materials = [m]
        return SCNNode(geometry: g)
    }
}

/// The speed colour scale: dark blue at rest through teal and green to yellow at the peak
/// (stops of a perceptually ordered map, interpolated linearly).
enum FluidColors {
    static let stops: [SIMD3<Double>] = [
        SIMD3(0.07, 0.04, 0.33), SIMD3(0.17, 0.25, 0.56), SIMD3(0.12, 0.47, 0.56),
        SIMD3(0.13, 0.66, 0.51), SIMD3(0.48, 0.82, 0.32), SIMD3(0.99, 0.91, 0.14),
    ]

    nonisolated static func map(_ t: Double) -> SIMD3<Double> {
        let x = min(max(t.isFinite ? t : 0, 0), 1) * Double(stops.count - 1)
        let i = min(Int(x), stops.count - 2)
        let f = x - Double(i)
        return stops[i] + (stops[i + 1] - stops[i]) * f
    }
}
