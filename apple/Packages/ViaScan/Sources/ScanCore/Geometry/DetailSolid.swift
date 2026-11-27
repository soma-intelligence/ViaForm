import Foundation
import simd

/// Triangles of a mesh in a uniform grid, for closest point and ray queries.
public struct TriangleGrid: Sendable {
    public let mesh: ScanMesh
    let cell: Float
    let origin: SIMD3<Float>
    let dims: SIMD3<Int32>
    var cells: [Int32: [Int32]] = [:]

    public init(_ mesh: ScanMesh, cell: Float) {
        self.mesh = mesh
        self.cell = cell
        let b = mesh.bounds
        origin = b.min - cell
        dims = SIMD3<Int32>(((b.max - b.min) / cell).rounded(.up)) &+ 3
        for t in 0..<mesh.triangleCount {
            let (a, bb, c) = mesh.triangle(t)
            let lo = key3(simd_min(a, simd_min(bb, c))), hi = key3(simd_max(a, simd_max(bb, c)))
            for z in lo.z...hi.z { for y in lo.y...hi.y { for x in lo.x...hi.x {
                cells[(z * dims.y + y) * dims.x + x, default: []].append(Int32(t))
            } } }
        }
    }

    @inline(__always)
    func key3(_ p: SIMD3<Float>) -> SIMD3<Int32> {
        simd_clamp(SIMD3<Int32>(((p - origin) / cell).rounded(.down)), SIMD3(repeating: 0), dims &- 1)
    }

    /// Closest point on the mesh within `radius` cells, with its triangle and barycentric weights.
    public func closest(to p: SIMD3<Float>, radius: Int32 = 1) -> (point: SIMD3<Float>, triangle: Int, weights: SIMD3<Float>, distance: Float)? {
        let c = key3(p)
        var best: (SIMD3<Float>, Int, SIMD3<Float>, Float)?
        for dz in -radius...radius { for dy in -radius...radius { for dx in -radius...radius {
            let k = c &+ SIMD3(dx, dy, dz)
            guard k.x >= 0, k.y >= 0, k.z >= 0, k.x < dims.x, k.y < dims.y, k.z < dims.z else { continue }
            for t in cells[(k.z * dims.y + k.y) * dims.x + k.x] ?? [] {
                let (a, b, cc) = mesh.triangle(Int(t))
                let (q, w) = Self.closestOnTriangle(p, a, b, cc)
                let d = simd_distance_squared(p, q)
                if best == nil || d < best!.3 { best = (q, Int(t), w, d) }
            }
        } } }
        return best.map { ($0.0, $0.1, $0.2, $0.3.squareRoot()) }
    }

    /// Distance to the first triangle hit along a ray, up to `maxDistance`. Marches cell by cell.
    public func raycast(from o: SIMD3<Float>, direction d: SIMD3<Float>, maxDistance: Float, skip: Float = 0) -> Float? {
        var t: Float = 0
        var visited = Set<Int32>()
        var best = Float.greatestFiniteMagnitude
        while t <= maxDistance + cell {
            let k = key3(o + d * t)
            let id = (k.z * dims.y + k.y) * dims.x + k.x
            if visited.insert(id).inserted {
                for tri in cells[id] ?? [] {
                    let (a, b, c) = mesh.triangle(Int(tri))
                    if let h = Self.intersect(o, d, a, b, c), h > skip, h < best { best = h }
                }
            }
            if best <= t + cell { break }
            t += cell * 0.5
        }
        return best <= maxDistance ? best : nil
    }

    /// Möller and Trumbore ray triangle intersection.
    static func intersect(_ o: SIMD3<Float>, _ d: SIMD3<Float>, _ a: SIMD3<Float>, _ b: SIMD3<Float>, _ c: SIMD3<Float>) -> Float? {
        let e1 = b - a, e2 = c - a
        let p = simd_cross(d, e2)
        let det = simd_dot(e1, p)
        guard abs(det) > 1e-12 else { return nil }
        let inv = 1 / det
        let s = o - a
        let u = simd_dot(s, p) * inv
        guard u >= 0, u <= 1 else { return nil }
        let q = simd_cross(s, e1)
        let v = simd_dot(d, q) * inv
        guard v >= 0, u + v <= 1 else { return nil }
        return simd_dot(e2, q) * inv
    }

