import Foundation
import simd

/// Rebuilds any scan mesh as one closed, printable solid.
///
/// Scans have holes (the underside an object rests on, spots no camera saw), cracks and
/// floating bits, so they cannot be printed as they are. This follows the volumetric repair of
/// Nooruddin and Turk, "Simplification and Repair of Polygonal Models Using Volumetric
/// Techniques" (IEEE TVCG 2003):
/// 1. the surface is rasterised into a voxel grid and dilated by one voxel, closing cracks;
/// 2. inside and outside from the generalized winding number (Jacobson et al. 2013), which caps
///    holes, even wide ones, instead of letting the outside leak in; the solid is then everything
///    not connected to the border through empty voxels;
/// 3. the inside indicator is smoothed and its 0.5 level set extracted with surface nets, which
///    gives a closed surface by construction;
/// 4. only the largest piece is kept, then colours are carried over from the scan.
public enum Watertight {
    public struct Options: Sendable {
        /// Voxels along the longest side of the model.
        public var resolution = 220
        /// Voxels between winding number samples.
        public var windingStride = 4
        /// Triangles of the decimated copy the winding number is computed against.
        public var windingTriangles = 6000
        /// Smoothing passes on the inside indicator.
        public var smoothing = 2
        public init() {}
    }

    public struct Report: Sendable {
        public var voxelSize: Float
        public var closedness: Float
        public var volume: Float
    }

