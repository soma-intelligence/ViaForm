#if os(iOS)
import SwiftUI
import RealityKit
import ScanCore

/// Guided photo capture around an object (Apple Object Capture), auto capture on.
@MainActor
@Observable
public final class ObjectCaptureController {
    public private(set) var session: ObjectCaptureSession?
    public private(set) var stateText = ""
    public private(set) var shots = 0
    public private(set) var passCompleted = false
    public private(set) var feedback: [String] = []
    public private(set) var isFinished = false
    public private(set) var errorText: String?
    @ObservationIgnored private var tasks: [Task<Void, Never>] = []

    public init() {}

    public var state: ObjectCaptureSession.CaptureState? { session?.state }

    public func start(images: URL, checkpoint: URL) {
        try? FileManager.default.createDirectory(at: images, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(at: checkpoint, withIntermediateDirectories: true)
        let s = ObjectCaptureSession()
        var config = ObjectCaptureSession.Configuration()
        config.checkpointDirectory = checkpoint
        config.isOverCaptureEnabled = true
        s.start(imagesDirectory: images, configuration: config)
        s.isAutoCaptureEnabled = true
        s.shouldPlayHaptics = true
        session = s
        isFinished = false
        passCompleted = false
        observe(s)
    }

    private func observe(_ s: ObjectCaptureSession) {
        tasks.forEach { $0.cancel() }
        tasks = [
            Task { [weak self] in
                for await state in s.stateUpdates {
                    guard let self else { return }
                    self.stateText = Self.describe(state)
                    if case .completed = state { self.isFinished = true }
                    if case .failed(let e) = state { self.errorText = e.localizedDescription }
                    // Autopilot: start detection as soon as the session is ready.
                    if case .ready = state { _ = s.startDetecting() }
                }
            },
            Task { [weak self] in
                for await n in s.numberOfShotsTakenUpdates { self?.shots = n }
            },
            Task { [weak self] in
                for await done in s.userCompletedScanPassUpdates { self?.passCompleted = done }
            },
            Task { [weak self] in
                for await fb in s.feedbackUpdates { self?.feedback = fb.map(Self.describe) }
            },
        ]
    }

    /// Main button: confirms the detected box, then starts capturing.
    public func primaryAction() {
        guard let s = session else { return }
        switch s.state {
        case .ready: _ = s.startDetecting()
        case .detecting: s.startCapturing()
        default: break
        }
    }

    public func newPass(flipped: Bool) {
        passCompleted = false
        if flipped { session?.beginNewScanPassAfterFlip() } else { session?.beginNewScanPass() }
    }

    public func finish() { session?.finish() }

    public func cancel() {
        session?.cancel()
        tasks.forEach { $0.cancel() }
        session = nil
    }

    static func describe(_ s: ObjectCaptureSession.CaptureState) -> String {
        switch s {
        case .initializing: "Starting camera"
        case .ready: "Point at the object"
        case .detecting: "Adjust the box, then start"
        case .capturing: "Walk slowly around the object"
        case .finishing: "Saving photos"
        case .completed: "Photos captured"
        case .failed(let e): "Failed: \(e.localizedDescription)"
        @unknown default: ""
        }
    }

    static func describe(_ f: ObjectCaptureSession.Feedback) -> String {
        switch f {
        case .objectTooClose: "Too close"
        case .objectTooFar: "Too far"
        case .movingTooFast: "Moving too fast"
        case .environmentLowLight: "Low light"
        case .environmentTooDark: "Too dark"
        case .outOfFieldOfView: "Object out of view"
        case .objectNotFlippable: "Object cannot be flipped"
        case .overCapturing: "Enough photos here, move on"
        case .objectNotDetected: "Object not detected"
        @unknown default: ""
        }
    }
}

public struct ObjectCaptureContainer: View {
    let controller: ObjectCaptureController
    public init(controller: ObjectCaptureController) { self.controller = controller }

    public var body: some View {
        if let session = controller.session {
            ObjectCaptureView(session: session)
        } else {
            Color.black
        }
    }
}

/// On-device photogrammetry. iOS only supports `.reduced` detail; presets tune sensitivity and masking.
public enum PhotogrammetryProcessor {
    public struct Progress: Sendable {
        public var fraction: Double
        public var stage: String
        public var remainingSeconds: Double?
    }

    public static var isSupported: Bool { PhotogrammetrySession.isSupported }

    /// Rough estimate before processing starts: about 1.2 s per image on recent iPhones.
    public static func estimateSeconds(imageCount: Int, preset: ProcessingPreset) -> Double {
        Double(imageCount) * (preset.highFeatureSensitivity ? 1.6 : 1.2) + 20
    }

    /// What the session knows beyond the model: where each photo was taken, and its point cloud.
    public struct Capture: Sendable {
        public var poses: [PhotoCalibration.RawPose] = []
        public var points = ColoredPoints(positions: [], colors: [])
    }

    @discardableResult
    public static func run(images: URL, checkpoint: URL, output: URL, preset: ProcessingPreset,
                           progress: @escaping @Sendable (Progress) -> Void) async throws -> Capture {
        var config = PhotogrammetrySession.Configuration(checkpointDirectory: checkpoint)
        config.featureSensitivity = preset.highFeatureSensitivity ? .high : .normal
        config.isObjectMaskingEnabled = preset.objectMasking
        config.sampleOrdering = .sequential
        // Keep geometry inside the box the user confirmed: no floor or background pieces.
        config.ignoreBoundingBox = false
        let session = try PhotogrammetrySession(input: images, configuration: config)
        // Poses and points come almost free with the model; the HD pipeline builds on them.
        try session.process(requests: [.modelFile(url: output, detail: .reduced), .poses, .pointCloud])
        var capture = Capture()
        for try await out in session.outputs {
            switch out {
            case .requestProgress(.modelFile, let fraction):
                progress(Progress(fraction: fraction, stage: "Reconstructing", remainingSeconds: nil))
            case .requestProgressInfo(.modelFile, let info):
                let stage: String = switch info.processingStage {
                case .preProcessing: "Preparing photos"
                case .imageAlignment: "Aligning photos"
                case .pointCloudGeneration: "Building point cloud"
                case .meshGeneration: "Building mesh"
                case .textureMapping: "Texturing"
                case .optimization: "Optimizing"
                default: "Reconstructing"
                }
                progress(Progress(fraction: -1, stage: stage, remainingSeconds: info.estimatedRemainingTime))
            case .requestComplete(_, .poses(let poses)):
                let urls = poses.urlsBySample
                capture.poses = poses.posesBySample.sorted { $0.key < $1.key }.compactMap { id, pose in
                    guard let url = urls[id], let K = pose.intrinsics else { return nil }
                    return PhotoCalibration.RawPose(url: url, transform: pose.transform.matrix, intrinsics: K)
                }
            case .requestComplete(_, .pointCloud(let cloud)):
                capture.points = ColoredPoints(positions: cloud.points.map(\.position),
                                               colors: cloud.points.map { SIMD3($0.color.x, $0.color.y, $0.color.z) })
            case .requestError(.modelFile, let error):
                throw error
            case .processingCancelled:
                throw ScanError.cancelled
            case .processingComplete:
                return capture
            default:
                break
            }
            if Task.isCancelled { session.cancel() }
        }
        return capture
    }
}
#endif