    /// Closest point on a triangle (Ericson, Real-Time Collision Detection, 5.1.5) and its barycentric weights.
    static func closestOnTriangle(_ p: SIMD3<Float>, _ a: SIMD3<Float>, _ b: SIMD3<Float>, _ c: SIMD3<Float>) -> (SIMD3<Float>, SIMD3<Float>) {
        let ab = b - a, ac = c - a, ap = p - a
        let d1 = simd_dot(ab, ap), d2 = simd_dot(ac, ap)
        if d1 <= 0 && d2 <= 0 { return (a, SIMD3(1, 0, 0)) }
        let bp = p - b
        let d3 = simd_dot(ab, bp), d4 = simd_dot(ac, bp)
        if d3 >= 0 && d4 <= d3 { return (b, SIMD3(0, 1, 0)) }
        let vc = d1 * d4 - d3 * d2
        if vc <= 0 && d1 >= 0 && d3 <= 0 {
            let v = d1 / (d1 - d3)
            return (a + ab * v, SIMD3(1 - v, v, 0))
        }
        let cp = p - c
        let d5 = simd_dot(ab, cp), d6 = simd_dot(ac, cp)
        if d6 >= 0 && d5 <= d6 { return (c, SIMD3(0, 0, 1)) }
        let vb = d5 * d2 - d1 * d6
        if vb <= 0 && d2 >= 0 && d6 <= 0 {
            let w = d2 / (d2 - d6)
            return (a + ac * w, SIMD3(1 - w, 0, w))
        }
        let va = d3 * d6 - d5 * d4
        if va <= 0 && (d4 - d3) >= 0 && (d5 - d6) >= 0 {
            let w = (d4 - d3) / ((d4 - d3) + (d5 - d6))
            return (b + (c - b) * w, SIMD3(0, 1 - w, w))
        }
        let den = 1 / (va + vb + vc)
        let v = vb * den, w = vc * den
        return (a + ab * v + ac * w, SIMD3(1 - v - w, v, w))
    }
}

/// A closed, printable solid that keeps the scan's detail.
///
/// `Watertight.solidify` settles inside and outside robustly, but its surface comes from a voxel
/// grid and is smooth. Here that closed surface only serves as a template: it is subdivided to
/// the scan's own resolution and each vertex is pulled onto the nearest point of the detailed
/// scan (a shrink wrap). Where the scan has a real hole (the underside, spots no photo saw)
/// there is nothing near, so those vertices keep the template's smooth patch, relaxed to blend
/// in. The topology is the template's, closed by construction.
public enum DetailSolid {
    public struct Options: Sendable {
        public var resolution = 300
        /// Most triangles in the result.
        public var maxTriangles = 2_000_000
        public init() {}
    }

    public struct Report: Sendable {
        public var watertight: Watertight.Report
        /// Share of the surface that came from the scan (the rest closes holes).
        public var fromScan: Float
    }

    public static func solidify(_ detailed: ScanMesh, options: Options = Options(), progress: (Double) -> Void = { _ in }) throws -> (ScanMesh, Report) {
        var wopts = Watertight.Options()
        wopts.resolution = options.resolution
        var (solid, wreport) = try Watertight.solidify(detailed, options: wopts) { progress($0 * 0.5) }
        solid = solid.manifoldRepaired()
        let target = max(detailed.meanEdgeLength, wreport.voxelSize / 8)
        while solid.meanEdgeLength > target * 1.5, solid.triangleCount * 4 <= options.maxTriangles {
            solid = solid.subdivided()
        }
        try Task.checkCancellation()
        progress(0.6)

        // Shrink wrap onto the scan within two voxels.
        let reach = wreport.voxelSize * 2
        let grid = TriangleGrid(detailed, cell: reach)
        let n = solid.vertexCount
        var snapped = [Bool](repeating: false, count: n)
        var colors = [SIMD3<Float>](repeating: SIMD3(repeating: 0.75), count: n)
        let source = detailed
        let texture = source.hasTexture ? source.texture.flatMap { ImageDecoding.rgba(data: $0.jpeg) } : nil
        let positionsIn = solid.positions
        var positionsOut = positionsIn
        positionsOut.withUnsafeMutableBufferPointer { Pb in
        snapped.withUnsafeMutableBufferPointer { Sb in
        colors.withUnsafeMutableBufferPointer { Cb in
            let P = Pb, S = Sb, C = Cb
            let chunks = 32, size = (n + chunks - 1) / chunks
            DispatchQueue.concurrentPerform(iterations: chunks) { chunk in
                for v in (chunk * size)..<min(n, (chunk + 1) * size) {
                    guard let hit = grid.closest(to: positionsIn[v]), hit.distance < reach else { continue }
                    P[v] = hit.point
                    S[v] = true
                    C[v] = color(source, texture, triangle: hit.triangle, weights: hit.weights)
                }
            }
        }}}
        solid.positions = positionsOut
        progress(0.85)

        // Hole patches: relax unsnapped vertices toward their neighbours, snapped ones stay put.
        let neighbors = solid.vertexNeighbors()
        for _ in 0..<12 {
            var next = solid.positions
            for v in 0..<n where !snapped[v] && !neighbors[v].isEmpty {
                var sum = SIMD3<Float>.zero
                for u in neighbors[v] { sum += solid.positions[Int(u)] }
                next[v] = sum / Float(neighbors[v].count)
            }
            solid.positions = next
        }
        // Hole colours from the nearest snapped neighbours.
        for _ in 0..<8 {
            for v in 0..<n where !snapped[v] {
                var sum = SIMD3<Float>.zero
                var k = 0
                for u in neighbors[v] where snapped[Int(u)] { sum += colors[Int(u)]; k += 1 }
                if k > 0 { colors[v] = sum / Float(k); snapped[v] = true }
            }
        }
        solid.colors = colors
        solid.computeNormals()
        if solid.signedVolume < 0 {
            for t in 0..<solid.triangleCount { solid.indices.swapAt(t * 3 + 1, t * 3 + 2) }
            solid.computeNormals()
        }
        let fromScan = Float(positionsIn.indices.filter { simd_distance(positionsIn[$0], positionsOut[$0]) > 0 }.count) / Float(max(1, n))
        wreport.closedness = solid.closedness
        wreport.volume = abs(solid.signedVolume)
        progress(1)
        return (solid, Report(watertight: wreport, fromScan: fromScan))
    }

