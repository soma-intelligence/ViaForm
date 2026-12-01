#if os(iOS)
import SwiftUI
import ARKit
import SceneKit
import AVFoundation
import CoreImage
import ScanCore

/// High precision head scan with the TrueDepth camera.
/// Depth frames are stored in head space (camera to head pose) so the user can turn the head
/// in front of the phone; fusion then builds a 1 to 3 mm mesh.
@MainActor
@Observable
public final class TrueDepthCaptureSession: NSObject {
    public let arSession = ARSession()
    public private(set) var isRecording = false
    public private(set) var faceVisible = false
    public private(set) var keyframeCount = 0
    /// Covered yaw sectors (-90° to 90° in 12 sectors) and pitch sectors (3).
    public private(set) var coveredSectors = Set<Int>()
    public static let yawSectors = 12

    @ObservationIgnored private var store: KeyframeStore?
    @ObservationIgnored private let queue = DispatchQueue(label: "somascan.truedepth", qos: .userInitiated)
    @ObservationIgnored private var lastHeadPose: simd_float4x4?
    @ObservationIgnored private var lastTime: TimeInterval = 0
    @ObservationIgnored private var pending = 0
    @ObservationIgnored private let ciContext = CIContext()

    public override init() {
        super.init()
        arSession.delegate = self
    }

    public var coverage: Double { Double(coveredSectors.count) / Double(Self.yawSectors * 3) }

    public func startPreview() {
        let config = ARFaceTrackingConfiguration()
        config.maximumNumberOfTrackedFaces = 1
        if let best = ARFaceTrackingConfiguration.supportedVideoFormats.max(by: { $0.imageResolution.width < $1.imageResolution.width }) {
            config.videoFormat = best
        }
        arSession.run(config, options: [.resetTracking, .removeExistingAnchors])
    }

    public func startRecording(into store: KeyframeStore) {
        self.store = store
        coveredSectors = []
        lastHeadPose = nil
        isRecording = true
    }

