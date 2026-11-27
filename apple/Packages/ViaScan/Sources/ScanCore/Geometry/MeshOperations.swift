import Foundation
import simd

/// Edit operations. Each returns a new mesh; raw capture data is never touched.
extension ScanMesh {
    /// Keeps triangles whose 3 vertices are inside `box`.
    public func cropped(to box: BoundingBox) -> ScanMesh {
        filtered(keepVertex: positions.map { box.contains($0) })
    }

    /// Uniform Laplacian smoothing with shrink compensation (Taubin lambda/mu).
    public func smoothed(iterations: Int, lambda: Float = 0.5, mu: Float = -0.53) -> ScanMesh {
        guard iterations > 0, !isEmpty else { return self }
        let neighbors = vertexNeighbors()
        var p = positions
        func step(_ factor: Float) {
            var next = p
            for i in 0..<p.count where !neighbors[i].isEmpty {
                var avg = SIMD3<Float>.zero
                for j in neighbors[i] { avg += p[Int(j)] }
                avg /= Float(neighbors[i].count)
                next[i] = p[i] + factor * (avg - p[i])
            }
            p = next
        }
        for _ in 0..<iterations {
            step(lambda)
            step(mu)
        }
        var out = self
        out.positions = p
        out.computeNormals()
        return out
    }

    public func vertexNeighbors() -> [[UInt32]] {
        var n = [[UInt32]](repeating: [], count: positions.count)
        for t in 0..<triangleCount {
            let a = indices[t * 3], b = indices[t * 3 + 1], c = indices[t * 3 + 2]
            n[Int(a)].append(b); n[Int(a)].append(c)
            n[Int(b)].append(a); n[Int(b)].append(c)
            n[Int(c)].append(a); n[Int(c)].append(b)
        }
        return n.map { Array(Set($0)) }
    }

    /// Vertex clustering decimation. `keepRatio` is the target fraction of vertices.
    public func decimated(keepRatio: Float) -> ScanMesh {
        guard keepRatio < 0.999, vertexCount > 100 else { return self }
        let target = max(50, Int(Float(vertexCount) * keepRatio))
        // Cell size from surface area: N vertices on area A means spacing ~ sqrt(A / N).
        let cell = max(1e-4, sqrt(surfaceArea / Float(target)))
        var cellIndex: [SIMD3<Int32>: UInt32] = [:]
        var sums: [SIMD3<Float>] = [], colorSums: [SIMD3<Float>] = [], counts: [Float] = []
        var remap = [UInt32](repeating: 0, count: vertexCount)
        for i in 0..<vertexCount {
            let key = SIMD3<Int32>(floor(positions[i] / cell))
            if let c = cellIndex[key] {
                remap[i] = c
                sums[Int(c)] += positions[i]
                if hasColors { colorSums[Int(c)] += colors[i] }
                counts[Int(c)] += 1
            } else {
                let c = UInt32(sums.count)
                cellIndex[key] = c
                remap[i] = c
                sums.append(positions[i])
                colorSums.append(hasColors ? colors[i] : .zero)
                counts.append(1)
            }
        }
        var out = ScanMesh()
        out.positions = zip(sums, counts).map { $0 / $1 }
        if hasColors { out.colors = zip(colorSums, counts).map { $0 / $1 } }
        var seen = Set<SIMD3<UInt32>>()
        for t in 0..<triangleCount {
            let a = remap[Int(indices[t * 3])], b = remap[Int(indices[t * 3 + 1])], c = remap[Int(indices[t * 3 + 2])]
            guard a != b, b != c, a != c else { continue }
            // Canonical rotation so duplicates collapse but orientation is kept.
            let m = min(a, b, c)
            let key = m == a ? SIMD3(a, b, c) : (m == b ? SIMD3(b, c, a) : SIMD3(c, a, b))
            if seen.insert(key).inserted { out.indices.append(contentsOf: [a, b, c]) }
        }
        out.computeNormals()
        return out.withoutUnusedVertices()
    }

