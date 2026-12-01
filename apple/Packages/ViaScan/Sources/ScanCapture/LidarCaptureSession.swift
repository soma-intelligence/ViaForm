#if os(iOS)
import Foundation
import ARKit
import CoreImage
import ImageIO
import UIKit
import Observation
import ScanCore

/// LiDAR, LiDAR Advanced and Point Cloud capture on one ARKit world tracking session.
/// Records depth keyframes for fusion, a live coverage heatmap and (point cloud mode) live points.
@MainActor
@Observable
public final class LidarCaptureSession: NSObject {
    public enum State: Equatable {
        case idle
        case relocalizing
        case recording
        case finishing
        case finished
    }

    public struct Result {
        public var keyframeCount: Int
        public var worldMap: Data?
        public var arkitMesh: ScanMesh?
        public var pointCloud: PointCloud?
    }

    public let arSession = ARSession()
    public private(set) var state: State = .idle
    public private(set) var mode: ScanMode = .lidar
    public private(set) var settings: LidarSettings = .automatic
    public private(set) var keyframeCount = 0
    public private(set) var pointCount = 0
    public private(set) var trackingMessage: String?
    public private(set) var coverageMean: Float = 0
    public private(set) var coverageGood: Float = 0
    public private(set) var elapsed: TimeInterval = 0
    /// Live recommendation shown over the camera (speed, distance, light, surfaces, memory).
    public private(set) var tip: CaptureTip?
    /// Set when memory or storage ran low: new keyframes and points are no longer kept.
    public private(set) var savingPaused = false

    public let coverage = CoverageMap()
    /// Live points (point cloud mode), read by the renderer.
    public let livePoints = LivePoints()

    @ObservationIgnored private var store: KeyframeStore?
    @ObservationIgnored private let queue = DispatchQueue(label: "somascan.lidar.keyframes", qos: .userInitiated)
    @ObservationIgnored private let pointQueue = DispatchQueue(label: "somascan.lidar.points", qos: .utility)
    @ObservationIgnored private var pointsBusy = false
    @ObservationIgnored private var lastKeyframePose: simd_float4x4?
    @ObservationIgnored private var lastKeyframeTime: TimeInterval = 0
    @ObservationIgnored private var lastPointTime: TimeInterval = 0
    @ObservationIgnored private var startTime: Date?
    @ObservationIgnored private var pendingWrites = 0
    @ObservationIgnored private let ciContext = CIContext(options: [.cacheIntermediates: false])
    /// Previous frame, for the motion blur estimate.
    @ObservationIgnored private var previousPose: simd_float4x4?
    @ObservationIgnored private var previousTime: TimeInterval = 0
    /// When a keyframe became due; sharp frames are awaited for a short while after that.
    @ObservationIgnored private var dueSince: TimeInterval?
    @ObservationIgnored private var blurryStreak = 0
    /// Pose anchors added during the capture (loop closure carriers), by position.
    @ObservationIgnored private var poseAnchors: [(id: UUID, position: SIMD3<Float>)] = []
    // Coach state.
    @ObservationIgnored private var lastCoachTime: TimeInterval = 0
    @ObservationIgnored private var tipShownAt: TimeInterval = 0
    @ObservationIgnored private var smoothedSpeed: Float = 0
    @ObservationIgnored private var smoothedTurn: Float = 0
    @ObservationIgnored private var lastBlur: Float = 0
    @ObservationIgnored private var bestCoverage: Float = 0
    @ObservationIgnored private var coverageGainTime: TimeInterval = 0
    @ObservationIgnored private var startPosition: SIMD3<Float>?
    @ObservationIgnored private var lastDiskCheck: TimeInterval = 0
    @ObservationIgnored private var freeDisk: Int64 = .max

    /// Longest side of the stored color keyframes: enough for 4K texture atlases.
    static let keyframeImageSide: CGFloat = 1920
    /// Motion blur, in pixels of the stored color image, above which a frame is not kept.
    static let maxBlur: Float = 2.5

    public override init() {
        super.init()
        arSession.delegate = self
    }

    // MARK: Control

