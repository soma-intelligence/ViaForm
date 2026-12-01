import Foundation
import simd
import ImageIO
import CoreGraphics
import UniformTypeIdentifiers

/// Pinhole intrinsics expressed at the depth map resolution.
/// Camera space follows ARKit: +x right, +y up, camera looks down -z. Image v goes down.
public struct Intrinsics: Codable, Hashable, Sendable {
    public var fx: Float
    public var fy: Float
    public var cx: Float
    public var cy: Float

    public init(fx: Float, fy: Float, cx: Float, cy: Float) {
        self.fx = fx; self.fy = fy; self.cx = cx; self.cy = cy
    }

    /// Scales intrinsics from one image resolution to another (same aspect and crop).
    public func scaled(from: SIMD2<Float>, to: SIMD2<Float>) -> Intrinsics {
        let s = to / from
        return Intrinsics(fx: fx * s.x, fy: fy * s.y, cx: cx * s.x, cy: cy * s.y)
    }

    /// Camera space point at depth `d` (meters, positive) for pixel center (u, v).
    @inline(__always)
    public func unproject(u: Float, v: Float, depth d: Float) -> SIMD3<Float> {
        SIMD3((u - cx) / fx * d, -(v - cy) / fy * d, -d)
    }

    /// Pixel for a camera space point, nil when behind the camera.
    @inline(__always)
    public func project(_ p: SIMD3<Float>) -> SIMD2<Float>? {
        guard p.z < -1e-4 else { return nil }
        let d = -p.z
        return SIMD2(fx * p.x / d + cx, -fy * p.y / d + cy)
    }
}

/// Metadata of one depth keyframe. Pixel data lives in side files.
public struct KeyframeInfo: Codable, Sendable {
    public var index: Int
    public var timestamp: Double
    public var depthWidth: Int
    public var depthHeight: Int
    public var intrinsics: Intrinsics
    /// Camera to world (or camera to head for TrueDepth), column major 16 floats.
    public var pose: [Float]
    public var hasConfidence: Bool
    public var imageWidth: Int
    public var imageHeight: Int
    /// ARKit anchor the pose is attached to, and the pose relative to it (16 floats).
    /// ARKit moves its anchors when it closes loops or relocalizes, so the final camera
    /// poses are rebuilt from the anchors at the end of the capture.
    public var anchorID: UUID?
    public var anchorRelative: [Float]?
    /// Estimated motion blur in color image pixels at capture time.
    public var motionBlur: Float?

    public var cameraToWorld: simd_float4x4 {
        simd_float4x4(SIMD4(pose[0], pose[1], pose[2], pose[3]), SIMD4(pose[4], pose[5], pose[6], pose[7]),
                      SIMD4(pose[8], pose[9], pose[10], pose[11]), SIMD4(pose[12], pose[13], pose[14], pose[15]))
    }

    public static func encode(_ m: simd_float4x4) -> [Float] {
        [m.columns.0, m.columns.1, m.columns.2, m.columns.3].flatMap { [$0.x, $0.y, $0.z, $0.w] }
    }

    public static func decode(_ p: [Float]) -> simd_float4x4 {
        simd_float4x4(SIMD4(p[0], p[1], p[2], p[3]), SIMD4(p[4], p[5], p[6], p[7]),
                      SIMD4(p[8], p[9], p[10], p[11]), SIMD4(p[12], p[13], p[14], p[15]))
    }
}

/// Capture time extras stored with a keyframe.
public struct KeyframeExtras: Sendable {
    public var anchorID: UUID?
    public var anchorRelative: simd_float4x4?
    public var motionBlur: Float?
    public init(anchorID: UUID? = nil, anchorRelative: simd_float4x4? = nil, motionBlur: Float? = nil) {
        self.anchorID = anchorID
        self.anchorRelative = anchorRelative
        self.motionBlur = motionBlur
    }
}

/// A decoded keyframe ready for fusion.
public struct Keyframe: Sendable {
    public var info: KeyframeInfo
    /// Depth in meters, row major, 0 = invalid.
    public var depth: [Float]
    /// ARKit confidence 0 / 1 / 2, empty when unknown.
    public var confidence: [UInt8]
    /// RGBA8 color image, row major.
    public var rgba: [UInt8]

    public init(info: KeyframeInfo, depth: [Float], confidence: [UInt8], rgba: [UInt8]) {
        self.info = info
        self.depth = depth
        self.confidence = confidence
        self.rgba = rgba
    }

