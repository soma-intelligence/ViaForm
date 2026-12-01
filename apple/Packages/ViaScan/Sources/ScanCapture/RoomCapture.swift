#if os(iOS)
import SwiftUI
import RoomPlan
import simd
import ScanCore

/// RoomPlan capture: walls, doors, windows, openings and furniture.
@MainActor
@Observable
public final class RoomCaptureController: NSObject, RoomCaptureViewDelegate, RoomCaptureSessionDelegate {
    public private(set) var isRunning = false
    public private(set) var instruction: String?
    public private(set) var result: CapturedRoom?
    public private(set) var error: String?
    public private(set) var wallCount = 0

    @ObservationIgnored public private(set) lazy var captureView: RoomCaptureView = {
        let v = RoomCaptureView(frame: .zero)
        v.delegate = self
        v.captureSession.delegate = self
        return v
    }()

    public override init() { super.init() }

    public func start() {
        result = nil
        error = nil
        var config = RoomCaptureSession.Configuration()
        config.isCoachingEnabled = true
        captureView.captureSession.run(configuration: config)
        isRunning = true
    }

    public func stop() {
        captureView.captureSession.stop()
        isRunning = false
    }

    /// Waits for RoomPlan to finish processing after `stop()`.
    public func waitForResult() async -> CapturedRoom? {
        for _ in 0..<200 {
            if result != nil || error != nil { break }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return result
    }

    // NSCoding is required by RoomCaptureViewDelegate; the controller is never archived.
    public required init?(coder: NSCoder) { super.init() }
    public nonisolated func encode(with coder: NSCoder) {}

    public nonisolated func captureView(shouldPresent roomDataForProcessing: CapturedRoomData, error: Error?) -> Bool { true }

    public nonisolated func captureView(didPresent processedResult: CapturedRoom, error: Error?) {
        let message = error?.localizedDescription
        Task { @MainActor in
            self.result = processedResult
            self.error = message
        }
    }

    public nonisolated func captureSession(_ session: RoomCaptureSession, didUpdate room: CapturedRoom) {
        let walls = room.walls.count
        Task { @MainActor in self.wallCount = walls }
    }

    public nonisolated func captureSession(_ session: RoomCaptureSession, didProvide instruction: RoomCaptureSession.Instruction) {
        let text: String? = switch instruction {
        case .moveCloseToWall: "Move closer to the wall"
        case .moveAwayFromWall: "Move away from the wall"
        case .slowDown: "Slow down"
        case .turnOnLight: "Turn on more light"
        case .lowTexture: "Low texture, aim at more detail"
        case .normal: nil
        @unknown default: nil
        }
        Task { @MainActor in self.instruction = text }
    }

    /// Saves USDZ, JSON and the floor plan for a finished room.
    public static func save(_ room: CapturedRoom, usdz: URL, json: URL) throws -> FloorPlan {
        try room.export(to: usdz, exportOptions: .parametric)
        let encoder = JSONEncoder()
        try encoder.encode(room).write(to: json, options: .atomic)
        return floorPlan(room)
    }

    public static func floorPlan(_ room: CapturedRoom) -> FloorPlan {
        func flat(_ p: SIMD3<Float>) -> SIMD2<Float> { SIMD2(p.x, -p.z) }
        func segment(_ s: CapturedRoom.Surface, _ kind: FloorPlan.Kind) -> FloorPlan.Segment {
            let t = s.transform
            let c = SIMD3(t.columns.3.x, t.columns.3.y, t.columns.3.z)
            let axis = simd_normalize(SIMD3(t.columns.0.x, t.columns.0.y, t.columns.0.z))
            let half = axis * s.dimensions.x / 2
            return FloorPlan.Segment(a: flat(c - half), b: flat(c + half), kind: kind, thickness: max(0.08, s.dimensions.z))
        }
        var segs = room.walls.map { segment($0, .wall) }
        segs += room.doors.map { segment($0, .door) }
        segs += room.windows.map { segment($0, .window) }
        segs += room.openings.map { segment($0, .opening) }
        let items = room.objects.map { o -> FloorPlan.Item in
            let t = o.transform
            let angle = atan2(t.columns.0.z, t.columns.0.x)
            return FloorPlan.Item(label: String(describing: o.category), center: flat(SIMD3(t.columns.3.x, t.columns.3.y, t.columns.3.z)),
                                  size: SIMD2(o.dimensions.x, o.dimensions.z), angle: -angle)
        }
        let floors = room.floors.map { f in
            f.polygonCorners.map { corner -> SIMD2<Float> in
                let w = f.transform * SIMD4(corner, 1)
                return flat(SIMD3(w.x, w.y, w.z))
            }
        }
        return FloorPlan(segments: segs, items: items, floors: floors, source: "RoomPlan")
    }
}

public struct RoomCaptureContainer: UIViewRepresentable {
    let controller: RoomCaptureController
    public init(controller: RoomCaptureController) { self.controller = controller }
    public func makeUIView(context: Context) -> RoomCaptureView { controller.captureView }
    public func updateUIView(_ uiView: RoomCaptureView, context: Context) {}
}
#endif
