import Foundation
import simd

/// Turns a scan into planes, cylinders and spheres.
///
/// Efficient RANSAC after Schnabel, Wahl and Klein, "Efficient RANSAC for Point-Cloud Shape
/// Detection" (Computer Graphics Forum 2007): candidates come from minimal sets of oriented
/// points drawn locally (one point and its normal fix a plane, two fix a sphere or a cylinder),
/// they are scored on a random subset first, and only the best one is evaluated on all
/// remaining points. Its inliers must agree in distance and normal and form one connected
/// patch; the shape is then refined by least squares (PCA plane, algebraic sphere, axis from
/// the normals and a circle fit for cylinders), removed, and the search repeats. Smaller
/// shapes come out after the large ones, as in the paper.
public enum PrimitiveFitter {
    public struct Options: Sendable {
        /// Inlier distance as a fraction of the bounding box diagonal (clamped to 1.5 mm...3 cm).
        public var relativeTolerance: Float = 0.006
        /// Normals within this angle count as agreeing.
        public var maxNormalAngle: Float = 25 * .pi / 180
        /// A shape needs at least this fraction of the points (and 150 points).
        public var minSupportFraction: Float = 0.004
        public var maxPrimitives = 60
        public var maxPoints = 120_000
        public var candidatesPerRound = 300
        public init() {}
    }

    struct Candidate {
        var kind: ParametricModel.Kind
        var origin: SIMD3<Float>
        var axis: SIMD3<Float>
        var radius: Float
    }

    public static func fit(_ mesh: ScanMesh, options: Options = Options(), progress: (Double) -> Void = { _ in }) throws -> ParametricModel {
        var m = mesh
        if m.normals.count != m.vertexCount { m.computeNormals() }
        return try fit(points: m.positions, normals: m.normals, options: options, progress: progress)
    }