    /// Runs the AR session without recording (home screen preview). Pass a world map to extend a scan.
    public func startPreview(mode: ScanMode, settings: LidarSettings, worldMap: Data? = nil) {
        self.mode = mode
        self.settings = settings
        let config = ARWorldTrackingConfiguration()
        if ARWorldTrackingConfiguration.supportsSceneReconstruction(.meshWithClassification) {
            config.sceneReconstruction = .meshWithClassification
        } else if ARWorldTrackingConfiguration.supportsSceneReconstruction(.mesh) {
            config.sceneReconstruction = .mesh
        }
        var semantics: ARConfiguration.FrameSemantics = []
        if ARWorldTrackingConfiguration.supportsFrameSemantics(.sceneDepth) { semantics.insert(.sceneDepth) }
        if settings.maskPeople, ARWorldTrackingConfiguration.supportsFrameSemantics(.personSegmentationWithDepth) {
            semantics.insert(.personSegmentationWithDepth)
        }
        config.frameSemantics = semantics
        config.environmentTexturing = .none
        config.planeDetection = [.horizontal]
        if let fmt = ARWorldTrackingConfiguration.recommendedVideoFormatFor4KResolution, settings.resolution == .high {
            config.videoFormat = fmt
        }
        var options: ARSession.RunOptions = [.resetTracking, .removeExistingAnchors]
        if let worldMap, let map = try? NSKeyedUnarchiver.unarchivedObject(ofClass: ARWorldMap.self, from: worldMap) {
            config.initialWorldMap = map
            options = [.resetTracking, .removeExistingAnchors]
            state = .relocalizing
        } else {
            state = .idle
        }
        coverage.reset()
        livePoints.reset(voxelSize: settings.resolution == .high ? 0.005 : 0.01)
        arSession.run(config, options: options)
    }

    public func pause() {
        arSession.pause()
    }

    public func startRecording(into store: KeyframeStore) {
        self.store = store
        keyframeCount = store.count
        lastKeyframePose = nil
        dueSince = nil
        blurryStreak = 0
        poseAnchors = []
        startTime = Date()
        startPosition = nil
        bestCoverage = 0
        coverageGainTime = 0
        savingPaused = false
        state = .recording
    }

