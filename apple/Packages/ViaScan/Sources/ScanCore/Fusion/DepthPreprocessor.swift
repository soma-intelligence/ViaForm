import Foundation
import simd

/// Per pixel trust for a LiDAR / TrueDepth depth map, before fusion.
///
/// Three effects dominate the error of phone depth sensors, and each gets a rule:
/// - Mixed ("flying") pixels at depth discontinuities: a time-of-flight pixel that sees both a
///   foreground edge and the background reports a depth in between, floating in empty space.
///   A pixel is dropped when one of its 4 neighbours jumps by more than the noise allows.
/// - Axial noise that grows with the square of the distance, and lateral noise that grows at
///   grazing incidence (the Kinect / ToF noise model of Nguyen, Izadi and Lovell, 3DIMPVT 2012,
///   which also describes the iPhone LiDAR well: MobileBrick, CVPR 2023, reports its depth as
///   the weak link of mobile reconstruction).
/// - ARKit's own confidence map.
///
/// The weight is the inverse variance of that model, so the TSDF running average becomes a
/// maximum likelihood estimate instead of a plain mean (as in the weighting schemes of
/// Curless and Levoy 1996 and KinectFusion, Newcombe et al. 2011).
public enum DepthPreprocessor {
    public struct Parameters: Sendable {
        public var minDepth: Float
        public var maxDepth: Float
        public var minConfidence: UInt8
        /// Allowed jump to a neighbour: absolute part (meters) plus a part growing with depth².
        public var edgeAbsolute: Float = 0.012
        public var edgeQuadratic: Float = 0.035
        /// Samples seen at more than about 78° from the surface normal are dropped.
        public var minIncidenceCosine: Float = 0.2

        public init(minDepth: Float, maxDepth: Float, minConfidence: UInt8) {
            self.minDepth = minDepth
            self.maxDepth = maxDepth
            self.minConfidence = minConfidence
        }
    }

    /// Weight per pixel, 0 for rejected pixels. Normalised to about 1 for a confident,
    /// frontal sample at 1 m.
    public static func weights(depth: [Float], confidence: [UInt8], width w: Int, height h: Int,
                               intrinsics K: Intrinsics, parameters p: Parameters) -> [Float] {
        var out = [Float](repeating: 0, count: w * h)
        guard w > 2, h > 2, depth.count == w * h else { return out }
        let hasConf = confidence.count == w * h
        depth.withUnsafeBufferPointer { D in
            out.withUnsafeMutableBufferPointer { W in
                for v in 1..<(h - 1) {
                    for u in 1..<(w - 1) {
                        let i = v * w + u
                        let d = D[i]
                        guard d > p.minDepth, d < p.maxDepth else { continue }
                        var conf: Float = 1
                        if hasConf {
                            let c = confidence[i]
                            if c < p.minConfidence { continue }
                            conf = c >= 2 ? 1 : (c == 1 ? 0.35 : 0.1)
                        }
                        let l = D[i - 1], r = D[i + 1], up = D[i - w], dn = D[i + w]
                        guard l > 0, r > 0, up > 0, dn > 0 else { continue }
                        let tol = p.edgeAbsolute + p.edgeQuadratic * d * d
                        if abs(l - d) > tol || abs(r - d) > tol || abs(up - d) > tol || abs(dn - d) > tol { continue }
                        // Normal from central differences in camera space.
                        let fu = Float(u) + 0.5, fv = Float(v) + 0.5
                        let pl = K.unproject(u: fu - 1, v: fv, depth: l), pr = K.unproject(u: fu + 1, v: fv, depth: r)
                        let pu = K.unproject(u: fu, v: fv - 1, depth: up), pd = K.unproject(u: fu, v: fv + 1, depth: dn)
                        let n = simd_cross(pr - pl, pd - pu)
                        let nl = simd_length(n)
                        guard nl > 1e-12 else { continue }
                        let pc = K.unproject(u: fu, v: fv, depth: d)
                        let cosine = abs(simd_dot(n / nl, simd_normalize(pc)))
                        guard cosine > p.minIncidenceCosine else { continue }
                        let dd = max(0.3, d)
                        W[i] = conf * cosine / (dd * dd)
                    }
                }
            }
        }
        return out
    }

    public static func weights(_ kf: Keyframe, parameters: Parameters) -> [Float] {
        weights(depth: kf.depth, confidence: kf.confidence, width: kf.info.depthWidth, height: kf.info.depthHeight,
                intrinsics: kf.info.intrinsics, parameters: parameters)
    }
}
