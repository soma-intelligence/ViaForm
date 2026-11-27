import Foundation
import ImageIO
import simd

/// The calibrated photos of an Object Capture scan: where each photo was taken and with which lens.
///
/// Apple's photogrammetry returns a pose and intrinsics per photo, but it does not document the
/// camera axes, whether the pose maps camera to world or the reverse, or whether the intrinsics
/// refer to the sensor image or the image turned upright. `PhotoCalibration.resolve` settles all
/// three by projecting Apple's coloured point cloud into the photos under each reading and keeping
/// the one where the colours match. Once saved, a `PhotoSet` is always in SomaScan's convention:
/// camera to world, camera looking along -Z with +Y up, intrinsics in pixels of the image as decoded.
public struct PhotoSet: Codable, Sendable {
    public struct Photo: Codable, Sendable {
        /// File name inside the scan's images folder.
        public var file: String
        /// Camera to world, column major.
        public var matrix: [Float]
        public var intrinsics: Intrinsics
        /// Size of the image as decoded (after turning it upright when `oriented`).
        public var width: Int
        public var height: Int
        public var oriented: Bool

        public init(file: String, cameraToWorld: simd_float4x4, intrinsics: Intrinsics, width: Int, height: Int, oriented: Bool) {
            self.file = file
            self.matrix = (0..<4).flatMap { c in (0..<4).map { r in cameraToWorld[c][r] } }
            self.intrinsics = intrinsics
            self.width = width
            self.height = height
            self.oriented = oriented
        }

        public var cameraToWorld: simd_float4x4 {
            simd_float4x4(columns: (SIMD4(matrix[0], matrix[1], matrix[2], matrix[3]), SIMD4(matrix[4], matrix[5], matrix[6], matrix[7]),
                                    SIMD4(matrix[8], matrix[9], matrix[10], matrix[11]), SIMD4(matrix[12], matrix[13], matrix[14], matrix[15])))
        }

        public var eye: SIMD3<Float> { SIMD3(matrix[12], matrix[13], matrix[14]) }
    }

    public var photos: [Photo]
    /// How the raw poses were read, for the record.
    public var convention: String

    public init(photos: [Photo], convention: String) {
        self.photos = photos
        self.convention = convention
    }

    public func save(to url: URL) throws {
        try JSONEncoder().encode(self).write(to: url, options: .atomic)
    }

    public static func load(from url: URL) -> PhotoSet? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode(PhotoSet.self, from: data)
    }
}

/// Apple's point cloud, kept to check the poses and the refined geometry.
public struct ColoredPoints: Sendable {
    public var positions: [SIMD3<Float>]
    public var colors: [SIMD3<UInt8>]

    public init(positions: [SIMD3<Float>], colors: [SIMD3<UInt8>]) {
        self.positions = positions
        self.colors = colors
    }

    /// Coloured vertices of a mesh (Apple's model with its texture sampled into vertex colours):
    /// a dense stand-in when the point cloud is sparse, since Apple textured it with the same poses.
    public init(mesh: ScanMesh) {
        positions = mesh.positions
        colors = mesh.hasColors ? mesh.colors.map { c in
            let q = simd_clamp(c, .zero, .one) * 255
            return SIMD3(UInt8(q.x), UInt8(q.y), UInt8(q.z))
        } : []
    }

    public func encoded() -> Data {
        var d = Data()
        var n = UInt32(positions.count)
        d.append(Data(bytes: &n, count: 4))
        positions.withUnsafeBytes { d.append(contentsOf: $0) }
        for c in colors { d.append(contentsOf: [c.x, c.y, c.z]) }
        return d
    }

    public init?(data: Data) {
        guard data.count >= 4 else { return nil }
        let n = Int(data.withUnsafeBytes { $0.loadUnaligned(as: UInt32.self) })
        let stride = MemoryLayout<SIMD3<Float>>.stride
        guard data.count >= 4 + n * stride + n * 3 else { return nil }
        var p = [SIMD3<Float>](repeating: .zero, count: n)
        var c = [SIMD3<UInt8>](repeating: .zero, count: n)
        data.withUnsafeBytes { raw in
            for i in 0..<n {
                let o = 4 + i * stride
                p[i] = SIMD3(raw.loadUnaligned(fromByteOffset: o, as: Float.self), raw.loadUnaligned(fromByteOffset: o + 4, as: Float.self),
                             raw.loadUnaligned(fromByteOffset: o + 8, as: Float.self))
                let q = 4 + n * stride + i * 3
                c[i] = SIMD3(raw[q], raw[q + 1], raw[q + 2])
            }
        }
        positions = p
        colors = c
    }
}