    public static func fit(points allPoints: [SIMD3<Float>], normals allNormals: [SIMD3<Float>], options: Options = Options(),
                           progress: (Double) -> Void = { _ in }) throws -> ParametricModel {
        guard allPoints.count >= 50, allNormals.count == allPoints.count else {
            throw ScanError.noData("not enough surface to fit shapes")
        }
        var rng = SystemRandomNumberGenerator()
        // Even subsample.
        var points = allPoints, normals = allNormals
        if points.count > options.maxPoints {
            let step = Double(points.count) / Double(options.maxPoints)
            let idx = (0..<options.maxPoints).map { Int(Double($0) * step) }
            points = idx.map { allPoints[$0] }
            normals = idx.map { allNormals[$0] }
        }
        let n = points.count
        let box = BoundingBox(points: points)
        let diag = simd_length(box.max - box.min)
        let eps = max(0.0015, min(0.03, diag * options.relativeTolerance))
        let cosMax = cos(options.maxNormalAngle)
        let minSupport = max(150, Int(Float(n) * options.minSupportFraction))
        // Local sampling grid: candidates come from points close together, so they likely lie
        // on the same shape (the octree sampling of Schnabel et al.).
        let cell = max(eps * 6, diag / 40)
        var grid: [SIMD3<Int32>: [Int32]] = [:]
        for i in 0..<n { grid[key(points[i], cell), default: []].append(Int32(i)) }

        var remaining = [Bool](repeating: true, count: n)
        var remainingCount = n
        var primitives: [ParametricModel.Primitive] = []
        var failures = 0

        while primitives.count < options.maxPrimitives && remainingCount >= minSupport && failures < 4 {
            try Task.checkCancellation()
            let alive = (0..<n).filter { remaining[$0] }
            // Score subset.
            let subset = alive.count <= 6000 ? alive : (0..<6000).map { _ in alive[Int.random(in: 0..<alive.count, using: &rng)] }
            let scale = Float(alive.count) / Float(subset.count)
            var best: Candidate?
            var bestScore = 0
            for _ in 0..<options.candidatesPerRound {
                let i = alive[Int.random(in: 0..<alive.count, using: &rng)]
                guard let nearby = grid[key(points[i], cell)], nearby.count > 3 else { continue }
                let j = Int(nearby[Int.random(in: 0..<nearby.count, using: &rng)])
                guard j != i, remaining[j] else { continue }
                for c in candidates(points[i], normals[i], points[j], normals[j], eps: eps, diag: diag) {
                    var score = 0
                    for k in subset where agrees(c, points[k], normals[k], eps: eps, cosMax: cosMax) { score += 1 }
                    // Prefer the simpler shape on ties: planes, then spheres, then cylinders.
                    let bias = c.kind == .plane ? 1.03 : (c.kind == .sphere ? 1.01 : 1)
                    let s = Int(Double(score) * bias)
                    if s > bestScore { bestScore = s; best = c }
                }
            }
            guard var cand = best, Float(bestScore) * scale >= Float(minSupport) else { failures += 1; continue }

            // Full evaluation, largest connected patch, refit, evaluate again.
            var inliers: [Int] = []
            for _ in 0..<3 {
                inliers = alive.filter { agrees(cand, points[$0], normals[$0], eps: eps, cosMax: cosMax) }
                inliers = largestComponent(inliers, points: points, cell: max(eps * 3, diag / 200))
                guard inliers.count >= minSupport, let refined = refit(cand.kind, inliers.map { points[$0] }, inliers.map { normals[$0] }) else { break }
                cand = refined
            }
            inliers = alive.filter { agrees(cand, points[$0], normals[$0], eps: eps, cosMax: cosMax) }
            inliers = largestComponent(inliers, points: points, cell: max(eps * 3, diag / 200))
            guard inliers.count >= minSupport else { failures += 1; continue }
            failures = 0
            for k in inliers { remaining[k] = false }
            remainingCount -= inliers.count
            let pts = inliers.map { points[$0] }
            primitives.append(describe(cand, pts, id: primitives.count + 1))
            progress(min(0.98, 1 - Double(remainingCount) / Double(n)))
        }
        guard !primitives.isEmpty else { throw ScanError.noData("no plane, cylinder or sphere found in this scan") }
        progress(1)
        return ParametricModel(primitives: primitives, coverage: 1 - Float(remainingCount) / Float(n), tolerance: eps)
    }

    @inline(__always)
    static func key(_ p: SIMD3<Float>, _ cell: Float) -> SIMD3<Int32> { SIMD3<Int32>((p / cell).rounded(.down)) }

    /// Shapes through two oriented points.
    static func candidates(_ p1: SIMD3<Float>, _ n1: SIMD3<Float>, _ p2: SIMD3<Float>, _ n2: SIMD3<Float>,
                           eps: Float, diag: Float) -> [Candidate] {
        var out = [Candidate(kind: .plane, origin: p1, axis: n1, radius: 0)]
        let c12 = simd_dot(n1, n2)
        guard abs(c12) < 0.98 else { return out } // nearly parallel normals: plane only
        // Sphere: closest point of the two normal lines.
        let w = p1 - p2
        let b = c12, d = simd_dot(n1, w), e = simd_dot(n2, w)
        let den = 1 - b * b
        let t = (b * e - d) / den, s = (e - b * d) / den
        let q1 = p1 + n1 * t, q2 = p2 + n2 * s
        if simd_distance(q1, q2) < eps * 2 {
            let center = (q1 + q2) / 2
            let r = (simd_distance(center, p1) + simd_distance(center, p2)) / 2
            if r > eps * 3, r < diag * 0.6 { out.append(Candidate(kind: .sphere, origin: center, axis: SIMD3(0, 1, 0), radius: r)) }
        }
        // Cylinder: axis across both normals, centre where the projected normal lines meet.
        let axis = simd_normalize(simd_cross(n1, n2))
        func flat(_ v: SIMD3<Float>) -> SIMD3<Float> { v - axis * simd_dot(v, axis) }
        let a1 = flat(p1), a2 = flat(p2)
        let m1 = simd_normalize(flat(n1)), m2 = simd_normalize(flat(n2))
        let bb = simd_dot(m1, m2), ww = a1 - a2
        let dd = simd_dot(m1, ww), ee = simd_dot(m2, ww)
        let den2 = 1 - bb * bb
        if den2 > 1e-4 {
            let t2 = (bb * ee - dd) / den2
            let center = a1 + m1 * t2
            let r = simd_distance(center, a1)
            if r > eps * 3, r < diag * 0.5 {
                // Keep the axis line through the centre at the height of p1.
                out.append(Candidate(kind: .cylinder, origin: center + axis * simd_dot(p1, axis), axis: axis, radius: r))
            }
        }
        return out
    }