    static func color(_ mesh: ScanMesh, _ texture: (pixels: [UInt8], width: Int, height: Int)?, triangle t: Int, weights w: SIMD3<Float>) -> SIMD3<Float> {
        let i0 = Int(mesh.indices[t * 3]), i1 = Int(mesh.indices[t * 3 + 1]), i2 = Int(mesh.indices[t * 3 + 2])
        if let texture {
            let uv = mesh.uvs[i0] * w.x + mesh.uvs[i1] * w.y + mesh.uvs[i2] * w.z
            return texture.pixels.withUnsafeBufferPointer { P in
                ViewColoring.bilinear(P, texture.width, texture.height, uv.x * Float(texture.width) - 0.5, uv.y * Float(texture.height) - 0.5)
            }
        }
        if mesh.hasColors { return mesh.colors[i0] * w.x + mesh.colors[i1] * w.y + mesh.colors[i2] * w.z }
        return SIMD3(repeating: 0.75)
    }
}

extension ScanMesh {
    /// Removes the faces around edges shared by more than two triangles (pinches where a voxel
    /// surface touches itself along a diagonal) and closes the small holes left with a fan around
    /// their centre. Several rounds, since a fill can rarely create a new pinch; the loop stops as
    /// soon as the mesh is clean. Hole walking follows dictionary order, which changes from run to
    /// run, so 8 rounds sometimes left a pinch (ViaScan: raised to 32).
    public func manifoldRepaired(rounds: Int = 32) -> ScanMesh {
        var mesh = self
        for _ in 0..<rounds {
            var uses: [UInt64: Int32] = [:]
            uses.reserveCapacity(mesh.indices.count)
            func key(_ a: UInt32, _ b: UInt32) -> UInt64 { UInt64(min(a, b)) << 32 | UInt64(max(a, b)) }
            for t in 0..<mesh.triangleCount { for e in 0..<3 { uses[key(mesh.indices[t * 3 + e], mesh.indices[t * 3 + (e + 1) % 3]), default: 0] += 1 } }
            let bad = Set(uses.filter { $0.value > 2 }.keys)
            let open = uses.contains { $0.value == 1 }
            guard !bad.isEmpty || open else { break }
            var kept: [UInt32] = []
            kept.reserveCapacity(mesh.indices.count)
            for t in 0..<mesh.triangleCount {
                let a = mesh.indices[t * 3], b = mesh.indices[t * 3 + 1], c = mesh.indices[t * 3 + 2]
                if bad.contains(key(a, b)) || bad.contains(key(b, c)) || bad.contains(key(c, a)) { continue }
                kept += [a, b, c]
            }
            mesh.indices = kept
            // Boundary: directed edges used once. A hole is walked against the faces' direction.
            var count: [UInt64: Int32] = [:]
            for t in 0..<mesh.triangleCount { for e in 0..<3 { count[key(mesh.indices[t * 3 + e], mesh.indices[t * 3 + (e + 1) % 3]), default: 0] += 1 } }
            var next: [UInt32: [UInt32]] = [:]
            for t in 0..<mesh.triangleCount {
                for e in 0..<3 {
                    let a = mesh.indices[t * 3 + e], b = mesh.indices[t * 3 + (e + 1) % 3]
                    if count[key(a, b)] == 1 { next[b, default: []].append(a) }
                }
            }
            // Walk holes edge by edge: a vertex where two holes touch has two ways out, and each
            // edge is used once, so both holes are closed.
            var loops: [[UInt32]] = []
            for start in Array(next.keys) {
                while let first = next[start]?.popLast() {
                    var loop: [UInt32] = [start]
                    var v = first
                    var ok = true
                    while v != start {
                        guard loop.count < 256, let out = next[v]?.popLast() else { ok = false; break }
                        loop.append(v)
                        v = out
                    }
                    if ok, loop.count >= 3 { loops.append(loop) }
                }
            }
            for loop in loops {
                let centre = UInt32(mesh.positions.count)
                mesh.positions.append(loop.reduce(SIMD3<Float>.zero) { $0 + mesh.positions[Int($1)] } / Float(loop.count))
                if mesh.hasColors || mesh.colors.count == mesh.positions.count - 1 && !mesh.colors.isEmpty {
                    mesh.colors.append(loop.reduce(SIMD3<Float>.zero) { $0 + mesh.colors[Int($1)] } / Float(loop.count))
                }
                for i in 0..<loop.count { mesh.indices += [loop[i], loop[(i + 1) % loop.count], centre] }
            }
        }
        mesh = mesh.withoutUnusedVertices()
        mesh.computeNormals()
        return mesh
    }
}

