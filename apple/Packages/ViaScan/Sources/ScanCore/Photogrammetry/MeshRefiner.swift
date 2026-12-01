import Foundation
import simd

/// Brings fine detail into a coarse photogrammetry mesh from the photos themselves.
///
/// Apple's on-device reconstruction is limited to the `.reduced` level: engravings, sharp edges
/// and small relief are missing. This follows the idea of Vu, Labatut, Pons and Keriven,
/// "High Accuracy and Visibility-Consistent Dense Multiview Stereo" (TPAMI 2012), the mesh
/// refinement used by OpenMVS: the mesh is subdivided, then every vertex moves along its normal
/// to where the photos agree best. Agreement is the normalised cross correlation of a small
/// patch on the surface's tangent plane, seen from the best photo and up to four others. The
/// paper descends a gradient of that energy; here each vertex searches its normal line directly
/// (a per vertex plane sweep), which is simpler and parallel, then the displacements are
/// regularised over the mesh so textureless spots follow their neighbours. Two passes run, the
/// second with a finer range. Apple's point cloud is the control: a refinement that moves the
/// surface away from it is rejected.
public enum MeshRefiner {
    /// Test hook: positions, normals, raw displacements and confidences of each pass.
    nonisolated(unsafe) static var passHook: (([SIMD3<Float>], [SIMD3<Float>], [Float], [Float]) -> Void)?

    public struct Options: Sendable {
        /// Subdivision stops before the mesh passes this many triangles.
        public var maxTriangles = 1_600_000
        /// Photos kept for the photo consistency measure.
        public var maxViews = 40
        /// Long side of the grey photos used for matching.
        public var imageSide = 2048
        /// Patch half size in samples (3 gives a 7 x 7 patch).
        public var patchRadius = 3
        /// Reference pixels between patch samples.
        public var patchSpacing: Float = 2
        /// Depth steps on each side of the surface.
        public var steps = 8
        /// Least mean correlation for a vertex to count as matched.
        public var minCorrelation: Float = 0.7
        public var passes = 2
        public init() {}
    }

    public struct Report: Sendable {
        public var subdivisions = 0
        public var vertices = 0
        /// Share of vertices where the photos gave a confident position.
        public var confident: Float = 0
        /// Mean distance moved, meters.
        public var meanShift: Float = 0
        /// Median distance from Apple's points to the mesh, before and after (meters, 0 when not measured).
        public var pointErrorBefore: Float = 0
        public var pointErrorAfter: Float = 0
        public var accepted = true
        /// Mean edge after subdivision, meters.
        public var edge: Float = 0
    }

