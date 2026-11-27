import Foundation
import simd
import CoreGraphics

/// Analytic test scene (floor, sphere, box) rendered to depth keyframes.
/// Used by tests and by the demo scan, so the whole pipeline runs without a LiDAR device.
public enum SyntheticScene {
    static let sphereCenter = SIMD3<Float>(0, 0.3, 0)
    static let sphereRadius: Float = 0.3
    static let boxMin = SIMD3<Float>(0.45, 0, -0.2), boxMax = SIMD3<Float>(0.85, 0.25, 0.2)

    /// Ray hit: distance along the ray and surface color.
    static func hit(origin o: SIMD3<Float>, dir d: SIMD3<Float>) -> (Float, SIMD3<Float>)? {
        var best: (Float, SIMD3<Float>)?
        // Floor y = 0, 2.4 m square, checker colors.
        if d.y < -1e-5 {
            let t = -o.y / d.y
            let p = o + d * t
            if abs(p.x) < 1.2, abs(p.z) < 1.2 {
                let checker = (Int(floor(p.x * 4)) + Int(floor(p.z * 4))) & 1 == 0
                best = (t, checker ? SIMD3(0.82, 0.80, 0.76) : SIMD3(0.45, 0.42, 0.40))
            }
        }
        let oc = o - sphereCenter
        let b = simd_dot(oc, d), c = simd_dot(oc, oc) - sphereRadius * sphereRadius
        let disc = b * b - c
        if disc > 0 {
            let t = -b - sqrt(disc)
            if t > 0, t < (best?.0 ?? .infinity) {
                let n = simd_normalize(o + d * t - sphereCenter)
                best = (t, SIMD3(0.9, 0.45 + 0.3 * n.y, 0.15))
            }
        }
        // Slab test for the box.
        let inv = 1 / d
        let t0 = (boxMin - o) * inv, t1 = (boxMax - o) * inv
        let tmin = simd_reduce_max(simd_min(t0, t1)), tmax = simd_reduce_min(simd_max(t0, t1))
        if tmax > max(tmin, 0), tmin > 0, tmin < (best?.0 ?? .infinity) {
            best = (tmin, SIMD3(0.2, 0.45, 0.85))
        }
        return best
    }

    static func lookAt(eye: SIMD3<Float>, target: SIMD3<Float>) -> simd_float4x4 {
        let f = simd_normalize(target - eye)
        let x = simd_normalize(simd_cross(f, SIMD3(0, 1, 0)))
        let y = simd_cross(x, f)
        return simd_float4x4(SIMD4(x, 0), SIMD4(y, 0), SIMD4(-f, 0), SIMD4(eye, 1))
    }

    /// Writes an orbit of `count` keyframes into the store.
    public static func writeKeyframes(to store: KeyframeStore, count: Int = 36) throws {
        let w = 256, h = 192
        let K = Intrinsics(fx: 212, fy: 212, cx: Float(w) / 2, cy: Float(h) / 2)
        for i in 0..<count {
            let a = Float(i) / Float(count) * 2 * .pi
            let elevation: Float = i % 2 == 0 ? 0.9 : 1.4
            let eye = SIMD3(cos(a) * 1.6, elevation, sin(a) * 1.6)
            let pose = lookAt(eye: eye, target: SIMD3(0.15, 0.2, 0))
            let rot = simd_float3x3(SIMD3(pose.columns.0.x, pose.columns.0.y, pose.columns.0.z),
                                    SIMD3(pose.columns.1.x, pose.columns.1.y, pose.columns.1.z),
                                    SIMD3(pose.columns.2.x, pose.columns.2.y, pose.columns.2.z))
            var depth = [Float](repeating: 0, count: w * h)
            var rgba = [UInt8](repeating: 255, count: w * h * 4)
            for v in 0..<h {
                for u in 0..<w {
                    let dc = K.unproject(u: Float(u) + 0.5, v: Float(v) + 0.5, depth: 1)
                    let dw = rot * dc
                    let len = simd_length(dw)
                    if let (t, color) = hit(origin: eye, dir: dw / len) {
                        depth[v * w + u] = t / len
                        let k = (v * w + u) * 4
                        rgba[k] = UInt8(color.x * 255); rgba[k + 1] = UInt8(color.y * 255); rgba[k + 2] = UInt8(color.z * 255)
                    }
                }
            }
            var jpeg: Data?
            rgba.withUnsafeMutableBytes { buf in
                if let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                       space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
                   let image = ctx.makeImage() {
                    jpeg = ImageDecoding.jpeg(image, quality: 0.9)
                }
            }
            try store.append(depth: depth, width: w, height: h, confidence: [UInt8](repeating: 2, count: w * h), jpeg: jpeg,
                             imageSize: SIMD2(w, h), intrinsics: K, pose: pose, timestamp: Double(i))
        }
        try store.flush()
    }
}