    public static func solidify(_ mesh: ScanMesh, options: Options = Options(), progress: (Double) -> Void = { _ in }) throws -> (ScanMesh, Report) {
        guard mesh.triangleCount > 0 else { throw ScanError.noData("no surface to close") }
        let b = mesh.bounds
        let size = b.max - b.min
        let longest = max(size.x, size.y, size.z)
        guard longest > 0 else { throw ScanError.noData("flat model") }
        let voxel = longest / Float(options.resolution - 6)
        let origin = b.min - voxel * 3
        let dims = SIMD3<Int>(((size / voxel).rounded(.up))) &+ 6
        let nx = dims.x, ny = dims.y, nz = dims.z
        let count = nx * ny * nz
        @inline(__always) func idx(_ x: Int, _ y: Int, _ z: Int) -> Int { (z * ny + y) * nx + x }

        // 1. Surface voxels.
        var surf = [UInt8](repeating: 0, count: count)
        for t in 0..<mesh.triangleCount {
            let (p0, p1, p2) = mesh.triangle(t)
            let longestEdge = max(simd_distance(p0, p1), simd_distance(p1, p2), simd_distance(p2, p0))
            let steps = max(1, Int((longestEdge / (voxel * 0.5)).rounded(.up)))
            for i in 0...steps {
                for j in 0...(steps - i) {
                    let a = Float(i) / Float(steps), c = Float(j) / Float(steps)
                    let p = p0 + (p1 - p0) * a + (p2 - p0) * c
                    let g = SIMD3<Int>(((p - origin) / voxel).rounded(.down))
                    guard g.x >= 0, g.y >= 0, g.z >= 0, g.x < nx, g.y < ny, g.z < nz else { continue }
                    surf[idx(g.x, g.y, g.z)] = 1
                }
            }
            if t % 50_000 == 0 { try Task.checkCancellation() }
        }
        // Dilate once (6 neighbourhood) to close cracks between passes.
        var solid = surf
        for z in 1..<(nz - 1) { for y in 1..<(ny - 1) { for x in 1..<(nx - 1) where surf[idx(x, y, z)] == 0 {
            if surf[idx(x - 1, y, z)] != 0 || surf[idx(x + 1, y, z)] != 0 || surf[idx(x, y - 1, z)] != 0 ||
                surf[idx(x, y + 1, z)] != 0 || surf[idx(x, y, z - 1)] != 0 || surf[idx(x, y, z + 1)] != 0 {
                solid[idx(x, y, z)] = 1
            }
        } } }
        surf = solid
        progress(0.15)

        // 2. Inside: generalized winding number (Jacobson, Kavan and Sorkine-Hornung, "Robust
        //    Inside-Outside Segmentation using Generalized Winding Numbers", SIGGRAPH 2013). The
        //    sum of the solid angles of all triangles seen from a point is 1 inside a closed
        //    surface and 0 outside, and stays near those values when the surface has holes, even
        //    wide ones: an open underside is capped instead of letting the outside in. It is
        //    computed on a coarse grid against a decimated copy, then interpolated.
        let oriented = mesh.welded().coherentlyOriented()
        let proxy = oriented.decimated(keepRatio: min(1, Float(options.windingTriangles) / Float(max(1, oriented.triangleCount))))
        let cn = SIMD3<Int>(max(2, nx / options.windingStride + 2), max(2, ny / options.windingStride + 2), max(2, nz / options.windingStride + 2))
        let cstep = voxel * Float(options.windingStride)
        var winding = [Float](repeating: 0, count: cn.x * cn.y * cn.z)
        let ptris = (0..<proxy.triangleCount).map { proxy.triangle($0) }
        winding.withUnsafeMutableBufferPointer { Wb in
            let W = Wb
            DispatchQueue.concurrentPerform(iterations: cn.z) { z in
                for y in 0..<cn.y {
                    for x in 0..<cn.x {
                        let p = origin + SIMD3<Float>(Float(x), Float(y), Float(z)) * cstep
                        var sum: Float = 0
                        for (a0, b0, c0) in ptris {
                            let a = a0 - p, b = b0 - p, c = c0 - p
                            let la = simd_length(a), lb = simd_length(b), lc = simd_length(c)
                            let num = simd_dot(a, simd_cross(b, c))
                            let den = la * lb * lc + simd_dot(a, b) * lc + simd_dot(b, c) * la + simd_dot(c, a) * lb
                            sum += 2 * atan2(num, den)
                        }
                        W[(z * cn.y + y) * cn.x + x] = sum / (4 * .pi)
                    }
                }
            }
        }
        try Task.checkCancellation()
        // Each piece of the proxy faces outward, so a winding number near 1 is inside.
        let flip: Float = 1
        progress(0.45)
        // Occupied: the surface band, or inside by winding number. The coarse grid blurs the
        // winding number across a wall by up to one coarse cell, which would bloat the solid;
        // where it is undecided and a surface is close, the side of the nearest triangle
        // decides instead. Far from the surface, in the middle of a hole, the winding number does.
        let near = TriangleGrid(oriented, cell: cstep)
        var occupied = surf
        let ny_ = ny, nx_ = nx
        occupied.withUnsafeMutableBufferPointer { Ob in
        let O = Ob
        DispatchQueue.concurrentPerform(iterations: nz) { z in
        for y in 0..<ny_ { for x in 0..<nx_ where O[(z * ny_ + y) * nx_ + x] == 0 {
            let g = SIMD3<Float>(Float(x), Float(y), Float(z)) / Float(options.windingStride)
            let g0 = SIMD3<Int>(g.rounded(.down)), t = g - SIMD3<Float>(g0)
            var w: Float = 0
            for c in 0..<8 {
                let cx = min(cn.x - 1, g0.x + (c & 1)), cy = min(cn.y - 1, g0.y + ((c >> 1) & 1)), cz = min(cn.z - 1, g0.z + (c >> 2))
                let wt = ((c & 1) == 1 ? t.x : 1 - t.x) * (((c >> 1) & 1) == 1 ? t.y : 1 - t.y) * ((c >> 2) == 1 ? t.z : 1 - t.z)
                w += winding[(cz * cn.y + cy) * cn.x + cx] * wt
            }
            var inside = w * flip >= 0.5
            if w > 0.05, w < 0.95 {
                let p = origin + SIMD3<Float>(Float(x) + 0.5, Float(y) + 0.5, Float(z) + 0.5) * voxel
                if let hit = near.closest(to: p, radius: 1), hit.distance < cstep * 1.5 {
                    let (a, b, c) = oriented.triangle(hit.triangle)
                    let n = simd_cross(b - a, c - a), d = p - hit.point
                    let nl = simd_length(n), dl = simd_length(d)
                    // Facing the triangle squarely; beside an open rim the winding number decides.
                    if nl > 0, dl > 0, abs(simd_dot(n, d)) > 0.7 * nl * dl { inside = simd_dot(n, d) < 0 }
                }
            }
            if inside { O[(z * ny_ + y) * nx_ + x] = 1 }
        } }
        }
        }
        // Outside: empty voxels connected to the border. Everything else is solid, so a sliver
        // between the surface band and the coarse inside cannot leave a cavity.
        var outside = [UInt8](repeating: 0, count: count)
        var queue: [Int32] = []
        for z in 0..<nz { for y in 0..<ny { for x in 0..<nx where x == 0 || y == 0 || z == 0 || x == nx - 1 || y == ny - 1 || z == nz - 1 {
            let i = idx(x, y, z)
            if occupied[i] == 0 && outside[i] == 0 { outside[i] = 1; queue.append(Int32(i)) }
        } } }
        while let i32 = queue.popLast() {
            let i = Int(i32)
            let x = i % nx, y = (i / nx) % ny, z = i / (nx * ny)
            for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                let x2 = x + dx, y2 = y + dy, z2 = z + dz
                guard x2 >= 0, y2 >= 0, z2 >= 0, x2 < nx, y2 < ny, z2 < nz else { continue }
                let j = idx(x2, y2, z2)
                if occupied[j] == 0 && outside[j] == 0 { outside[j] = 1; queue.append(Int32(j)) }
            }
        }
        // The surface band is a voxel or two thick and sits on both sides of the scan, so the
        // outer half would bloat the solid. Peel band voxels that touch the outside and lie
        // squarely on the outer side of the nearest triangle, layer by layer.
        func outerSide(_ i: Int) -> Bool {
            let x = i % nx, y = (i / nx) % ny, z = i / (nx * ny)
            let p = origin + SIMD3<Float>(Float(x) + 0.5, Float(y) + 0.5, Float(z) + 0.5) * voxel
            guard let hit = near.closest(to: p, radius: 1) else { return false }
            let (a, b, c) = oriented.triangle(hit.triangle)
            let n = simd_cross(b - a, c - a), d = p - hit.point
            let nl = simd_length(n), dl = simd_length(d)
            return nl > 0 && dl > 0 && simd_dot(n, d) > 0.7 * nl * dl
        }
        for _ in 0..<3 {
            var peel: [Int] = []
            for z in 1..<(nz - 1) { for y in 1..<(ny - 1) { for x in 1..<(nx - 1) {
                let i = idx(x, y, z)
                guard outside[i] == 0, surf[i] != 0 else { continue }
                guard outside[i - 1] != 0 || outside[i + 1] != 0 || outside[i - nx] != 0 || outside[i + nx] != 0 ||
                    outside[i - nx * ny] != 0 || outside[i + nx * ny] != 0 else { continue }
                if outerSide(i) { peel.append(i) }
            } } }
            if peel.isEmpty { break }
            for i in peel { outside[i] = 1 }
        }
        progress(0.6)
        var field = [Float](repeating: 0, count: count)
        for i in 0..<count where outside[i] == 0 { field[i] = 1 }