    /// Stops recording and collects the results. The AR session keeps running for the preview.
    public func finish() async -> Result {
        state = .finishing
        let mesh = currentARKitMesh()
        let map: Data? = await withCheckedContinuation { cont in
            arSession.getCurrentWorldMap { map, _ in
                let data = map.flatMap { try? NSKeyedArchiver.archivedData(withRootObject: $0, requiringSecureCoding: true) }
                cont.resume(returning: data)
            }
        }
        // Wait for pending keyframe writes.
        await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
            queue.async { [pointQueue] in pointQueue.async { cont.resume() } }
        }
        // ARKit refines its anchors when it closes loops or relocalizes: rebuild every keyframe
        // pose from its anchor so the parts of the scan line up again.
        if let anchors = arSession.currentFrame?.anchors {
            var map: [UUID: simd_float4x4] = [:]
            for a in anchors where !(a is ARMeshAnchor) && !(a is ARPlaneAnchor) { map[a.identifier] = a.transform }
            store?.reanchor(map)
        }
        try? store?.flush()
        let cloud = mode == .pointCloud ? livePoints.cloud() : nil
        state = .finished
        return Result(keyframeCount: store?.count ?? 0, worldMap: map, arkitMesh: mesh, pointCloud: cloud)
    }

    public func cancel() {
        state = .idle
        store = nil
    }

    // MARK: ARKit mesh

    public func currentARKitMesh() -> ScanMesh? {
        guard let anchors = arSession.currentFrame?.anchors.compactMap({ $0 as? ARMeshAnchor }), !anchors.isEmpty else { return nil }
        var mesh = ScanMesh()
        for anchor in anchors {
            let part = Self.mesh(from: anchor)
            let base = UInt32(mesh.positions.count)
            mesh.positions += part.positions
            mesh.indices += part.indices.map { $0 + base }
        }
        mesh.colors = mesh.positions.map { CoverageMap.color(coverage.quality(at: $0)) }
        mesh.computeNormals()
        return mesh
    }

    nonisolated static func mesh(from anchor: ARMeshAnchor) -> ScanMesh {
        let g = anchor.geometry
        let t = anchor.transform
        var positions = [SIMD3<Float>]()
        positions.reserveCapacity(g.vertices.count)
        let vb = g.vertices.buffer.contents().advanced(by: g.vertices.offset)
        for i in 0..<g.vertices.count {
            let p = vb.advanced(by: i * g.vertices.stride).assumingMemoryBound(to: Float.self)
            let w = t * SIMD4(p[0], p[1], p[2], 1)
            positions.append(SIMD3(w.x, w.y, w.z))
        }
        var indices = [UInt32]()
        let faces = g.faces
        indices.reserveCapacity(faces.count * 3)
        let fb = faces.buffer.contents()
        for i in 0..<(faces.count * faces.indexCountPerPrimitive) {
            if faces.bytesPerIndex == 4 {
                indices.append(fb.advanced(by: i * 4).assumingMemoryBound(to: UInt32.self).pointee)
            } else {
                indices.append(UInt32(fb.advanced(by: i * 2).assumingMemoryBound(to: UInt16.self).pointee))
            }
        }
        return ScanMesh(positions: positions, indices: indices)
    }

    // MARK: Frame handling

    private func handle(_ frame: ARFrame) {
        switch frame.camera.trackingState {
        case .normal:
            trackingMessage = nil
            if state == .relocalizing { state = .idle }
        case .limited(let reason):
            trackingMessage = switch reason {
            case .excessiveMotion: "Slow down"
            case .insufficientFeatures: "Point at more detail"
            case .initializing: "Initializing, move slowly"
            case .relocalizing: "Return to where the scan stopped"
            @unknown default: "Tracking limited"
            }
            updateCoach(frame)
            return
        case .notAvailable:
            trackingMessage = "Tracking unavailable"
            updateCoach(frame)
            return
        }
        lastBlur = motionBlur(frame)
        updateCoach(frame)
        guard state == .recording, !savingPaused, let depth = frame.sceneDepth else { return }
        if let startTime { elapsed = Date().timeIntervalSince(startTime) }

        let pose = frame.camera.transform
        let now = frame.timestamp
        let blur = lastBlur
        if startPosition == nil { startPosition = SIMD3(pose.columns.3.x, pose.columns.3.y, pose.columns.3.z) }

        if mode == .pointCloud, now - lastPointTime > 0.1, blur < Self.maxBlur * 2 {
            lastPointTime = now
            enqueuePoints(frame: frame, depth: depth)
        }
        // A warm phone keeps fewer keyframes so it does not throttle or shut the camera down.
        let thermal = ProcessInfo.processInfo.thermalState
        let interval = thermal == .serious || thermal == .critical ? 0.3 : 0.1
        guard now - lastKeyframeTime > interval, pendingWrites < 4 else { return }
        if dueSince == nil {
            var due = lastKeyframePose == nil
            if let last = lastKeyframePose {
                let moved = simd_distance(SIMD3(pose.columns.3.x, pose.columns.3.y, pose.columns.3.z),
                                          SIMD3(last.columns.3.x, last.columns.3.y, last.columns.3.z))
                let fwdA = -SIMD3(pose.columns.2.x, pose.columns.2.y, pose.columns.2.z)
                let fwdB = -SIMD3(last.columns.2.x, last.columns.2.y, last.columns.2.z)
                let angle = acos(max(-1, min(1, simd_dot(fwdA, fwdB))))
                due = moved > 0.04 || angle > 0.09 || now - lastKeyframeTime > 1.5
            }
            if due { dueSince = now }
        }
        guard let since = dueSince else { return }
        // Keep only sharp frames: blurred colour smears textures and blurred depth breaks stitching.
        // After a short wait a slightly blurred frame is accepted so coverage keeps going.
        let waited = now - since
        let limit = waited < 0.15 ? Self.maxBlur : (waited < 0.4 ? Self.maxBlur * 2 : Self.maxBlur * 4)
        guard blur <= limit else {
            blurryStreak += 1
            if blurryStreak > 30 { trackingMessage = "Move slower for sharp detail" }
            return
        }
        blurryStreak = 0
        dueSince = nil
        lastKeyframePose = pose
        lastKeyframeTime = now
        enqueueKeyframe(frame: frame, depth: depth, blur: blur, anchor: anchor(for: pose))
    }

    /// Motion blur in stored image pixels: angular and linear camera speed over the exposure.
    private func motionBlur(_ frame: ARFrame) -> Float {
        let pose = frame.camera.transform
        defer { previousPose = pose; previousTime = frame.timestamp }
        guard let prev = previousPose else { return 0 }
        let dt = Float(frame.timestamp - previousTime)
        guard dt > 0.001, dt < 0.2 else { return 0 }
        let delta = prev.inverse * pose
        let trace = delta.columns.0.x + delta.columns.1.y + delta.columns.2.z
        let omega = acos(max(-1, min(1, (trace - 1) / 2))) / dt
        let speed = simd_length(SIMD3(delta.columns.3.x, delta.columns.3.y, delta.columns.3.z)) / dt
        smoothedSpeed += (speed - smoothedSpeed) * 0.15
        smoothedTurn += (omega - smoothedTurn) * 0.15
        let exposure = Float(max(frame.camera.exposureDuration, 1.0 / 240))
        let res = frame.camera.imageResolution
        let fx = frame.camera.intrinsics[0][0] * Float(Self.keyframeImageSide / max(res.width, res.height))
        // Linear motion blurs less with distance; 1.2 m is a typical scan distance.
        return (omega + speed / 1.2) * exposure * fx
    }

    // MARK: Coach

    /// Measures the live signals and picks one tip, at most 3 times a second. A tip stays at least
    /// 1.5 s unless something more serious replaces it, so the text does not flicker.
    private func updateCoach(_ frame: ARFrame) {
        let now = frame.timestamp
        guard now - lastCoachTime > 0.33 else { return }
        lastCoachTime = now
        if now - lastDiskCheck > 5 {
            lastDiskCheck = now
            freeDisk = CaptureCoach.freeDisk()
        }
        var s = CaptureSignals()
        if case .limited = frame.camera.trackingState { s.trackingLimited = trackingMessage }
        if case .notAvailable = frame.camera.trackingState { s.trackingLimited = trackingMessage }
        s.speed = smoothedSpeed
        s.turnRate = smoothedTurn
        s.blur = lastBlur
        if let depth = frame.sceneDepth ?? frame.smoothedSceneDepth {
            let c = Self.centerDepth(depth)
            s.centerDepth = c.median
            s.highConfidence = c.highConfidence
        }
        if let light = frame.lightEstimate {
            // ARKit's ambient intensity is about 1000 in a well lit room.
            s.ambientLux = Float(light.ambientIntensity) * 0.5
        }
        s.recording = state == .recording
        s.pointCloud = mode == .pointCloud
        s.elapsed = elapsed
        s.coverageGood = coverageGood
        if coverageGood > bestCoverage + 0.01 {
            bestCoverage = coverageGood
            coverageGainTime = now
        }
        if coverageGainTime == 0 { coverageGainTime = now }
        s.sinceCoverageGain = now - coverageGainTime
        if let start = startPosition {
            let p = frame.camera.transform.columns.3
            s.fromStart = simd_distance(start, SIMD3(p.x, p.y, p.z))
        }
        s.thermal = ProcessInfo.processInfo.thermalState
        s.availableMemory = CaptureCoach.availableMemory()
        s.freeDisk = freeDisk

        // Watchdog: stop keeping data before the system kills the app, so the scan so far is saved.
        if state == .recording, !savingPaused, s.availableMemory < 220 << 20 || s.freeDisk < 400 << 20 {
            savingPaused = true
        }
        let next = CaptureCoach.tip(s)
        guard next != tip else { return }
        let rankUp = (next?.level ?? .good) > (tip?.level ?? .good)
        guard rankUp || now - tipShownAt > 1.5 else { return }
        if rankUp, let level = next?.level, level >= .warning {
            UINotificationFeedbackGenerator().notificationOccurred(level == .stop ? .error : .warning)
        }
        tip = next
        tipShownAt = now
    }

    /// Median depth and share of high confidence samples in the centre third of the depth map.
    private static func centerDepth(_ depth: ARDepthData) -> (median: Float, highConfidence: Float) {
        let map = depth.depthMap
        CVPixelBufferLockBaseAddress(map, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(map, .readOnly) }
        let w = CVPixelBufferGetWidth(map), h = CVPixelBufferGetHeight(map)
        let row = CVPixelBufferGetBytesPerRow(map)
        guard let base = CVPixelBufferGetBaseAddress(map), w > 9, h > 9 else { return (0, 1) }
        var conf: (UnsafeMutableRawPointer, Int)?
        if let cm = depth.confidenceMap {
            CVPixelBufferLockBaseAddress(cm, .readOnly)
            if let b = CVPixelBufferGetBaseAddress(cm) { conf = (b, CVPixelBufferGetBytesPerRow(cm)) }
        }
        defer { if let cm = depth.confidenceMap { CVPixelBufferUnlockBaseAddress(cm, .readOnly) } }
        var values: [Float] = []
        values.reserveCapacity(81)
        var high = 0, total = 0
        for j in 0..<9 {
            let y = h / 3 + j * (h / 3) / 9
            for i in 0..<9 {
                let x = w / 3 + i * (w / 3) / 9
                let d = base.advanced(by: y * row).assumingMemoryBound(to: Float32.self)[x]
                if d.isFinite && d > 0 { values.append(d) }
                if let (cb, crow) = conf {
                    total += 1
                    if cb.advanced(by: y * crow).assumingMemoryBound(to: UInt8.self)[x] >= 2 { high += 1 }
                }
            }
        }
        guard !values.isEmpty else { return (0, 1) }
        values.sort()
        return (values[values.count / 2], total > 0 ? Float(high) / Float(total) : 1)
    }

    /// Nearest pose anchor within 40 cm, or a new one at this pose.
    private func anchor(for pose: simd_float4x4) -> (UUID, simd_float4x4)? {
        let p = SIMD3(pose.columns.3.x, pose.columns.3.y, pose.columns.3.z)
        let frameAnchors = arSession.currentFrame?.anchors ?? []
        if let near = poseAnchors.min(by: { simd_distance($0.position, p) < simd_distance($1.position, p) }),
           simd_distance(near.position, p) < 0.4,
           let a = frameAnchors.first(where: { $0.identifier == near.id }) {
            return (a.identifier, a.transform.inverse * pose)
        }
        let a = ARAnchor(name: "somascan.pose", transform: pose)
        arSession.add(anchor: a)
        poseAnchors.append((a.identifier, p))
        return (a.identifier, matrix_identity_float4x4)
    }

    private struct DepthCopy {
        var depth: [Float]
        var confidence: [UInt8]?
        var width: Int
        var height: Int
    }

    private func copyDepth(_ depth: ARDepthData, segmentation: CVPixelBuffer?) -> DepthCopy {
        let map = depth.depthMap
        CVPixelBufferLockBaseAddress(map, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(map, .readOnly) }
        let w = CVPixelBufferGetWidth(map), h = CVPixelBufferGetHeight(map)
        let row = CVPixelBufferGetBytesPerRow(map)
        let base = CVPixelBufferGetBaseAddress(map)!
        var out = [Float](repeating: 0, count: w * h)
        for y in 0..<h {
            let src = base.advanced(by: y * row).assumingMemoryBound(to: Float32.self)
            for x in 0..<w { out[y * w + x] = src[x] }
        }
        var conf: [UInt8]?
        if let cm = depth.confidenceMap {
            CVPixelBufferLockBaseAddress(cm, .readOnly)
            let crow = CVPixelBufferGetBytesPerRow(cm)
            let cbase = CVPixelBufferGetBaseAddress(cm)!
            var c = [UInt8](repeating: 0, count: w * h)
            for y in 0..<h {
                let src = cbase.advanced(by: y * crow).assumingMemoryBound(to: UInt8.self)
                for x in 0..<w { c[y * w + x] = src[x] }
            }
            CVPixelBufferUnlockBaseAddress(cm, .readOnly)
            conf = c
        }
        if settings.maskPeople, let seg = segmentation {
            CVPixelBufferLockBaseAddress(seg, .readOnly)
            let sw = CVPixelBufferGetWidth(seg), sh = CVPixelBufferGetHeight(seg)
            let srow = CVPixelBufferGetBytesPerRow(seg)
            let sbase = CVPixelBufferGetBaseAddress(seg)!
            for y in 0..<h {
                let sy = y * sh / h
                let src = sbase.advanced(by: sy * srow).assumingMemoryBound(to: UInt8.self)
                for x in 0..<w where src[x * sw / w] != 0 { out[y * w + x] = 0 }
            }
            CVPixelBufferUnlockBaseAddress(seg, .readOnly)
        }
        return DepthCopy(depth: out, confidence: conf, width: w, height: h)
    }

    private func intrinsics(_ frame: ARFrame, depthSize: SIMD2<Float>) -> Intrinsics {
        let K = frame.camera.intrinsics
        let res = frame.camera.imageResolution
        return Intrinsics(fx: K[0][0], fy: K[1][1], cx: K[2][0], cy: K[2][1])
            .scaled(from: SIMD2(Float(res.width), Float(res.height)), to: depthSize)
    }

    private func enqueueKeyframe(frame: ARFrame, depth: ARDepthData, blur: Float, anchor: (UUID, simd_float4x4)?) {
        guard let store else { return }
        let copy = copyDepth(depth, segmentation: frame.segmentationBuffer)
        let K = intrinsics(frame, depthSize: SIMD2(Float(copy.width), Float(copy.height)))
        let pose = frame.camera.transform
        let timestamp = frame.timestamp
        let image = CIImage(cvPixelBuffer: frame.capturedImage)
        let ctx = ciContext
        let coverage = self.coverage
        pendingWrites += 1
        let side = Self.keyframeImageSide
        queue.async { [weak self] in
            // High resolution colour for texture atlases; decoders downsample it for fusion.
            let scale = min(1, side / max(image.extent.width, image.extent.height))
            let small = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
            // GPU resize and hardware JPEG in one call: much faster than a CGImage round trip,
            // so the camera buffer is released sooner and fewer keyframes are skipped.
            let rect = small.extent.integral
            let size = SIMD2(Int(rect.width), Int(rect.height))
            let quality = CIImageRepresentationOption(rawValue: kCGImageDestinationLossyCompressionQuality as String)
            let jpeg = ctx.jpegRepresentation(of: small.cropped(to: rect), colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!,
                                              options: [quality: 0.85])
            try? store.append(depth: copy.depth, width: copy.width, height: copy.height, confidence: copy.confidence,
                              jpeg: jpeg, imageSize: size, intrinsics: K, pose: pose, timestamp: timestamp,
                              extras: KeyframeExtras(anchorID: anchor?.0, anchorRelative: anchor?.1, motionBlur: blur))
            // Coverage from a sparse subset of the depth pixels.
            var obs: [(SIMD3<Float>, Float)] = []
            for y in stride(from: 0, to: copy.height, by: 6) {
                for x in stride(from: 0, to: copy.width, by: 6) {
                    let i = y * copy.width + x
                    let d = copy.depth[i]
                    guard d > 0.2, d < 5 else { continue }
                    let pc = K.unproject(u: Float(x) + 0.5, v: Float(y) + 0.5, depth: d)
                    let pw = pose * SIMD4(pc, 1)
                    obs.append((SIMD3(pw.x, pw.y, pw.z), CoverageMap.quality(distance: d, confidence: copy.confidence?[i] ?? 2)))
                }
            }
            coverage.observe(obs)
            let summary = coverage.summary()
            let count = store.count
            if count % 10 == 0 { try? store.flush() }
            DispatchQueue.main.async {
                guard let self else { return }
                self.pendingWrites -= 1
                self.keyframeCount = count
                self.coverageMean = summary.mean
                self.coverageGood = summary.good
            }
        }
    }

    private func enqueuePoints(frame: ARFrame, depth: ARDepthData) {
        let copy = copyDepth(depth, segmentation: frame.segmentationBuffer)
        let K = intrinsics(frame, depthSize: SIMD2(Float(copy.width), Float(copy.height)))
        let pose = frame.camera.transform
        let minConf = UInt8(settings.minConfidence.rawValue)
        let range = settings.minRange...settings.maxRange
        // Colors: sample the Y'CbCr camera image at depth resolution.
        let colors = Self.sampleColors(frame.capturedImage, width: copy.width, height: copy.height)
        let points = livePoints
        guard !pointsBusy else { return } // drop this batch rather than queue behind keyframes
        pointsBusy = true
        pointQueue.async { [weak self] in
            defer { DispatchQueue.main.async { self?.pointsBusy = false } }
            // Same noise model as the fusion: drops flying pixels at depth edges and grazing samples.
            let params = DepthPreprocessor.Parameters(minDepth: range.lowerBound, maxDepth: range.upperBound, minConfidence: minConf)
            let weights = DepthPreprocessor.weights(depth: copy.depth, confidence: copy.confidence ?? [], width: copy.width,
                                                    height: copy.height, intrinsics: K, parameters: params)
            var batch: [(SIMD3<Float>, SIMD3<Float>)] = []
            for y in stride(from: 0, to: copy.height, by: 2) {
                for x in stride(from: 0, to: copy.width, by: 2) {
                    let i = y * copy.width + x
                    let d = copy.depth[i]
                    guard weights[i] > 0 else { continue }
                    let pc = K.unproject(u: Float(x) + 0.5, v: Float(y) + 0.5, depth: d)
                    let pw = pose * SIMD4(pc, 1)
                    batch.append((SIMD3(pw.x, pw.y, pw.z), colors.isEmpty ? SIMD3(repeating: 0.8) : colors[i]))
                }
            }
            let total = points.add(batch)
            DispatchQueue.main.async { self?.pointCount = total }
        }
    }

    /// Converts the bi-planar Y'CbCr camera image to RGB samples on a coarse grid.
    nonisolated static func sampleColors(_ buffer: CVPixelBuffer, width: Int, height: Int) -> [SIMD3<Float>] {
        guard CVPixelBufferGetPlaneCount(buffer) >= 2 else { return [] }
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        let yw = CVPixelBufferGetWidthOfPlane(buffer, 0), yh = CVPixelBufferGetHeightOfPlane(buffer, 0)
        let yRow = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0), cRow = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1)
        guard let yBase = CVPixelBufferGetBaseAddressOfPlane(buffer, 0)?.assumingMemoryBound(to: UInt8.self),
              let cBase = CVPixelBufferGetBaseAddressOfPlane(buffer, 1)?.assumingMemoryBound(to: UInt8.self) else { return [] }
        var out = [SIMD3<Float>](repeating: .zero, count: width * height)
        for y in 0..<height {
            let iy = y * yh / height
            for x in 0..<width {
                let ix = x * yw / width
                let Y = Float(yBase[iy * yRow + ix])
                let ci = (iy / 2) * cRow + (ix / 2) * 2
                let cb = Float(cBase[ci]) - 128, cr = Float(cBase[ci + 1]) - 128
                let r = Y + 1.402 * cr, g = Y - 0.344 * cb - 0.714 * cr, b = Y + 1.772 * cb
                out[y * width + x] = simd_clamp(SIMD3(r, g, b) / 255, SIMD3(repeating: 0), SIMD3(repeating: 1))
            }
        }
        return out
    }
}

