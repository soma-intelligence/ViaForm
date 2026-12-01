import Foundation
import simd

/// Refines a camera pose against the TSDF built so far, before the frame is fused.
///
/// Direct SDF alignment from Bylow, Sturm, Kerl, Kahl and Cremers, "Real-Time Camera Tracking
/// and 3D Reconstruction Using Signed Distance Functions" (RSS 2013): every back-projected depth
/// point should land on the zero level set, so the pose minimises Σ ρ(SDF(T·p)) by Gauss-Newton,
/// with the SDF gradient as the Jacobian. No raycast and no correspondence search are needed,
/// which suits a phone CPU, and the paper reports it more accurate than KinectFusion's ICP.
///
/// ARKit's visual-inertial pose is the starting point, so the refinement only has to remove
/// drift of a few millimetres to centimetres. A Huber loss limits the pull of outliers, and the
/// result is kept only when it lowers the residual and stays within a small correction.
public enum PoseRefiner {
    public struct Point: Sendable {
        public var position: SIMD3<Float> // camera space
        public var weight: Float
        public init(position: SIMD3<Float>, weight: Float) { self.position = position; self.weight = weight }
    }

    public struct Result: Sendable {
        public var pose: simd_float4x4
        public var accepted: Bool
        public var residualBefore: Float
        public var residualAfter: Float
        public var iterations: Int
    }

    public struct Limits: Sendable {
        public var maxTranslation: Float = 0.04
        public var maxRotation: Float = 3 * .pi / 180
        public var minPoints = 250
        public init() {}
    }

    /// Camera space points on a coarse grid, with their preprocessing weights.
    public static func points(_ kf: Keyframe, weights: [Float], step: Int = 4) -> [Point] {
        let w = kf.info.depthWidth, h = kf.info.depthHeight
        guard weights.count == w * h else { return [] }
        var out: [Point] = []
        out.reserveCapacity((w / step) * (h / step))
        for v in stride(from: step / 2, to: h, by: step) {
            for u in stride(from: step / 2, to: w, by: step) {
                let i = v * w + u
                guard weights[i] > 0 else { continue }
                out.append(Point(position: kf.info.intrinsics.unproject(u: Float(u) + 0.5, v: Float(v) + 0.5, depth: kf.depth[i]),
                                 weight: weights[i]))
            }
        }
        return out
    }

    public static func refine(_ volume: TSDFVolume, points: [Point], initial: simd_float4x4,
                              limits: Limits = Limits(), maxIterations: Int = 12) -> Result {
        let huber = volume.truncation * 0.3
        var pose = initial
        var first: Float = .nan
        var last: Float = .nan
        var iterations = 0

        for it in 0..<maxIterations {
            iterations = it + 1
            var H = [Double](repeating: 0, count: 36)
            var b = [Double](repeating: 0, count: 6)
            var cost: Double = 0
            var used = 0
            for pt in points {
                let q4 = pose * SIMD4(pt.position, 1)
                let q = SIMD3(q4.x, q4.y, q4.z)
                guard let (r, g) = volume.sample(at: q) else { continue }
                let gl = simd_length(g)
                guard gl > 0.2 else { continue } // flat or inconsistent field
                let ar = abs(r)
                let robust: Float = ar <= huber ? 1 : huber / ar
                let w = Double(pt.weight * robust)
                // d(exp(ξ)·q)/dξ at 0 = [-[q]× | I], so J = [q × g, g].
                let jr = simd_cross(q, g)
                var J = SIMD8<Double>()
                J[0] = Double(jr.x); J[1] = Double(jr.y); J[2] = Double(jr.z)
                J[3] = Double(g.x); J[4] = Double(g.y); J[5] = Double(g.z)
                let rd = Double(r)
                for a in 0..<6 {
                    b[a] -= w * J[a] * rd
                    for c in a..<6 { H[a * 6 + c] += w * J[a] * J[c] }
                }
                cost += w * rd * rd
                used += 1
            }
            guard used >= limits.minPoints else {
                return Result(pose: initial, accepted: false, residualBefore: first, residualAfter: last, iterations: iterations)
            }
            let rms = Float((cost / Double(used)).squareRoot())
            if it == 0 { first = rms }
            last = rms
            for a in 0..<6 { for c in 0..<a { H[a * 6 + c] = H[c * 6 + a] } }
            for a in 0..<6 { H[a * 6 + a] *= 1.0001; H[a * 6 + a] += 1e-9 } // Levenberg damping
            guard let xi = solve6(H, b) else { break }
            let omega = SIMD3(Float(xi[0]), Float(xi[1]), Float(xi[2]))
            let t = SIMD3(Float(xi[3]), Float(xi[4]), Float(xi[5]))
            pose = exp(omega: omega, translation: t) * pose
            if simd_length(omega) < 1e-5 && simd_length(t) < 1e-5 { break }
        }

        let delta = pose * initial.inverse
        let dt = simd_length(SIMD3(delta.columns.3.x, delta.columns.3.y, delta.columns.3.z))
        let trace = delta.columns.0.x + delta.columns.1.y + delta.columns.2.z
        let angle = acos(max(-1, min(1, (trace - 1) / 2)))
        let improved = last.isFinite && first.isFinite && last <= first
        let ok = improved && dt <= limits.maxTranslation && angle <= limits.maxRotation
        return Result(pose: ok ? pose : initial, accepted: ok, residualBefore: first, residualAfter: last, iterations: iterations)
    }

    /// SE(3) exponential, rotation by Rodrigues (translation applied as is: corrections are small).
    static func exp(omega: SIMD3<Float>, translation t: SIMD3<Float>) -> simd_float4x4 {
        let theta = simd_length(omega)
        var R = matrix_identity_float3x3
        if theta > 1e-9 {
            let k = omega / theta
            let K = simd_float3x3(SIMD3(0, k.z, -k.y), SIMD3(-k.z, 0, k.x), SIMD3(k.y, -k.x, 0))
            R = matrix_identity_float3x3 + sin(theta) * K + (1 - cos(theta)) * (K * K)
        }
        return simd_float4x4(SIMD4(R.columns.0, 0), SIMD4(R.columns.1, 0), SIMD4(R.columns.2, 0), SIMD4(t, 1))
    }

    /// Solves the 6×6 system by Gaussian elimination with partial pivoting.
    static func solve6(_ A: [Double], _ b: [Double]) -> [Double]? {
        var m = A, x = b
        for col in 0..<6 {
            var pivot = col
            for r in (col + 1)..<6 where abs(m[r * 6 + col]) > abs(m[pivot * 6 + col]) { pivot = r }
            guard abs(m[pivot * 6 + col]) > 1e-12 else { return nil }
            if pivot != col {
                for c in 0..<6 { m.swapAt(col * 6 + c, pivot * 6 + c) }
                x.swapAt(col, pivot)
            }
            for r in (col + 1)..<6 {
                let f = m[r * 6 + col] / m[col * 6 + col]
                guard f != 0 else { continue }
                for c in col..<6 { m[r * 6 + c] -= f * m[col * 6 + c] }
                x[r] -= f * x[col]
            }
        }
        for r in stride(from: 5, through: 0, by: -1) {
            var s = x[r]
            for c in (r + 1)..<6 { s -= m[r * 6 + c] * x[c] }
            x[r] = s / m[r * 6 + r]
        }
        return x.allSatisfy(\.isFinite) ? x : nil
    }
}