    @inline(__always)
    static func agrees(_ c: Candidate, _ p: SIMD3<Float>, _ n: SIMD3<Float>, eps: Float, cosMax: Float) -> Bool {
        switch c.kind {
        case .plane:
            return abs(simd_dot(p - c.origin, c.axis)) < eps && abs(simd_dot(n, c.axis)) > cosMax
        case .sphere:
            let v = p - c.origin
            let l = simd_length(v)
            guard l > 1e-6, abs(l - c.radius) < eps else { return false }
            return abs(simd_dot(n, v / l)) > cosMax
        case .cylinder:
            let v = p - c.origin
            let radial = v - c.axis * simd_dot(v, c.axis)
            let l = simd_length(radial)
            guard l > 1e-6, abs(l - c.radius) < eps else { return false }
            return abs(simd_dot(n, radial / l)) > cosMax
        }
    }

    /// Largest set of inliers connected through a voxel grid (26 neighbourhood).
    static func largestComponent(_ idx: [Int], points: [SIMD3<Float>], cell: Float) -> [Int] {
        guard idx.count > 1 else { return idx }
        var cells: [SIMD3<Int32>: [Int]] = [:]
        for i in idx { cells[key(points[i], cell), default: []].append(i) }
        var label: [SIMD3<Int32>: Int] = [:]
        var best: [Int] = []
        var comp = 0
        for start in cells.keys where label[start] == nil {
            var members: [Int] = []
            var stack = [start]
            label[start] = comp
            while let c = stack.popLast() {
                members += cells[c] ?? []
                for dz in -1...1 { for dy in -1...1 { for dx in -1...1 {
                    let nb = c &+ SIMD3(Int32(dx), Int32(dy), Int32(dz))
                    if cells[nb] != nil && label[nb] == nil { label[nb] = comp; stack.append(nb) }
                } } }
            }
            if members.count > best.count { best = members }
            comp += 1
        }
        return best
    }

    // MARK: Least squares refits

    static func refit(_ kind: ParametricModel.Kind, _ pts: [SIMD3<Float>], _ nrm: [SIMD3<Float>]) -> Candidate? {
        guard pts.count >= 6 else { return nil }
        switch kind {
        case .plane:
            let (c, axes) = pca(pts)
            var n = axes.2
            // Keep the normal on the side the surface normals point to.
            let mean = nrm.reduce(SIMD3<Float>.zero, +)
            if simd_dot(n, mean) < 0 { n = -n }
            return Candidate(kind: .plane, origin: c, axis: n, radius: 0)
        case .sphere:
            guard let (c, r) = fitSphere(pts) else { return nil }
            return Candidate(kind: .sphere, origin: c, axis: SIMD3(0, 1, 0), radius: r)
        case .cylinder:
            // The axis is the direction all normals are perpendicular to.
            var M = simd_float3x3()
            for v in nrm { M += simd_float3x3(SIMD3(v * v.x), SIMD3(v * v.y), SIMD3(v * v.z)) }
            let axis = eigen(M).vectors.2
            let u = anyPerpendicular(axis), v = simd_cross(axis, u)
            let flat = pts.map { SIMD2(simd_dot($0, u), simd_dot($0, v)) }
            guard let (c2, r) = fitCircle(flat) else { return nil }
            let h = pts.map { simd_dot($0, axis) }.reduce(0, +) / Float(pts.count)
            return Candidate(kind: .cylinder, origin: u * c2.x + v * c2.y + axis * h, axis: axis, radius: r)
        }
    }