        // 3. Smooth the indicator (separable box filter, 3 taps per axis).
        for _ in 0..<options.smoothing {
            try Task.checkCancellation()
            for axis in 0..<3 {
                var out = field
                let stride = axis == 0 ? 1 : (axis == 1 ? nx : nx * ny)
                let n = axis == 0 ? nx : (axis == 1 ? ny : nz)
                for z in 0..<nz { for y in 0..<ny { for x in 0..<nx {
                    let c = axis == 0 ? x : (axis == 1 ? y : z)
                    guard c > 0, c < n - 1 else { continue }
                    let i = idx(x, y, z)
                    out[i] = (field[i - stride] + field[i] * 2 + field[i + stride]) / 4
                } } }
                field = out
            }
        }
        progress(0.7)

        // Surface nets on the dense field, level 0.5 (inside > 0.5).
        var vertexOf = [Int32](repeating: -1, count: count)
        var out = ScanMesh()
        for z in 0..<(nz - 1) { for y in 0..<(ny - 1) { for x in 0..<(nx - 1) {
            var sum = SIMD3<Float>.zero
            var k = 0
            var anyIn = false, anyOut = false
            var vals = SIMD8<Float>()
            for c in 0..<8 {
                let v = field[idx(x + (c & 1), y + ((c >> 1) & 1), z + (c >> 2))] - 0.5
                vals[c] = v
                if v > 0 { anyIn = true } else { anyOut = true }
            }
            guard anyIn && anyOut else { continue }
            for (a, bb) in SurfaceNets.cubeEdges where (vals[a] > 0) != (vals[bb] > 0) {
                let pa = SIMD3<Float>(Float(a & 1), Float((a >> 1) & 1), Float(a >> 2))
                let pb = SIMD3<Float>(Float(bb & 1), Float((bb >> 1) & 1), Float(bb >> 2))
                let t = vals[a] / (vals[a] - vals[bb])
                sum += pa + (pb - pa) * t
                k += 1
            }
            let local = sum / Float(k)
            vertexOf[idx(x, y, z)] = Int32(out.positions.count)
            out.positions.append(origin + (SIMD3<Float>(Float(x), Float(y), Float(z)) + local + 0.5) * voxel)
        } } }
        // Quads: one per grid edge crossing the level, between the 4 cells around it.
        for z in 1..<(nz - 1) { for y in 1..<(ny - 1) { for x in 1..<(nx - 1) {
            let inside = field[idx(x, y, z)] > 0.5
            for axis in 0..<3 {
                let (ox, oy, oz) = axis == 0 ? (1, 0, 0) : (axis == 1 ? (0, 1, 0) : (0, 0, 1))
                guard x + ox < nx, y + oy < ny, z + oz < nz else { continue }
                let next = field[idx(x + ox, y + oy, z + oz)] > 0.5
                guard inside != next else { continue }
                // The 4 cells sharing this edge, in order around it.
                let cells: [(Int, Int, Int)]
                switch axis {
                case 0: cells = [(x, y - 1, z - 1), (x, y, z - 1), (x, y, z), (x, y - 1, z)]
                case 1: cells = [(x - 1, y, z - 1), (x - 1, y, z), (x, y, z), (x, y, z - 1)]
                default: cells = [(x - 1, y - 1, z), (x, y - 1, z), (x, y, z), (x - 1, y, z)]
                }
                var q = [UInt32]()
                for (cx, cy, cz) in cells {
                    let v = vertexOf[idx(cx, cy, cz)]
                    if v >= 0 { q.append(UInt32(v)) }
                }
                guard q.count == 4 else { continue }
                // Outward facing: from inside to outside along the axis.
                if inside { out.indices += [q[0], q[1], q[2], q[0], q[2], q[3]] } else { out.indices += [q[0], q[2], q[1], q[0], q[3], q[2]] }
            }
        } } }
        progress(0.85)
        guard !out.isEmpty else { throw ScanError.noData("could not close this scan") }
        out = out.removingFloaters(minFraction: 0.5).manifoldRepaired()
        out = out.smoothed(iterations: 1)
        out.computeNormals()
        // Make sure normals point out: a closed outward mesh has positive volume.
        if out.signedVolume < 0 {
            for t in 0..<out.triangleCount { out.indices.swapAt(t * 3 + 1, t * 3 + 2) }
            out.computeNormals()
        }
        if mesh.hasColors { out.colors = transferColors(from: mesh, to: out.positions, cell: voxel * 2) }
        progress(1)
        return (out, Report(voxelSize: voxel, closedness: out.closedness, volume: abs(out.signedVolume)))
    }

    /// Colour of the nearest scan vertex, through a hash grid.
    static func transferColors(from mesh: ScanMesh, to positions: [SIMD3<Float>], cell: Float) -> [SIMD3<Float>] {
        var grid: [SIMD3<Int32>: [Int32]] = [:]
        for (i, p) in mesh.positions.enumerated() { grid[SIMD3<Int32>((p / cell).rounded(.down)), default: []].append(Int32(i)) }
        return positions.map { p in
            let c = SIMD3<Int32>((p / cell).rounded(.down))
            var best: Int32 = -1
            var bestD = Float.greatestFiniteMagnitude
            for dz: Int32 in -1...1 { for dy: Int32 in -1...1 { for dx: Int32 in -1...1 {
                for i in grid[c &+ SIMD3(dx, dy, dz)] ?? [] {
                    let d = simd_distance_squared(mesh.positions[Int(i)], p)
                    if d < bestD { bestD = d; best = i }
                }
            } } }
            return best >= 0 ? mesh.colors[Int(best)] : SIMD3(repeating: 0.75)
        }
    }
}