    /// Linear color for a depth pixel, sampled from the color image.
    @inline(__always)
    public func color(atDepthPixel u: Int, _ v: Int) -> SIMD3<Float> {
        guard !rgba.isEmpty else { return SIMD3(repeating: 0.75) }
        let x = min(info.imageWidth - 1, u * info.imageWidth / info.depthWidth)
        let y = min(info.imageHeight - 1, v * info.imageHeight / info.depthHeight)
        let i = (y * info.imageWidth + x) * 4
        return SIMD3(Float(rgba[i]), Float(rgba[i + 1]), Float(rgba[i + 2])) / 255
    }
}

/// Reads and writes keyframes in a folder:
/// `keyframes.json`, `kf_<n>.depth` (UInt16, 0.1 mm units), `kf_<n>.conf` (UInt8), `kf_<n>.jpg`.
public final class KeyframeStore: @unchecked Sendable {
    public let directory: URL
    private var infos: [KeyframeInfo] = []
    private let lock = NSLock()

    public static let depthUnit: Float = 0.0001

    public init(directory: URL) {
        self.directory = directory
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        if let data = try? Data(contentsOf: indexURL),
           let list = try? JSONDecoder().decode([KeyframeInfo].self, from: data) {
            infos = list
        }
    }

    private var indexURL: URL { directory.appendingPathComponent("keyframes.json") }
    private func url(_ i: Int, _ ext: String) -> URL { directory.appendingPathComponent(String(format: "kf_%05d.%@", i, ext)) }

    public var count: Int { lock.withLock { infos.count } }
    public var allInfos: [KeyframeInfo] { lock.withLock { infos } }

    /// Appends a keyframe. `depth` in meters; `jpeg` already encoded color image.
    public func append(depth: [Float], width: Int, height: Int, confidence: [UInt8]?, jpeg: Data?,
                       imageSize: SIMD2<Int>, intrinsics: Intrinsics, pose: simd_float4x4, timestamp: Double,
                       extras: KeyframeExtras = KeyframeExtras()) throws {
        let index = lock.withLock { (infos.last?.index ?? -1) + 1 }
        let q = depth.map { d -> UInt16 in
            guard d.isFinite, d > 0 else { return 0 }
            return UInt16(min(65535, (d / Self.depthUnit).rounded()))
        }
        try q.withUnsafeBytes { try Data($0).write(to: url(index, "depth")) }
        if let confidence { try Data(confidence).write(to: url(index, "conf")) }
        if let jpeg { try jpeg.write(to: url(index, "jpg")) }
        var info = KeyframeInfo(index: index, timestamp: timestamp, depthWidth: width, depthHeight: height,
                                intrinsics: intrinsics, pose: KeyframeInfo.encode(pose),
                                hasConfidence: confidence != nil,
                                imageWidth: jpeg == nil ? 0 : imageSize.x, imageHeight: jpeg == nil ? 0 : imageSize.y)
        info.anchorID = extras.anchorID
        info.anchorRelative = extras.anchorRelative.map(KeyframeInfo.encode)
        info.motionBlur = extras.motionBlur
        lock.withLock { infos.append(info) }
    }

    /// Rebuilds camera poses from the final anchor transforms (loop closure and relocalization
    /// corrections from ARKit). Returns how many poses changed by more than 1 mm.
    @discardableResult
    public func reanchor(_ anchors: [UUID: simd_float4x4]) -> Int {
        lock.withLock {
            var changed = 0
            for k in infos.indices {
                guard let id = infos[k].anchorID, let rel = infos[k].anchorRelative, rel.count == 16,
                      let a = anchors[id] else { continue }
                let new = a * KeyframeInfo.decode(rel)
                let old = infos[k].cameraToWorld
                if simd_distance(new.columns.3, old.columns.3) > 0.001 { changed += 1 }
                infos[k].pose = KeyframeInfo.encode(new)
            }
            return changed
        }
    }

    /// Replaces poses by keyframe index (global pose optimisation results).
    public func setPoses(_ poses: [Int: simd_float4x4]) {
        lock.withLock {
            for k in infos.indices { if let p = poses[infos[k].index] { infos[k].pose = KeyframeInfo.encode(p) } }
        }
    }

    public func flush() throws {
        let data = try JSONEncoder().encode(allInfos)
        try data.write(to: indexURL, options: .atomic)
    }

    /// Color image file of a keyframe, if any.
    public func imageURL(_ info: KeyframeInfo) -> URL? { info.imageWidth > 0 ? url(info.index, "jpg") : nil }