public enum PhotoCalibration {
    /// Receives one line per reading tried (diagnostics).
    nonisolated(unsafe) public static var diagnostics: ((String) -> Void)?

    /// One photo as Apple reports it.
    public struct RawPose: Sendable {
        public var url: URL
        public var transform: simd_float4x4
        public var intrinsics: simd_float3x3
        public init(url: URL, transform: simd_float4x4, intrinsics: simd_float3x3) {
            self.url = url
            self.transform = transform
            self.intrinsics = intrinsics
        }
    }

    public struct Result: Sendable {
        public var set: PhotoSet
        /// Correlation between point colours and photo colours under the chosen reading, -1...1.
        public var agreement: Float
        /// Share of points that land inside the photos in front of the camera.
        public var coverage: Float
    }

    struct Reading: CustomStringConvertible {
        var invert: Bool
        var openCV: Bool
        var oriented: Bool
        var description: String { "\(invert ? "world-to-camera" : "camera-to-world"), \(openCV ? "+Z forward" : "-Z forward"), \(oriented ? "upright" : "sensor") image" }
    }

    /// Tries the 8 readings of the raw poses. The right one puts the points in front of the cameras
    /// and inside the photos (coverage); colour agreement breaks ties. With `mesh`, points hidden
    /// behind the surface are left out of the colour test.
    public static func resolve(_ raw: [RawPose], points: ColoredPoints, mesh: ScanMesh? = nil) throws -> Result {
        guard !raw.isEmpty else { throw ScanError.noData("no photo poses") }
        guard points.positions.count >= 50 else { throw ScanError.noData("too few points to check the poses") }
        // A few thousand points and up to 8 photos spread over the capture are enough to tell readings apart.
        let step = max(1, points.positions.count / 4000)
        let sample = Swift.stride(from: 0, to: points.positions.count, by: step).map { $0 }
        let probe = Swift.stride(from: 0, to: raw.count, by: max(1, raw.count / 8)).map { raw[$0] }
        var images: [Bool: [(pixels: [UInt8], width: Int, height: Int)?]] = [:]
        for oriented in [false, true] { images[oriented] = probe.map { ImageDecoding.rgba(url: $0.url, maxSide: 640, oriented: oriented) } }

        var results: [(Reading, Float, Float)] = []
        for invert in [false, true] { for openCV in [false, true] { for oriented in [false, true] {
            let r = Reading(invert: invert, openCV: openCV, oriented: oriented)
            var sx = 0.0, sy = 0.0, sxx = 0.0, syy = 0.0, sxy = 0.0, n = 0.0
            var inside = 0, tried = 0
            for (k, pose) in probe.enumerated() {
                guard let img = images[oriented]?[k] else { continue }
                guard let K = intrinsics(pose.intrinsics, fullSize: fullSize(pose.url, oriented: oriented)) else { continue }
                let Ks = K.scaled(from: SIMD2(Float(K.cx * 2), Float(K.cy * 2)), to: SIMD2(Float(img.width), Float(img.height)))
                let toCam = cameraToWorld(pose.transform, r).inverse
                let depth = mesh.map { DepthRaster.render($0, cameraToWorld: toCam.inverse, intrinsics: Ks, width: img.width, height: img.height) }
                img.pixels.withUnsafeBufferPointer { P in
                    for i in sample {
                        tried += 1
                        let q = toCam * SIMD4(points.positions[i], 1)
                        guard let uv = Ks.project(SIMD3(q.x, q.y, q.z)),
                              uv.x >= 0, uv.y >= 0, uv.x < Float(img.width - 1), uv.y < Float(img.height - 1) else { continue }
                        inside += 1
                        if let depth {
                            let d0 = depth[Int(uv.y) * img.width + Int(uv.x)]
                            guard d0 > 0, abs(-q.z - d0) < 0.02 * d0 + 0.01 else { continue }
                        }
                        let c = ViewColoring.bilinear(P, img.width, img.height, uv.x, uv.y)
                        let a = Double(c.x * 0.3 + c.y * 0.59 + c.z * 0.11)
                        let pc = points.colors[i]
                        let b = (Double(pc.x) * 0.3 + Double(pc.y) * 0.59 + Double(pc.z) * 0.11) / 255
                        sx += a; sy += b; sxx += a * a; syy += b * b; sxy += a * b; n += 1
                    }
                }
            }
            guard n > 30 else { diagnostics?("\(Reading(invert: invert, openCV: openCV, oriented: oriented)): \(Int(n)) samples"); continue }
            let cov = sxy / n - sx / n * sy / n
            let corr = Float(cov / max(1e-9, ((sxx / n - sx * sx / n / n) * (syy / n - sy * sy / n / n)).squareRoot()))
            let coverage = Float(inside) / Float(max(1, tried))
            diagnostics?("\(r): agreement \(corr), coverage \(coverage), samples \(Int(n))")
            results.append((r, corr, coverage))
        } } }
        func score(_ x: (Reading, Float, Float)) -> Float { x.2 * (0.5 + 0.5 * max(0, x.1)) }
        results.sort { score($0) > score($1) }
        // Accept a reading that sees most points, and either matches colours or clearly beats the others.
        guard let (reading, corr, coverage) = results.first, coverage > 0.3,
              corr > 0.35 || results.count == 1 || coverage > results[1].2 * 1.5 else {
            throw ScanError.noData("the photo poses do not match the point cloud")
        }
        var photos: [PhotoSet.Photo] = []
        for pose in raw {
            let size = fullSize(pose.url, oriented: reading.oriented)
            guard let K = intrinsics(pose.intrinsics, fullSize: size) else { continue }
            // Apple may report intrinsics for a smaller copy of the photo. The principal point is near
            // the centre, not on it, so the scale is snapped to the nearest power of two.
            let ratio = Float(size.x) / (K.cx * 2)
            let s = [Float(0.25), 0.5, 1, 2, 4].min { abs(log($0 / ratio)) < abs(log($1 / ratio)) }!
            let Kfull = Intrinsics(fx: K.fx * s, fy: K.fy * s, cx: K.cx * s, cy: K.cy * s)
            photos.append(PhotoSet.Photo(file: pose.url.lastPathComponent, cameraToWorld: cameraToWorld(pose.transform, reading),
                                         intrinsics: Kfull, width: size.x, height: size.y, oriented: reading.oriented))
        }
        return Result(set: PhotoSet(photos: photos, convention: reading.description), agreement: corr, coverage: coverage)
    }

