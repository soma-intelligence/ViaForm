import Foundation
import simd

/// Depth of a mesh seen from a photo, rasterised on the CPU. Photos carry no depth of their own,
/// so this z-buffer tells which surface each photo actually sees (occlusion test for texturing
/// and for the photometric refinement).
public enum DepthRaster {
    /// Depth in meters along the view axis (positive, 0 where no surface), `width` x `height`,
    /// for a camera with `intrinsics` already scaled to that size.
    public static func render(_ mesh: ScanMesh, cameraToWorld: simd_float4x4, intrinsics K: Intrinsics,
                              width: Int, height: Int) -> [Float] {
        var depth = [Float](repeating: .greatestFiniteMagnitude, count: width * height)
        let toCam = cameraToWorld.inverse
        // Screen positions and depths of every vertex once.
        var screen = [SIMD3<Float>](repeating: .zero, count: mesh.vertexCount)
        for (i, p) in mesh.positions.enumerated() {
            let q = toCam * SIMD4(p, 1)
            let d = -q.z
            screen[i] = d > 1e-4 ? SIMD3(K.fx * q.x / d + K.cx, -K.fy * q.y / d + K.cy, d) : SIMD3(0, 0, -1)
        }
        let idx = mesh.indices
        depth.withUnsafeMutableBufferPointer { D in
            for t in 0..<(idx.count / 3) {
                let a = screen[Int(idx[t * 3])], b = screen[Int(idx[t * 3 + 1])], c = screen[Int(idx[t * 3 + 2])]
                guard a.z > 0, b.z > 0, c.z > 0 else { continue }
                let minX = max(0, Int(min(a.x, b.x, c.x).rounded(.down)))
                let maxX = min(width - 1, Int(max(a.x, b.x, c.x).rounded(.up)))
                let minY = max(0, Int(min(a.y, b.y, c.y).rounded(.down)))
                let maxY = min(height - 1, Int(max(a.y, b.y, c.y).rounded(.up)))
                guard minX <= maxX, minY <= maxY else { continue }
                let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
                guard abs(area) > 1e-8 else { continue }
                let inv = 1 / area
                // Perspective correct depth: 1/z is linear in screen space.
                let ia = 1 / a.z, ib = 1 / b.z, ic = 1 / c.z
                for y in minY...maxY {
                    let py = Float(y) + 0.5
                    for x in minX...maxX {
                        let px = Float(x) + 0.5
                        let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inv
                        let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inv
                        let w2 = 1 - w0 - w1
                        guard w0 >= -1e-4, w1 >= -1e-4, w2 >= -1e-4 else { continue }
                        let z = 1 / (w0 * ia + w1 * ib + w2 * ic)
                        let o = y * width + x
                        if z < D[o] { D[o] = z }
                    }
                }
            }
            for i in 0..<D.count where D[i] == .greatestFiniteMagnitude { D[i] = 0 }
        }
        return depth
    }
}

/// Texturing and refinement views for the photos of a `PhotoSet`.
public enum PhotoViews {
    /// Long side of the occlusion depth maps.
    public static let depthSide = 640

    public static func textureViews(_ set: PhotoSet, images: URL, mesh: ScanMesh) -> [TextureAtlas.View] {
        let sharp = sharpness(set, images: images)
        return set.photos.enumerated().map { k, p in
            let scale = Float(depthSide) / Float(max(p.width, p.height))
            let dw = max(1, Int((Float(p.width) * scale).rounded())), dh = max(1, Int((Float(p.height) * scale).rounded()))
            let Kd = p.intrinsics.scaled(from: SIMD2(Float(p.width), Float(p.height)), to: SIMD2(Float(dw), Float(dh)))
            let pose = p.cameraToWorld
            return TextureAtlas.View(cameraToWorld: pose, intrinsics: p.intrinsics, imageWidth: p.width, imageHeight: p.height,
                                     sharpness: sharp[k], imageURL: images.appendingPathComponent(p.file), oriented: p.oriented,
                                     depthWidth: dw, depthHeight: dh,
                                     depth: { DepthRaster.render(mesh, cameraToWorld: pose, intrinsics: Kd, width: dw, height: dh) })
        }
    }

    /// Relative sharpness per photo (variance of the Laplacian on a small copy), 0.25...1.
    public static func sharpness(_ set: PhotoSet, images: URL) -> [Float] {
        var raw = [Float](repeating: 0, count: set.photos.count)
        DispatchQueue.concurrentPerform(iterations: set.photos.count) { k in
            let p = set.photos[k]
            guard let g = GrayImage(url: images.appendingPathComponent(p.file), maxSide: 768, oriented: p.oriented) else { return }
            var sum: Double = 0, sum2: Double = 0
            var n = 0
            for y in 1..<(g.height - 1) {
                for x in 1..<(g.width - 1) {
                    let i = y * g.width + x
                    let l = 4 * Float(g.pixels[i]) - Float(g.pixels[i - 1]) - Float(g.pixels[i + 1]) - Float(g.pixels[i - g.width]) - Float(g.pixels[i + g.width])
                    sum += Double(l); sum2 += Double(l * l); n += 1
                }
            }
            let mean = sum / Double(max(n, 1))
            let v = Float(sum2 / Double(max(n, 1)) - mean * mean)
            raw.withUnsafeMutableBufferPointer { $0[k] = v }
        }
        let sorted = raw.sorted()
        let top = max(1e-6, sorted[min(sorted.count - 1, sorted.count * 9 / 10)])
        return raw.map { min(1, max(0.25, $0 / top)) }
    }
}

/// 8 bit grey copy of a photo, for photo consistency measures.
public struct GrayImage: Sendable {
    public var pixels: [UInt8]
    public var width: Int
    public var height: Int

    public init?(url: URL, maxSide: Int, oriented: Bool) {
        guard let rgba = ImageDecoding.rgba(url: url, maxSide: maxSide, oriented: oriented) else { return nil }
        let count = rgba.width * rgba.height
        width = rgba.width
        height = rgba.height
        var g = [UInt8](repeating: 0, count: count)
        rgba.pixels.withUnsafeBufferPointer { P in
            for i in 0..<count {
                let v = (UInt32(P[i * 4]) * 77 + UInt32(P[i * 4 + 1]) * 150 + UInt32(P[i * 4 + 2]) * 29) >> 8
                g[i] = UInt8(v)
            }
        }
        pixels = g
    }

    public init(pixels: [UInt8], width: Int, height: Int) {
        self.pixels = pixels
        self.width = width
        self.height = height
    }

    /// Bilinear sample at pixel coordinates (pixel centres at +0.5), nil outside.
    @inline(__always)
    public func sample(_ x: Float, _ y: Float) -> Float? {
        let fx = x - 0.5, fy = y - 0.5
        guard fx >= 0, fy >= 0, fx < Float(width - 1), fy < Float(height - 1) else { return nil }
        let x0 = Int(fx), y0 = Int(fy)
        let ax = fx - Float(x0), ay = fy - Float(y0)
        let i = y0 * width + x0
        return pixels.withUnsafeBufferPointer { P in
            let top = Float(P[i]) * (1 - ax) + Float(P[i + 1]) * ax
            let bottom = Float(P[i + width]) * (1 - ax) + Float(P[i + width + 1]) * ax
            return top * (1 - ay) + bottom * ay
        }
    }
}