    /// Final description: extents, outline and error.
    static func describe(_ c: Candidate, _ pts: [SIMD3<Float>], id: Int) -> ParametricModel.Primitive {
        switch c.kind {
        case .plane:
            let (center, axes) = pca(pts)
            let n = c.axis
            var u = axes.0 - n * simd_dot(axes.0, n)
            u = simd_length(u) > 1e-6 ? simd_normalize(u) : anyPerpendicular(n)
            let v = simd_cross(n, u)
            let origin0 = center - n * simd_dot(center - c.origin, n)
            let flat = pts.map { SIMD2(simd_dot($0 - origin0, u), simd_dot($0 - origin0, v)) }
            let hull = convexHull(flat)
            // Oriented minimum area rectangle (rotating the hull edges).
            var bestArea = Float.greatestFiniteMagnitude
            var bestRect: (angle: Float, lo: SIMD2<Float>, hi: SIMD2<Float>) = (0, .zero, .zero)
            for i in 0..<hull.count {
                let e = hull[(i + 1) % hull.count] - hull[i]
                guard simd_length(e) > 1e-6 else { continue }
                let ang = atan2(e.y, e.x)
                let ca = cos(-ang), sa = sin(-ang)
                var lo = SIMD2<Float>(repeating: .greatestFiniteMagnitude), hi = -lo
                for p in hull {
                    let r = SIMD2(p.x * ca - p.y * sa, p.x * sa + p.y * ca)
                    lo = simd_min(lo, r); hi = simd_max(hi, r)
                }
                let a = (hi.x - lo.x) * (hi.y - lo.y)
                if a < bestArea { bestArea = a; bestRect = (ang, lo, hi) }
            }
            // Re-express in the rectangle's own axes, centred.
            let ca = cos(bestRect.angle), sa = sin(bestRect.angle)
            let ru = u * ca + v * sa
            let rv = simd_cross(n, ru)
            let mid = (bestRect.lo + bestRect.hi) / 2
            let origin = origin0 + ru * mid.x + rv * mid.y
            let outline = hull.map { p -> SIMD2<Float> in
                let w = origin0 + u * p.x + v * p.y - origin
                return SIMD2(simd_dot(w, ru), simd_dot(w, rv))
            }
            let hullArea = abs(ParametricModel.Primitive.polygonArea(hull))
            let size = bestRect.hi - bestRect.lo
            let rms = (pts.map { pow(simd_dot($0 - origin, n), 2) }.reduce(0, +) / Float(pts.count)).squareRoot()
            return ParametricModel.Primitive(id: id, kind: .plane, origin: origin, axis: n, uAxis: ru, outline: outline,
                                             rectangle: hullArea > 0.88 * bestArea ? size : nil,
                                             support: pts.count, rmsError: rms)
        case .sphere:
            let rms = (pts.map { pow(simd_distance($0, c.origin) - c.radius, 2) }.reduce(0, +) / Float(pts.count)).squareRoot()
            return ParametricModel.Primitive(id: id, kind: .sphere, origin: c.origin, axis: SIMD3(0, 1, 0), uAxis: SIMD3(1, 0, 0),
                                             radius: c.radius, support: pts.count, rmsError: rms)
        case .cylinder:
            let hs = pts.map { simd_dot($0 - c.origin, c.axis) }
            let lo = hs.min() ?? 0, hi = hs.max() ?? 0
            let rms = (pts.map { p -> Float in
                let w = p - c.origin
                return pow(simd_length(w - c.axis * simd_dot(w, c.axis)) - c.radius, 2)
            }.reduce(0, +) / Float(pts.count)).squareRoot()
            return ParametricModel.Primitive(id: id, kind: .cylinder, origin: c.origin + c.axis * lo, axis: c.axis,
                                             uAxis: anyPerpendicular(c.axis), radius: c.radius, height: hi - lo,
                                             support: pts.count, rmsError: rms)
        }
    }