extension ScanMesh {
    /// Rewinds triangles so neighbours agree across every shared edge, then turns each connected
    /// piece outward (positive signed volume about its centroid). Scans can mix orientations,
    /// and the winding number needs one.
    public func coherentlyOriented() -> ScanMesh {
        var m = self
        let tc = m.triangleCount
        guard tc > 0 else { return m }
        struct Key: Hashable { let a: UInt32, b: UInt32 }
        var edges: [Key: [Int]] = [:]
        edges.reserveCapacity(tc * 3 / 2)
        for t in 0..<tc { for k in 0..<3 {
            let a = m.indices[t * 3 + k], b = m.indices[t * 3 + (k + 1) % 3]
            edges[Key(a: Swift.min(a, b), b: Swift.max(a, b)), default: []].append(t)
        } }
        func directed(_ t: Int, _ a: UInt32, _ b: UInt32) -> Bool {
            for k in 0..<3 where m.indices[t * 3 + k] == a && m.indices[t * 3 + (k + 1) % 3] == b { return true }
            return false
        }
        var seen = [Bool](repeating: false, count: tc)
        for seed in 0..<tc where !seen[seed] {
            var piece = [seed]
            seen[seed] = true
            var head = 0
            while head < piece.count {
                let t = piece[head]; head += 1
                for k in 0..<3 {
                    let a = m.indices[t * 3 + k], b = m.indices[t * 3 + (k + 1) % 3]
                    // Only across manifold edges: a fin or a pinch says nothing about orientation.
                    guard let pair = edges[Key(a: Swift.min(a, b), b: Swift.max(a, b))], pair.count == 2 else { continue }
                    for g in pair where !seen[g] {
                        seen[g] = true
                        // Consistent neighbours walk the shared edge the other way.
                        if directed(g, a, b) { m.indices.swapAt(g * 3 + 1, g * 3 + 2) }
                        piece.append(g)
                    }
                }
            }
            var c = SIMD3<Float>.zero
            for t in piece { let (a, b, d) = m.triangle(t); c += (a + b + d) / 3 }
            c /= Float(piece.count)
            var vol: Float = 0
            for t in piece { let (a, b, d) = m.triangle(t); vol += simd_dot(a - c, simd_cross(b - c, d - c)) }
            if vol < 0 { for t in piece { m.indices.swapAt(t * 3 + 1, t * 3 + 2) } }
        }
        if !m.normals.isEmpty { m.computeNormals() }
        return m
    }
}
