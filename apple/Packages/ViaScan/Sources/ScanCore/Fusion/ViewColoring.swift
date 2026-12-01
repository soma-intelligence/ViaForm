import Foundation
import simd

/// Vertex colours from the best camera views instead of the TSDF running average.
///
/// Averaging every observation into the voxels blurs colour, because each frame adds its
/// pose error, motion blur and exposure. Selection based texturing (Waechter, Moehrle and
/// Goesele, "Let There Be Color!", ECCV 2014) keeps, for each surface element, the views that
/// see it closest and most frontally. Here that runs per vertex: each vertex keeps its three
/// best visible views, scored by cos²(incidence) / distance², checked for occlusion against
/// the keyframe's own depth map, and blends them. Three views rather than one hide the seams
/// that exposure changes cause, which Waechter et al. remove with a separate colour adjustment.
public enum ViewColoring {
    public static func colorize(_ mesh: inout ScanMesh, store: KeyframeStore, infos: [KeyframeInfo],
                                poses: [simd_float4x4], progress: (Double) -> Void = { _ in }) throws {
        let n = mesh.vertexCount
        guard n > 0, infos.count == poses.count, !infos.isEmpty else { return }
        if mesh.normals.count != n { mesh.computeNormals() }
        let positions = mesh.positions, normals = mesh.normals
        // Top 3 views per vertex.
        var bestW = [SIMD3<Float>](repeating: .zero, count: n)
        var bestC = [SIMD3<Float>](repeating: .zero, count: n * 3)
        let chunks = max(1, min(64, n / 2048))
        let chunkSize = (n + chunks - 1) / chunks

        for (k, info) in infos.enumerated() {
            try Task.checkCancellation()
            let kf = try store.load(info, colorMaxSide: 1280)
            // Decoded size, not the stored one: the image is downsampled while decoding.
            let iw = kf.info.imageWidth, ih = kf.info.imageHeight
            guard iw > 0, ih > 0, kf.rgba.count >= iw * ih * 4,
                  kf.depth.count >= info.depthWidth * info.depthHeight else { continue }
            let toCam = poses[k].inverse
            let eye = SIMD3(poses[k].columns.3.x, poses[k].columns.3.y, poses[k].columns.3.z)
            let K = info.intrinsics
            let w = info.depthWidth, h = info.depthHeight
            let sx = Float(iw) / Float(w), sy = Float(ih) / Float(h)
            kf.depth.withUnsafeBufferPointer { D in
                kf.rgba.withUnsafeBufferPointer { RGBA in
                    bestW.withUnsafeMutableBufferPointer { BW in
                        bestC.withUnsafeMutableBufferPointer { BC in
                            let bw = BW, bc = BC
                            DispatchQueue.concurrentPerform(iterations: chunks) { chunk in
                                let lo = chunk * chunkSize, hi = min(n, lo + chunkSize)
                                guard lo < hi else { return }
                                for i in lo..<hi {
                                    let p = positions[i]
                                    let toEye = eye - p
                                    let dist = simd_length(toEye)
                                    guard dist > 0.05 else { continue }
                                    let cosine = simd_dot(normals[i], toEye / dist)
                                    guard cosine > 0.25 else { continue }
                                    let pc4 = toCam * SIMD4(p, 1)
                                    let pc = SIMD3(pc4.x, pc4.y, pc4.z)
                                    guard let px = K.project(pc) else { continue }
                                    let u = Int(px.x), v = Int(px.y)
                                    // Stay off the outer border, where lens shading and rolling shutter are worst.
                                    guard u >= 2, v >= 2, u < w - 2, v < h - 2 else { continue }
                                    let z = -pc.z
                                    let d = D[v * w + u]
                                    guard d > 0, abs(d - z) < 0.01 + 0.02 * z else { continue } // occluded
                                    let score = cosine * cosine / max(0.04, z * z)
                                    var s = bw[i]
                                    guard score > s.z else { continue }
                                    let color = bilinear(RGBA, iw, ih, px.x * sx - 0.5, px.y * sy - 0.5)
                                    // Insert into the sorted top 3.
                                    if score > s.x {
                                        bc[i * 3 + 2] = bc[i * 3 + 1]; bc[i * 3 + 1] = bc[i * 3]; bc[i * 3] = color
                                        s = SIMD3(score, s.x, s.y)
                                    } else if score > s.y {
                                        bc[i * 3 + 2] = bc[i * 3 + 1]; bc[i * 3 + 1] = color
                                        s = SIMD3(s.x, score, s.y)
                                    } else {
                                        bc[i * 3 + 2] = color
                                        s.z = score
                                    }
                                    bw[i] = s
                                }
                            }
                        }
                    }
                }
            }
            progress(Double(k + 1) / Double(infos.count))
        }

        var colors = mesh.hasColors ? mesh.colors : [SIMD3<Float>](repeating: SIMD3(repeating: 0.75), count: n)
        for i in 0..<n {
            let s = bestW[i]
            let total = s.x + s.y + s.z
            guard total > 0 else { continue }
            let c0: SIMD3<Float> = bestC[i * 3] * s.x
            let c1: SIMD3<Float> = bestC[i * 3 + 1] * s.y
            let c2: SIMD3<Float> = bestC[i * 3 + 2] * s.z
            colors[i] = (c0 + c1 + c2) / total
        }
        mesh.colors = colors
    }

    @inline(__always)
    public static func bilinear(_ rgba: UnsafeBufferPointer<UInt8>, _ w: Int, _ h: Int, _ x: Float, _ y: Float) -> SIMD3<Float> {
        let xc = max(0, min(Float(w - 1), x)), yc = max(0, min(Float(h - 1), y))
        let x0 = Int(xc), y0 = Int(yc)
        let x1 = min(w - 1, x0 + 1), y1 = min(h - 1, y0 + 1)
        let fx = xc - Float(x0), fy = yc - Float(y0)
        @inline(__always) func px(_ x: Int, _ y: Int) -> SIMD3<Float> {
            let i = (y * w + x) * 4
            return SIMD3(Float(rgba[i]), Float(rgba[i + 1]), Float(rgba[i + 2]))
        }
        let gx: Float = 1 - fx, gy: Float = 1 - fy
        let top: SIMD3<Float> = px(x0, y0) * gx + px(x1, y0) * fx
        let bottom: SIMD3<Float> = px(x0, y1) * gx + px(x1, y1) * fx
        let mixed: SIMD3<Float> = top * gy + bottom * fy
        return mixed / 255
    }
}