extension LidarCaptureSession: ARSessionDelegate {
    public nonisolated func session(_ session: ARSession, didUpdate frame: ARFrame) {
        guard Thread.isMainThread else { return } // delegateQueue is nil: ARKit calls on main
        MainActor.assumeIsolated { handle(frame) }
    }

    public nonisolated func session(_ session: ARSession, didFailWithError error: Error) {
        let message = error.localizedDescription
        Task { @MainActor in trackingMessage = message }
    }
}

/// Thread safe live point accumulator for the point cloud mode.
public final class LivePoints: @unchecked Sendable {
    private var acc = VoxelPointAccumulator(voxelSize: 0.01)
    private let lock = NSLock()

    /// About 60 MB of accumulator state; enough for a room at 1 cm or an object at 5 mm.
    public static let maxPoints = 1_500_000

    public func reset(voxelSize: Float) {
        lock.withLock { acc = VoxelPointAccumulator(voxelSize: voxelSize, maxPoints: Self.maxPoints) }
    }
    public func add(_ batch: [(SIMD3<Float>, SIMD3<Float>)]) -> Int {
        lock.withLock {
            for (p, c) in batch { acc.add(p, color: c) }
            return acc.count
        }
    }
    public var count: Int { lock.withLock { acc.count } }
    public func points(from: Int) -> PointCloud { lock.withLock { acc.points(from: from) } }
    public func cloud() -> PointCloud { lock.withLock { acc.cloud() } }
}
#endif