    /// Loads a keyframe. `colorMaxSide` downsamples the color image while decoding (0 skips color).
    public func load(_ info: KeyframeInfo, colorMaxSide: Int) throws -> Keyframe {
        let raw = try Data(contentsOf: url(info.index, "depth"))
        let depth: [Float] = raw.withUnsafeBytes { buf in
            buf.bindMemory(to: UInt16.self).map { Float($0) * Self.depthUnit }
        }
        let conf = info.hasConfidence ? [UInt8]((try? Data(contentsOf: url(info.index, "conf"))) ?? Data()) : []
        var rgba: [UInt8] = []
        var info = info
        if colorMaxSide > 0, info.imageWidth > 0, let decoded = ImageDecoding.rgba(url: url(info.index, "jpg"), maxSide: colorMaxSide) {
            rgba = decoded.pixels
            info.imageWidth = decoded.width
            info.imageHeight = decoded.height
        } else {
            info.imageWidth = 0
        }
        return Keyframe(info: info, depth: depth, confidence: conf, rgba: rgba)
    }

    public func load(_ info: KeyframeInfo) throws -> Keyframe {
        let raw = try Data(contentsOf: url(info.index, "depth"))
        let depth: [Float] = raw.withUnsafeBytes { buf in
            buf.bindMemory(to: UInt16.self).map { Float($0) * Self.depthUnit }
        }
        let conf = info.hasConfidence ? [UInt8]((try? Data(contentsOf: url(info.index, "conf"))) ?? Data()) : []
        var rgba: [UInt8] = []
        var info = info
        if info.imageWidth > 0, let decoded = ImageDecoding.rgba(url: url(info.index, "jpg")) {
            rgba = decoded.pixels
            info.imageWidth = decoded.width
            info.imageHeight = decoded.height
        } else {
            info.imageWidth = 0
        }
        return Keyframe(info: info, depth: depth, confidence: conf, rgba: rgba)
    }
}

public enum ImageDecoding {
    public static func size(_ data: Data) -> SIMD2<Int>? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int, let h = props[kCGImagePropertyPixelHeight] as? Int else { return nil }
        return SIMD2(w, h)
    }

    /// JPEG from raw RGBA8 pixels.
    public static func jpeg(rgba: [UInt8], width: Int, height: Int, quality: Double) -> Data? {
        let data = Data(rgba)
        guard let provider = CGDataProvider(data: data as CFData),
              let image = CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
                                  space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
                                  provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent) else { return nil }
        return jpeg(image, quality: quality)
    }

    /// A file inside a USDZ, as SceneKit addresses it: `model.usdz?offset=N&size=M`.
    public static func packageSlice(_ url: URL) -> Data? {
        guard url.isFileURL, let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
              let offset = items.first(where: { $0.name == "offset" })?.value.flatMap(Int.init),
              let size = items.first(where: { $0.name == "size" })?.value.flatMap(Int.init),
              let handle = try? FileHandle(forReadingFrom: URL(fileURLWithPath: url.path)) else { return nil }
        defer { try? handle.close() }
        try? handle.seek(toOffset: UInt64(offset))
        guard let data = try? handle.read(upToCount: size), data.count == size else { return nil }
        return data
    }

    public static func rgba(data: Data) -> (pixels: [UInt8], width: Int, height: Int)? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateImageAtIndex(src, 0, nil) else { return nil }
        return rgba(image: image)
    }

    public static func rgba(url: URL) -> (pixels: [UInt8], width: Int, height: Int)? {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
              let image = CGImageSourceCreateImageAtIndex(src, 0, nil) else { return nil }
        return rgba(image: image)
    }

    /// Decodes with downsampling in the decoder, much faster than decoding then scaling.
    public static func rgba(url: URL, maxSide: Int, oriented: Bool = false) -> (pixels: [UInt8], width: Int, height: Int)? {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let opts: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                     kCGImageSourceThumbnailMaxPixelSize: maxSide,
                                     kCGImageSourceCreateThumbnailWithTransform: oriented,
                                     kCGImageSourceShouldCacheImmediately: true]
        guard let image = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else { return nil }
        return rgba(image: image)
    }

    public static func rgba(image: CGImage) -> (pixels: [UInt8], width: Int, height: Int)? {
        let w = image.width, h = image.height
        var pixels = [UInt8](repeating: 0, count: w * h * 4)
        let ok = pixels.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                      space: CGColorSpaceCreateDeviceRGB(),
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        }
        return ok ? (pixels, w, h) : nil
    }

    public static func jpeg(_ image: CGImage, quality: Double = 0.8) -> Data? {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)
        return CGImageDestinationFinalize(dest) ? data as Data : nil
    }
}