    /// Connected components by shared vertices. Returns a component id per vertex and the count.
    public func components() -> (ids: [Int32], count: Int) {
        var parent = Array(0..<Int32(vertexCount))
        func find(_ x: Int32) -> Int32 {
            var x = x
            while parent[Int(x)] != x {
                parent[Int(x)] = parent[Int(parent[Int(x)])]
                x = parent[Int(x)]
            }
            return x
        }
        for t in 0..<triangleCount {
            let a = find(Int32(indices[t * 3])), b = find(Int32(indices[t * 3 + 1])), c = find(Int32(indices[t * 3 + 2]))
            parent[Int(b)] = a
            parent[Int(find(c))] = a
        }
        var label: [Int32: Int32] = [:]
        var ids = [Int32](repeating: 0, count: vertexCount)
        for i in 0..<vertexCount {
            let r = find(Int32(i))
            if let l = label[r] { ids[i] = l } else {
                let l = Int32(label.count)
                label[r] = l
                ids[i] = l
            }
        }
        return (ids, label.count)
    }

    /// Removes components smaller than `minFraction` of the largest component (floating noise).
    public func removingFloaters(minFraction: Float = 0.05) -> ScanMesh {
        let (ids, count) = components()
        guard count > 1 else { return self }
        var sizes = [Int](repeating: 0, count: count)
        for id in ids { sizes[Int(id)] += 1 }
        let threshold = Int(Float(sizes.max() ?? 0) * minFraction)
        return filtered(keepVertex: ids.map { sizes[Int($0)] >= threshold })
    }

    /// Exposure in stops, saturation multiplier (1 = unchanged), contrast multiplier.
    public func colorAdjusted(exposure: Float, saturation: Float, contrast: Float = 1) -> ScanMesh {
        guard hasColors else { return self }
        var out = self
        let gain = pow(2, exposure)
        out.colors = colors.map { c in
            var v = c * gain
            let luma = simd_dot(v, SIMD3(0.2126, 0.7152, 0.0722))
            v = SIMD3(repeating: luma) + (v - SIMD3(repeating: luma)) * saturation
            v = (v - 0.5) * contrast + 0.5
            return simd_clamp(v, SIMD3(repeating: 0), SIMD3(repeating: 1))
        }
        return out
    }

    /// Per channel levels stretch between the 1st and 99th percentile (photo style auto enhance).
    public func autoLevels() -> ScanMesh {
        guard hasColors, colors.count > 10 else { return self }
        var lo = SIMD3<Float>(), hi = SIMD3<Float>()
        for k in 0..<3 {
            let sorted = colors.map { $0[k] }.sorted()
            lo[k] = sorted[sorted.count / 100]
            hi[k] = sorted[sorted.count * 99 / 100]
        }
        let range = simd_max(hi - lo, SIMD3(repeating: 0.05))
        var out = self
        out.colors = colors.map { simd_clamp(($0 - lo) / range, SIMD3(repeating: 0), SIMD3(repeating: 1)) }
        return out
    }

    /// Moves the mesh so the bounding box bottom center sits at the origin.
    public func recentered() -> ScanMesh {
        let b = bounds
        let offset = SIMD3(b.center.x, b.min.y, b.center.z)
        var out = self
        out.positions = positions.map { $0 - offset }
        return out
    }

    /// Volume estimate: exact signed volume when the mesh is closed, else voxel fill of the bounds.
    public func estimatedVolume() -> (cubicMeters: Float, exact: Bool) {
        if closedness > 0.995 { return (abs(signedVolume), true) }
        return (VoxelVolume.estimate(self), false)
    }

    /// Plane slice: segments where triangles cross the horizontal plane y = height.
    public func slice(atHeight h: Float) -> [(SIMD2<Float>, SIMD2<Float>)] {
        var segs: [(SIMD2<Float>, SIMD2<Float>)] = []
        for t in 0..<triangleCount {
            let (a, b, c) = triangle(t)
            var pts: [SIMD2<Float>] = []
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let dp = p.y - h, dq = q.y - h
                if (dp < 0) != (dq < 0) {
                    let s = dp / (dp - dq)
                    let x = p + (q - p) * s
                    pts.append(SIMD2(x.x, x.z))
                }
            }
            if pts.count == 2 { segs.append((pts[0], pts[1])) }
        }
        return segs
    }
}