    public static func refine(_ input: ScanMesh, set: PhotoSet, images: URL, points: ColoredPoints?,
                              options: Options = Options(), progress: (Double) -> Void = { _ in }) throws -> (ScanMesh, Report) {
        var report = Report()
        var mesh = input.welded()
        mesh.uvs = []
        mesh.texture = nil
        mesh.colors = []
        guard mesh.triangleCount > 0, set.photos.count >= 2 else { return (input, report) }

        // Photos spread over the capture.
        let pick = Swift.stride(from: 0, to: set.photos.count, by: max(1, set.photos.count / options.maxViews)).map { set.photos[$0] }
        var grays = [GrayImage?](repeating: nil, count: pick.count)
        DispatchQueue.concurrentPerform(iterations: pick.count) { k in
            let g = GrayImage(url: images.appendingPathComponent(pick[k].file), maxSide: options.imageSide, oriented: pick[k].oriented)
            grays.withUnsafeMutableBufferPointer { $0[k] = g }
        }
        try Task.checkCancellation()
        struct View: PatchView { var toCam: simd_float4x4; var eye: SIMD3<Float>; var K: Intrinsics; var gray: GrayImage }
        let views: [View] = pick.indices.compactMap { k in
            guard let g = grays[k] else { return nil }
            let p = pick[k]
            return View(toCam: p.cameraToWorld.inverse, eye: p.eye,
                        K: p.intrinsics.scaled(from: SIMD2(Float(p.width), Float(p.height)), to: SIMD2(Float(g.width), Float(g.height))), gray: g)
        }
        grays = []
        guard views.count >= 2 else { return (input, report) }
        progress(0.1)

        // Subdivide until edges are about two matching pixels long.
        let center = mesh.bounds.center
        let footprint = views.map { simd_distance($0.eye, center) / $0.K.fx }.sorted()[views.count / 2]
        while mesh.meanEdgeLength > footprint * 2.8, mesh.triangleCount * 4 <= options.maxTriangles {
            mesh = mesh.subdivided()
            report.subdivisions += 1
        }
        try Task.checkCancellation()
        let base = mesh
        let n = mesh.vertexCount
        report.vertices = n
        let neighbors = mesh.vertexNeighbors()
        let edge = mesh.meanEdgeLength
        report.edge = edge
        progress(0.2)

        var moved = [Float](repeating: 0, count: n)
        for pass in 0..<options.passes {
            try Task.checkCancellation()
            mesh.computeNormals()
            // Occlusion: depth of the current mesh from each photo.
            let depthSide = PhotoViews.depthSide
            var depths = [[Float]](repeating: [], count: views.count)
            var depthK = [Intrinsics](repeating: Intrinsics(fx: 1, fy: 1, cx: 0, cy: 0), count: views.count)
            var depthSize = [SIMD2<Int>](repeating: .zero, count: views.count)
            let current = mesh
            DispatchQueue.concurrentPerform(iterations: views.count) { k in
                let v = views[k]
                let s = Float(depthSide) / Float(max(v.gray.width, v.gray.height))
                let w = max(1, Int(Float(v.gray.width) * s)), h = max(1, Int(Float(v.gray.height) * s))
                let K = v.K.scaled(from: SIMD2(Float(v.gray.width), Float(v.gray.height)), to: SIMD2(Float(w), Float(h)))
                let d = DepthRaster.render(current, cameraToWorld: v.toCam.inverse, intrinsics: K, width: w, height: h)
                depths.withUnsafeMutableBufferPointer { $0[k] = d }
                depthK.withUnsafeMutableBufferPointer { $0[k] = K }
                depthSize.withUnsafeMutableBufferPointer { $0[k] = SIMD2(w, h) }
            }
            progress(0.2 + 0.35 * Double(pass) / Double(options.passes) + 0.05)

            // Search range: wide first, then around the first answer. Capped in photo pixels: on a
            // coarse mesh four edges can span decimetres, far past any error Apple's model has.
            let range = pass == 0 ? min(edge * 4, footprint * 24) : min(edge * 1.5, footprint * 8)
            var disp = [Float](repeating: 0, count: n)
            var conf = [Float](repeating: 0, count: n)
            let positions = mesh.positions, normals = mesh.normals
            let r = options.patchRadius, side = 2 * r + 1, S = options.steps
            let chunks = 64
            let chunkSize = (n + chunks - 1) / chunks
            disp.withUnsafeMutableBufferPointer { Db in
            conf.withUnsafeMutableBufferPointer { Cb in
                let Dp = Db, Cp = Cb
                DispatchQueue.concurrentPerform(iterations: chunks) { chunk in
                    var ref = [Float](repeating: 0, count: side * side)
                    var other = [Float](repeating: 0, count: side * side)
                    var scores = [Float](repeating: 0, count: 2 * S + 1)
                    var visible: [(Int, Float)] = []
                    let lo = chunk * chunkSize, hi = min(n, lo + chunkSize)
                    guard lo < hi else { return }
                    for v in lo..<hi {
                        let p = positions[v], nrm = normals[v]
                        guard simd_length_squared(nrm) > 0.5 else { continue }
                        // Photos that see this vertex, best first (facing and close).
                        visible.removeAll(keepingCapacity: true)
                        for (k, view) in views.enumerated() {
                            let toEye = view.eye - p
                            let dist = simd_length(toEye)
                            let cosine = simd_dot(nrm, toEye / dist)
                            guard cosine > 0.3 else { continue }
                            let q4 = view.toCam * SIMD4(p, 1)
                            let q = SIMD3(q4.x, q4.y, q4.z)
                            guard let uv = depthK[k].project(q) else { continue }
                            let u = Int(uv.x), w = Int(uv.y), sz = depthSize[k]
                            guard u >= 0, w >= 0, u < sz.x, w < sz.y else { continue }
                            let d0 = depths[k][w * sz.x + u]
                            guard d0 > 0, abs(-q.z - d0) < 0.01 * d0 + 2 * edge else { continue }
                            visible.append((k, cosine * view.K.fx / dist))
                        }
                        guard visible.count >= 2 else { continue }
                        visible.sort { $0.1 > $1.1 }
                        let refView = views[visible[0].0]
                        let others = visible.dropFirst().prefix(4).map { views[$0.0] }
                        // Patch on the tangent plane.
                        let step = simd_distance(refView.eye, p) / refView.K.fx * options.patchSpacing
                        let helper: SIMD3<Float> = abs(nrm.x) < 0.9 ? SIMD3(1, 0, 0) : SIMD3(0, 1, 0)
                        let t1 = simd_normalize(simd_cross(nrm, helper)) * step
                        let t2 = simd_cross(nrm, simd_normalize(t1)) * step
                        for i in 0..<scores.count { scores[i] = -2 }
                        for s in -S...S {
                            let delta = range * Float(s) / Float(S)
                            let c = p + nrm * delta
                            guard sample(refView, c, t1, t2, r, &ref), let refStats = stats(ref) else { continue }
                            var total: Float = 0, count: Float = 0
                            for o in others {
                                guard sample(o, c, t1, t2, r, &other), let os = stats(other) else { continue }
                                var dot: Float = 0
                                for i in 0..<ref.count { dot += (ref[i] - refStats.0) * (other[i] - os.0) }
                                total += dot / (refStats.1 * os.1)
                                count += 1
                            }
                            if count > 0 { scores[s + S] = total / count }
                        }
                        // Best depth, refined between steps with a parabola.
                        var bi = 0
                        for i in 1..<scores.count where scores[i] > scores[bi] { bi = i }
                        let best = scores[bi]
                        guard best > options.minCorrelation else { continue }
                        let valid = scores.filter { $0 > -2 }
                        let mean = valid.reduce(0, +) / Float(valid.count)
                        guard best - mean > 0.05 else { continue }
                        var offset = Float(bi - S)
                        if bi > 0, bi < scores.count - 1, scores[bi - 1] > -2, scores[bi + 1] > -2 {
                            let a = scores[bi - 1], b = scores[bi + 1]
                            let den = a - 2 * best + b
                            if den < 0 { offset += max(-0.5, min(0.5, 0.5 * (a - b) / den)) }
                        }
                        Dp[v] = range * offset / Float(S)
                        Cp[v] = best
                    }
                }
            }}
            progress(0.2 + 0.35 * Double(pass + 1) / Double(options.passes))

            // Outliers: a matched offset far from the median of its matched neighbours is a false match.
            let tolerance = range / Float(S) * 1.5
            var kept = conf
            for v in 0..<n where conf[v] > 0 {
                var near: [Float] = []
                for u in neighbors[v] where conf[Int(u)] > 0 { near.append(disp[Int(u)]) }
                guard near.count >= 2 else { kept[v] = 0; continue }
                near.sort()
                if abs(disp[v] - near[near.count / 2]) > tolerance { kept[v] = 0 }
            }
            conf = kept
            for v in 0..<n where conf[v] == 0 { disp[v] = 0 }
            passHook?(positions, normals, disp, conf)
            // Regularise: matched vertices keep most of their own answer, the rest follow their neighbours.
            var field = disp
            let lambda: Float = 1
            for _ in 0..<16 {
                var next = field
                for v in 0..<n {
                    let nb = neighbors[v]
                    guard !nb.isEmpty else { continue }
                    var sum: Float = 0
                    for u in nb { sum += field[Int(u)] }
                    let c = conf[v] > 0 ? conf[v] * 2 : 0
                    next[v] = (c * disp[v] + lambda * sum / Float(nb.count)) / (c + lambda)
                }
                field = next
            }
            for v in 0..<n {
                let d = max(-range, min(range, field[v]))
                mesh.positions[v] += normals[v] * d
                moved[v] += d
            }
            if pass == 0 { report.confident = Float(conf.filter { $0 > 0 }.count) / Float(n) }
        }
        mesh = mesh.smoothed(iterations: 1, lambda: 0.25, mu: -0.26)
        mesh.computeNormals()
        report.meanShift = moved.reduce(0) { $0 + abs($1) } / Float(n)
        progress(0.95)

        // Control against Apple's point cloud.
        if let points, points.positions.count > 100 {
            report.pointErrorBefore = medianDistance(points, to: base)
            report.pointErrorAfter = medianDistance(points, to: mesh)
            if report.pointErrorAfter > report.pointErrorBefore * 1.3 + edge * 0.5 {
                report.accepted = false
                var kept = base
                kept.computeNormals()
                progress(1)
                return (kept, report)
            }
        }
        progress(1)
        return (mesh, report)
    }