    public func finish() async -> Int {
        isRecording = false
        await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in queue.async { c.resume() } }
        try? store?.flush()
        return store?.count ?? 0
    }

    public func pause() { arSession.pause() }

    private func handle(_ frame: ARFrame) {
        guard let face = frame.anchors.compactMap({ $0 as? ARFaceAnchor }).first, face.isTracked else {
            faceVisible = false
            return
        }
        faceVisible = true
        guard isRecording, let depthData = frame.capturedDepthData, frame.timestamp - lastTime > 0.08, pending < 3 else { return }
        // Camera to head: head stays the reference frame while it rotates.
        let cameraToHead = face.transform.inverse * frame.camera.transform
        if let last = lastHeadPose {
            let a = SIMD3(cameraToHead.columns.2.x, cameraToHead.columns.2.y, cameraToHead.columns.2.z)
            let b = SIMD3(last.columns.2.x, last.columns.2.y, last.columns.2.z)
            let moved = simd_distance(SIMD3(cameraToHead.columns.3.x, cameraToHead.columns.3.y, cameraToHead.columns.3.z),
                                      SIMD3(last.columns.3.x, last.columns.3.y, last.columns.3.z))
            guard acos(max(-1, min(1, simd_dot(a, b)))) > 0.05 || moved > 0.01 else { return }
        }
        lastHeadPose = cameraToHead
        lastTime = frame.timestamp
        markCoverage(cameraToHead)
        enqueue(frame: frame, depthData: depthData, pose: cameraToHead)
    }

    private func markCoverage(_ cameraToHead: simd_float4x4) {
        // Camera position seen from the head: yaw and pitch of the viewing direction.
        let p = simd_normalize(SIMD3(cameraToHead.columns.3.x, cameraToHead.columns.3.y, cameraToHead.columns.3.z))
        let yaw = atan2(p.x, p.z)                 // 0 = in front
        let pitch = asin(max(-1, min(1, p.y)))
        let ys = Int(((yaw + .pi / 2) / .pi * Float(Self.yawSectors)).rounded(.down))
        let ps = pitch < -0.15 ? 0 : (pitch > 0.15 ? 2 : 1)
        if (0..<Self.yawSectors).contains(ys) { coveredSectors.insert(ps * Self.yawSectors + ys) }
    }

    private func enqueue(frame: ARFrame, depthData: AVDepthData, pose: simd_float4x4) {
        guard let store else { return }
        let converted = depthData.depthDataType == kCVPixelFormatType_DepthFloat32
            ? depthData : depthData.converting(toDepthDataType: kCVPixelFormatType_DepthFloat32)
        let map = converted.depthDataMap
        CVPixelBufferLockBaseAddress(map, .readOnly)
        let w = CVPixelBufferGetWidth(map), h = CVPixelBufferGetHeight(map), row = CVPixelBufferGetBytesPerRow(map)
        var depth = [Float](repeating: 0, count: w * h)
        if let base = CVPixelBufferGetBaseAddress(map) {
            for y in 0..<h {
                let src = base.advanced(by: y * row).assumingMemoryBound(to: Float32.self)
                for x in 0..<w { depth[y * w + x] = src[x].isFinite ? src[x] : 0 }
            }
        }
        CVPixelBufferUnlockBaseAddress(map, .readOnly)
        let K = frame.camera.intrinsics, res = frame.camera.imageResolution
        let intr = Intrinsics(fx: K[0][0], fy: K[1][1], cx: K[2][0], cy: K[2][1])
            .scaled(from: SIMD2(Float(res.width), Float(res.height)), to: SIMD2(Float(w), Float(h)))
        let image = CIImage(cvPixelBuffer: frame.capturedImage)
        let ctx = ciContext
        let timestamp = frame.timestamp
        pending += 1
        queue.async { [weak self] in
            let scale = 960 / image.extent.width
            let small = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
            var jpeg: Data?
            var size = SIMD2<Int>(0, 0)
            if let cg = ctx.createCGImage(small, from: small.extent) {
                jpeg = ImageDecoding.jpeg(cg, quality: 0.85)
                size = SIMD2(cg.width, cg.height)
            }
            try? store.append(depth: depth, width: w, height: h, confidence: nil, jpeg: jpeg, imageSize: size,
                              intrinsics: intr, pose: pose, timestamp: timestamp)
            let n = store.count
            DispatchQueue.main.async {
                self?.pending -= 1
                self?.keyframeCount = n
            }
        }
    }
}

extension TrueDepthCaptureSession: ARSessionDelegate {
    public nonisolated func session(_ session: ARSession, didUpdate frame: ARFrame) {
        guard Thread.isMainThread else { return } // delegateQueue is nil: ARKit calls on main
        MainActor.assumeIsolated { handle(frame) }
    }
}

/// Front camera preview with the face mesh as a guide.
public struct TrueDepthARView: UIViewRepresentable {
    let session: TrueDepthCaptureSession
    public init(session: TrueDepthCaptureSession) { self.session = session }

    public func makeUIView(context: Context) -> ARSCNView {
        let v = ARSCNView(frame: .zero)
        v.session = session.arSession
        v.delegate = context.coordinator
        v.scene = SCNScene()
        return v
    }

    public func updateUIView(_ uiView: ARSCNView, context: Context) {}
    public func makeCoordinator() -> Coordinator { Coordinator() }

    public final class Coordinator: NSObject, ARSCNViewDelegate {
        public func renderer(_ renderer: SCNSceneRenderer, nodeFor anchor: ARAnchor) -> SCNNode? {
            guard anchor is ARFaceAnchor, let device = (renderer as? ARSCNView)?.device,
                  let geo = ARSCNFaceGeometry(device: device) else { return nil }
            geo.firstMaterial?.fillMode = .lines
            geo.firstMaterial?.lightingModel = .constant
            geo.firstMaterial?.diffuse.contents = UIColor.systemTeal.withAlphaComponent(0.6)
            return SCNNode(geometry: geo)
        }

        public func renderer(_ renderer: SCNSceneRenderer, didUpdate node: SCNNode, for anchor: ARAnchor) {
            guard let face = anchor as? ARFaceAnchor, let geo = node.geometry as? ARSCNFaceGeometry else { return }
            geo.update(from: face.geometry)
        }
    }
}
#endif