    // MARK: Math helpers

    static func anyPerpendicular(_ a: SIMD3<Float>) -> SIMD3<Float> {
        let t: SIMD3<Float> = abs(a.y) < 0.9 ? SIMD3(0, 1, 0) : SIMD3(1, 0, 0)
        return simd_normalize(simd_cross(t, a))
    }

    /// Centroid and principal axes, largest variance first.
    static func pca(_ pts: [SIMD3<Float>]) -> (SIMD3<Float>, (SIMD3<Float>, SIMD3<Float>, SIMD3<Float>)) {
        let c = pts.reduce(SIMD3<Float>.zero, +) / Float(pts.count)
        var M = simd_float3x3()
        for p in pts {
            let d = p - c
            M += simd_float3x3(SIMD3(d * d.x), SIMD3(d * d.y), SIMD3(d * d.z))
        }
        return (c, eigen(M).vectors)
    }

    /// Symmetric 3×3 eigen decomposition by Jacobi rotations, eigenvalues in decreasing order.
    static func eigen(_ A: simd_float3x3) -> (values: SIMD3<Float>, vectors: (SIMD3<Float>, SIMD3<Float>, SIMD3<Float>)) {
        var a = [[Double]](repeating: [0, 0, 0], count: 3)
        for i in 0..<3 { for j in 0..<3 { a[i][j] = Double(A[j][i]) } }
        var v: [[Double]] = [[1, 0, 0], [0, 1, 0], [0, 0, 1]]
        for _ in 0..<30 {
            var p = 0, q = 1
            var off = abs(a[0][1])
            if abs(a[0][2]) > off { p = 0; q = 2; off = abs(a[0][2]) }
            if abs(a[1][2]) > off { p = 1; q = 2; off = abs(a[1][2]) }
            if off < 1e-15 { break }
            let theta = (a[q][q] - a[p][p]) / (2 * a[p][q])
            let t = (theta >= 0 ? 1.0 : -1.0) / (abs(theta) + (theta * theta + 1).squareRoot())
            let c = 1 / (t * t + 1).squareRoot(), s = t * c
            for k in 0..<3 {
                let akp = a[k][p], akq = a[k][q]
                a[k][p] = c * akp - s * akq
                a[k][q] = s * akp + c * akq
            }
            for k in 0..<3 {
                let apk = a[p][k], aqk = a[q][k]
                a[p][k] = c * apk - s * aqk
                a[q][k] = s * apk + c * aqk
            }
            for k in 0..<3 {
                let vkp = v[k][p], vkq = v[k][q]
                v[k][p] = c * vkp - s * vkq
                v[k][q] = s * vkp + c * vkq
            }
        }
        let order = [0, 1, 2].sorted { a[$0][$0] > a[$1][$1] }
        func col(_ i: Int) -> SIMD3<Float> { simd_normalize(SIMD3(Float(v[0][i]), Float(v[1][i]), Float(v[2][i]))) }
        return (SIMD3(Float(a[order[0]][order[0]]), Float(a[order[1]][order[1]]), Float(a[order[2]][order[2]])),
                (col(order[0]), col(order[1]), col(order[2])))
    }