    /// Grey values of a patch around `c` (tangent axes `t1`, `t2`) in one photo. False when any sample is outside.
    @inline(__always)
    static func sample(_ view: some PatchView, _ c: SIMD3<Float>, _ t1: SIMD3<Float>, _ t2: SIMD3<Float>, _ r: Int, _ out: inout [Float]) -> Bool {
        var i = 0
        for y in -r...r {
            for x in -r...r {
                let p = c + t1 * Float(x) + t2 * Float(y)
                let q4 = view.toCam * SIMD4(p, 1)
                guard let uv = view.K.project(SIMD3(q4.x, q4.y, q4.z)), let g = view.gray.sample(uv.x, uv.y) else { return false }
                out[i] = g
                i += 1
            }
        }
        return true
    }

    /// Mean and norm of the centred patch, nil for a flat patch that cannot be matched.
    @inline(__always)
    static func stats(_ v: [Float]) -> (Float, Float)? {
        var sum: Float = 0
        for x in v { sum += x }
        let mean = sum / Float(v.count)
        var ss: Float = 0
        for x in v { ss += (x - mean) * (x - mean) }
        // Below about 2 grey levels of spread the patch is noise.
        guard ss > Float(v.count) * 4 else { return nil }
        return (mean, ss.squareRoot())
    }