    static func cameraToWorld(_ t: simd_float4x4, _ r: Reading) -> simd_float4x4 {
        var m = r.invert ? t.inverse : t
        if r.openCV {
            // +Z forward, +Y down: flip Y and Z to get -Z forward, +Y up.
            m.columns.1 = -m.columns.1
            m.columns.2 = -m.columns.2
        }
        return m
    }

    /// Image size as stored, or turned upright.
    static func fullSize(_ url: URL, oriented: Bool) -> SIMD2<Int> {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int, let h = props[kCGImagePropertyPixelHeight] as? Int else { return SIMD2(0, 0) }
        let o = props[kCGImagePropertyOrientation] as? Int ?? 1
        return oriented && o >= 5 ? SIMD2(h, w) : SIMD2(w, h)
    }

    /// Reads a 3x3 camera matrix in either storage order. The principal point is checked against
    /// the image: Apple may report intrinsics for a smaller copy of the photo, so they are scaled to fit.
    static func intrinsics(_ m: simd_float3x3, fullSize size: SIMD2<Int>) -> Intrinsics? {
        // Column major K: columns.2 holds (cx, cy, 1). Row major storage puts cx in columns.0.z.
        let colMajor = abs(m.columns.2.z - 1) < 1e-3 && m.columns.2.x > 1
        let fx = m.columns.0.x, fy = m.columns.1.y
        let cx = colMajor ? m.columns.2.x : m.columns.0.z
        let cy = colMajor ? m.columns.2.y : m.columns.1.z
        guard fx > 0, fy > 0, cx > 0, cy > 0, size.x > 0 else { return nil }
        // The ratio of the principal point to the image must match for this orientation.
        let ratio = (cx / cy) / (Float(size.x) / Float(size.y))
        guard ratio > 0.8, ratio < 1.25 else { return nil }
        return Intrinsics(fx: fx, fy: fy, cx: cx, cy: cy)
    }
}