/// Checks before printing: closed, manifold, one piece, and thick enough everywhere.
public enum PrintCheck {
    public struct Report: Sendable, CustomStringConvertible {
        public var boundaryEdges = 0
        public var nonManifoldEdges = 0
        public var pieces = 0
        /// Thinnest wall found (meters), measured inward from a sample of the surface.
        public var thinnestWall: Float = 0
        /// Share of the sampled surface thinner than the limit.
        public var thinShare: Float = 0
        public var minimumWall: Float = 0
        public var size: SIMD3<Float> = .zero

        public var watertight: Bool { boundaryEdges == 0 && nonManifoldEdges == 0 }
        public var printable: Bool { watertight && pieces == 1 && thinShare < 0.01 }

        public var description: String {
            let mm = size * 1000
            var parts = [String(format: "%.1f x %.1f x %.1f mm", mm.x, mm.y, mm.z)]
            parts.append(watertight ? "closed" : "\(boundaryEdges) open and \(nonManifoldEdges) non manifold edges")
            if pieces != 1 { parts.append("\(pieces) pieces") }
            parts.append(String(format: "thinnest wall %.2f mm", thinnestWall * 1000))
            if thinShare >= 0.01 { parts.append(String(format: "%.0f %% under %.1f mm", thinShare * 100, minimumWall * 1000)) }
            return parts.joined(separator: ", ")
        }
    }

    /// `minimumWall` is in meters (0.8 mm suits most FDM and resin printers).
    public static func run(_ mesh: ScanMesh, minimumWall: Float = 0.0008) -> Report {
        var r = Report()
        r.minimumWall = minimumWall
        let b = mesh.bounds
        r.size = b.max - b.min
        var uses: [UInt64: Int32] = [:]
        uses.reserveCapacity(mesh.indices.count)
        for t in 0..<mesh.triangleCount {
            for e in 0..<3 {
                let a = mesh.indices[t * 3 + e], c = mesh.indices[t * 3 + (e + 1) % 3]
                uses[UInt64(min(a, c)) << 32 | UInt64(max(a, c)), default: 0] += 1
            }
        }
        for (_, n) in uses {
            if n == 1 { r.boundaryEdges += 1 } else if n > 2 { r.nonManifoldEdges += 1 }
        }
        r.pieces = mesh.components().count

        // Wall thickness: from sampled vertices, along the inward normal, to the next surface.
        guard mesh.normals.count == mesh.vertexCount, mesh.triangleCount > 0 else { return r }
        let longest = max(r.size.x, r.size.y, r.size.z)
        let grid = TriangleGrid(mesh, cell: max(longest / 120, mesh.meanEdgeLength * 2))
        let step = max(1, mesh.vertexCount / 6000)
        let samples = Array(Swift.stride(from: 0, to: mesh.vertexCount, by: step))
        var walls = [Float](repeating: .greatestFiniteMagnitude, count: samples.count)
        walls.withUnsafeMutableBufferPointer { W in
            let Wp = W
            DispatchQueue.concurrentPerform(iterations: samples.count) { i in
                let v = samples[i]
                let nrm = mesh.normals[v]
                guard simd_length_squared(nrm) > 0.5 else { return }
                if let d = grid.raycast(from: mesh.positions[v], direction: -nrm, maxDistance: longest, skip: longest * 1e-5) { Wp[i] = d }
            }
        }
        let found = walls.filter { $0 < .greatestFiniteMagnitude }.sorted()
        if !found.isEmpty {
            // The first percentile, not the minimum: a single noisy sample should not fail a print.
            r.thinnestWall = found[found.count / 100]
            r.thinShare = Float(found.filter { $0 < minimumWall }.count) / Float(found.count)
        }
        return r
    }
}