    /// Median distance from a sample of the points to the nearest mesh vertex.
    static func medianDistance(_ points: ColoredPoints, to mesh: ScanMesh) -> Float {
        let cell = max(mesh.meanEdgeLength * 2, 1e-4)
        var grid: [SIMD3<Int32>: [Int32]] = [:]
        for (i, p) in mesh.positions.enumerated() { grid[SIMD3<Int32>((p / cell).rounded(.down)), default: []].append(Int32(i)) }
        let step = max(1, points.positions.count / 4000)
        var dists: [Float] = []
        for i in Swift.stride(from: 0, to: points.positions.count, by: step) {
            let p = points.positions[i]
            let c = SIMD3<Int32>((p / cell).rounded(.down))
            var best = Float.greatestFiniteMagnitude
            for dz: Int32 in -1...1 { for dy: Int32 in -1...1 { for dx: Int32 in -1...1 {
                for j in grid[c &+ SIMD3(dx, dy, dz)] ?? [] { best = min(best, simd_distance_squared(mesh.positions[Int(j)], p)) }
            } } }
            dists.append(best == .greatestFiniteMagnitude ? cell * 2 : best.squareRoot())
        }
        dists.sort()
        return dists.isEmpty ? 0 : dists[dists.count / 2]
    }
}

protocol PatchView {
    var toCam: simd_float4x4 { get }
    var K: Intrinsics { get }
    var gray: GrayImage { get }
}

extension ScanMesh {
    /// Mean length of the triangle edges.
    public var meanEdgeLength: Float {
        guard triangleCount > 0 else { return 0 }
        let step = max(1, triangleCount / 20000)
        var sum: Float = 0
        var n = 0
        for t in Swift.stride(from: 0, to: triangleCount, by: step) {
            let (a, b, c) = triangle(t)
            sum += simd_distance(a, b) + simd_distance(b, c) + simd_distance(c, a)
            n += 3
        }
        return sum / Float(n)
    }

    /// Merges vertices at the same position (meshes split along texture seams), keeping the first one's attributes.
    public func welded(tolerance: Float = 1e-5) -> ScanMesh {
        var map = [UInt32](repeating: 0, count: vertexCount)
        var first: [SIMD3<Int32>: UInt32] = [:]
        var keep: [Int] = []
        for (i, p) in positions.enumerated() {
            let key = SIMD3<Int32>((p / tolerance).rounded(.toNearestOrEven))
            if let j = first[key] { map[i] = j } else {
                let j = UInt32(keep.count)
                first[key] = j
                map[i] = j
                keep.append(i)
            }
        }
        var out = ScanMesh()
        out.positions = keep.map { positions[$0] }
        if hasColors { out.colors = keep.map { colors[$0] } }
        out.indices.reserveCapacity(indices.count)
        for t in 0..<triangleCount {
            let a = map[Int(indices[t * 3])], b = map[Int(indices[t * 3 + 1])], c = map[Int(indices[t * 3 + 2])]
            guard a != b, b != c, a != c else { continue }
            out.indices += [a, b, c]
        }
        out.computeNormals()
        return out
    }

    /// Splits every triangle in four at its edge midpoints. Colours are interpolated; UVs and texture are dropped.
    public func subdivided() -> ScanMesh {
        var out = ScanMesh()
        out.positions = positions
        let colored = hasColors
        if colored { out.colors = colors }
        var mid: [UInt64: UInt32] = [:]
        mid.reserveCapacity(indices.count)
        func midpoint(_ a: UInt32, _ b: UInt32) -> UInt32 {
            let key = UInt64(min(a, b)) << 32 | UInt64(max(a, b))
            if let m = mid[key] { return m }
            let m = UInt32(out.positions.count)
            out.positions.append((positions[Int(a)] + positions[Int(b)]) * 0.5)
            if colored { out.colors.append((colors[Int(a)] + colors[Int(b)]) * 0.5) }
            mid[key] = m
            return m
        }
        out.indices.reserveCapacity(indices.count * 4)
        for t in 0..<triangleCount {
            let a = indices[t * 3], b = indices[t * 3 + 1], c = indices[t * 3 + 2]
            let ab = midpoint(a, b), bc = midpoint(b, c), ca = midpoint(c, a)
            out.indices += [a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]
        }
        out.computeNormals()
        return out
    }
}