    /// Algebraic sphere fit: |p|² = 2c·p + k, solved by normal equations.
    static func fitSphere(_ pts: [SIMD3<Float>]) -> (SIMD3<Float>, Float)? {
        let mean = pts.reduce(SIMD3<Float>.zero, +) / Float(pts.count)
        var A = [Double](repeating: 0, count: 16), b = [Double](repeating: 0, count: 4)
        for p0 in pts {
            let p = p0 - mean
            let row = [Double(p.x), Double(p.y), Double(p.z), 1]
            let y = Double(simd_length_squared(p))
            for i in 0..<4 { b[i] += row[i] * y; for j in 0..<4 { A[i * 4 + j] += row[i] * row[j] } }
        }
        guard let x = solve(A, b, 4) else { return nil }
        let c = SIMD3(Float(x[0] / 2), Float(x[1] / 2), Float(x[2] / 2))
        let r2 = x[3] + Double(simd_length_squared(c))
        guard r2 > 0 else { return nil }
        return (c + mean, Float(r2.squareRoot()))
    }

    /// Algebraic circle fit (Kasa) in 2D.
    static func fitCircle(_ pts: [SIMD2<Float>]) -> (SIMD2<Float>, Float)? {
        let mean = pts.reduce(SIMD2<Float>.zero, +) / Float(pts.count)
        var A = [Double](repeating: 0, count: 9), b = [Double](repeating: 0, count: 3)
        for p0 in pts {
            let p = p0 - mean
            let row = [Double(p.x), Double(p.y), 1]
            let y = Double(simd_length_squared(p))
            for i in 0..<3 { b[i] += row[i] * y; for j in 0..<3 { A[i * 3 + j] += row[i] * row[j] } }
        }
        guard let x = solve(A, b, 3) else { return nil }
        let c = SIMD2(Float(x[0] / 2), Float(x[1] / 2))
        let r2 = x[2] + Double(simd_length_squared(c))
        guard r2 > 0 else { return nil }
        return (c + mean, Float(r2.squareRoot()))
    }

    static func solve(_ A: [Double], _ b: [Double], _ n: Int) -> [Double]? {
        var m = A, x = b
        for col in 0..<n {
            var piv = col
            for r in (col + 1)..<n where abs(m[r * n + col]) > abs(m[piv * n + col]) { piv = r }
            guard abs(m[piv * n + col]) > 1e-14 else { return nil }
            if piv != col {
                for c in 0..<n { m.swapAt(col * n + c, piv * n + c) }
                x.swapAt(col, piv)
            }
            for r in (col + 1)..<n {
                let f = m[r * n + col] / m[col * n + col]
                for c in col..<n { m[r * n + c] -= f * m[col * n + c] }
                x[r] -= f * x[col]
            }
        }
        for r in stride(from: n - 1, through: 0, by: -1) {
            var s = x[r]
            for c in (r + 1)..<n { s -= m[r * n + c] * x[c] }
            x[r] = s / m[r * n + r]
        }
        return x.allSatisfy(\.isFinite) ? x : nil
    }

    /// Andrew's monotone chain, counter clockwise.
    static func convexHull(_ pts: [SIMD2<Float>]) -> [SIMD2<Float>] {
        let p = pts.sorted { $0.x < $1.x || ($0.x == $1.x && $0.y < $1.y) }
        guard p.count > 2 else { return p }
        func cross(_ o: SIMD2<Float>, _ a: SIMD2<Float>, _ b: SIMD2<Float>) -> Float {
            (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
        }
        var lower: [SIMD2<Float>] = [], upper: [SIMD2<Float>] = []
        for q in p {
            while lower.count >= 2 && cross(lower[lower.count - 2], lower[lower.count - 1], q) <= 0 { lower.removeLast() }
            lower.append(q)
        }
        for q in p.reversed() {
            while upper.count >= 2 && cross(upper[upper.count - 2], upper[upper.count - 1], q) <= 0 { upper.removeLast() }
            upper.append(q)
        }
        return Array(lower.dropLast() + upper.dropLast())
    }
}