/// Volume by voxelizing the mesh surface and flood filling the outside.
public enum VoxelVolume {
    public static func estimate(_ mesh: ScanMesh, maxCells: Int = 96) -> Float {
        let b = mesh.bounds
        guard !b.isEmpty, b.volume > 0 else { return 0 }
        let cell = max(b.size.x, b.size.y, b.size.z) / Float(maxCells)
        let cells = (b.size / cell).rounded(.up)
        let dims = SIMD3<Int>(max(1, Int(cells.x)) + 6, max(1, Int(cells.y)) + 6, max(1, Int(cells.z)) + 6)
        let origin = b.min - cell * 3
        var grid = [UInt8](repeating: 0, count: dims.x * dims.y * dims.z) // 0 unknown, 1 surface, 2 outside
        @inline(__always) func idx(_ x: Int, _ y: Int, _ z: Int) -> Int { (z * dims.y + y) * dims.x + x }
        // Mark surface cells by sampling each triangle.
        for t in 0..<mesh.triangleCount {
            let (p0, p1, p2) = mesh.triangle(t)
            let longest = max(simd_length(p1 - p0), simd_length(p2 - p0), simd_length(p2 - p1))
            let n = max(1, Int(ceil(longest / (cell * 0.5))))
            for i in 0...n {
                for j in 0...(n - i) {
                    let u = Float(i) / Float(n), v = Float(j) / Float(n)
                    let p = p0 + (p1 - p0) * u + (p2 - p0) * v
                    let q = ((p - origin) / cell).rounded(.down)
                    let c = SIMD3<Int>(Int(q.x), Int(q.y), Int(q.z))
                    if all(c .>= 0) && all(c .< dims) { grid[idx(c.x, c.y, c.z)] = 1 }
                }
            }
        }
        let dirs = [SIMD3(1, 0, 0), SIMD3(-1, 0, 0), SIMD3(0, 1, 0), SIMD3(0, -1, 0), SIMD3(0, 0, 1), SIMD3(0, 0, -1)]
        // Dilate the surface by `closing` cells (value 3) to seal small holes.
        let closing = 2
        for _ in 0..<closing {
            var grown = grid
            for z in 0..<dims.z { for y in 0..<dims.y { for x in 0..<dims.x where grid[idx(x, y, z)] != 0 {
                for d in dirs {
                    let n = SIMD3(x, y, z) &+ d
                    guard all(n .>= 0) && all(n .< dims) else { continue }
                    if grown[idx(n.x, n.y, n.z)] == 0 { grown[idx(n.x, n.y, n.z)] = 3 }
                }
            } } }
            grid = grown
        }
        // Flood fill outside from a corner (the margin cell is never part of the surface).
        var stack = [SIMD3<Int>(0, 0, 0)]
        grid[0] = 2
        while let c = stack.popLast() {
            for d in dirs {
                let n = c &+ d
                guard all(n .>= 0) && all(n .< dims) else { continue }
                let i = idx(n.x, n.y, n.z)
                if grid[i] == 0 { grid[i] = 2; stack.append(n) }
            }
        }
        // Undo the dilation on the outer side: dilation cells touching the outside become outside.
        for _ in 0..<closing {
            var shrunk = grid
            for z in 0..<dims.z { for y in 0..<dims.y { for x in 0..<dims.x where grid[idx(x, y, z)] == 3 {
                for d in dirs {
                    let n = SIMD3(x, y, z) &+ d
                    if all(n .>= 0) && all(n .< dims) && grid[idx(n.x, n.y, n.z)] == 2 { shrunk[idx(x, y, z)] = 2; break }
                }
            } } }
            grid = shrunk
        }
        let inside = grid.reduce(Float(0)) { $0 + ($1 == 2 ? 0 : ($1 == 1 ? 0.5 : 1)) }
        return inside * cell * cell * cell
    }
}
