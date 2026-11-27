import Foundation
import simd

/// The capture technique used to create a scan.
public enum ScanMode: String, Codable, CaseIterable, Sendable, Identifiable {
    case lidar
    case lidarAdvanced
    case pointCloud
    case objectCapture
    case trueDepth
    case roomPlan

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .lidar: "LiDAR"
        case .lidarAdvanced: "LiDAR Advanced"
        case .pointCloud: "Point Cloud"
        case .objectCapture: "Object"
        case .trueDepth: "TrueDepth"
        case .roomPlan: "Room"
        }
    }

    /// One word for the capture screen's mode strip.
    public var shortTitle: String {
        switch self {
        case .lidar: "LiDAR"
        case .lidarAdvanced: "LiDAR Pro"
        case .pointCloud: "Points"
        case .objectCapture: "Object"
        case .trueDepth: "Head"
        case .roomPlan: "Room"
        }
    }

    public var subtitle: String {
        switch self {
        case .lidar: "LiDAR + camera, automatic"
        case .lidarAdvanced: "Confidence, range, masking, resolution"
        case .pointCloud: "Fast colored points"
        case .objectCapture: "Photogrammetry, turn around the object"
        case .trueDepth: "High precision head scan"
        case .roomPlan: "Walls, doors, windows, floor plan"
        }
    }

    public var symbol: String {
        switch self {
        case .lidar: "cube.transparent"
        case .lidarAdvanced: "slider.horizontal.3"
        case .pointCloud: "circle.dotted"
        case .objectCapture: "camera.viewfinder"
        case .trueDepth: "face.dashed"
        case .roomPlan: "house"
        }
    }

    /// Modes whose raw data is depth keyframes fused by `ScanProcessor`.
    public var usesDepthFusion: Bool {
        switch self {
        case .lidar, .lidarAdvanced, .trueDepth: true
        default: false
        }
    }
}

public enum ScanStatus: String, Codable, Sendable {
    case capturing
    case captured
    case processing
    case ready
    case failed
}

/// What the current result file of a scan contains.
public enum ResultKind: String, Codable, Sendable {
    case none
    case mesh        // mesh_v<n>.bin (ScanMesh)
    case pointCloud  // points.ply
    case usdz        // model.usdz (Object Capture, RoomPlan)
}

/// GPS position recorded when the capture started.
public struct GeoTag: Codable, Hashable, Sendable {
    public var latitude: Double
    public var longitude: Double
    public var altitude: Double
    public var horizontalAccuracy: Double
    public var timestamp: Date

    public init(latitude: Double, longitude: Double, altitude: Double, horizontalAccuracy: Double, timestamp: Date) {
        self.latitude = latitude
        self.longitude = longitude
        self.altitude = altitude
        self.horizontalAccuracy = horizontalAccuracy
        self.timestamp = timestamp
    }

    public var formatted: String {
        String(format: "%.6f, %.6f  (±%.0f m)", latitude, longitude, horizontalAccuracy)
    }
}

public struct ScanStats: Codable, Hashable, Sendable {
    public var vertexCount: Int = 0
    public var triangleCount: Int = 0
    public var pointCount: Int = 0
    public var keyframeCount: Int = 0
    public var imageCount: Int = 0
    public var boundsMin: SIMD3<Float> = .zero
    public var boundsMax: SIMD3<Float> = .zero
    public var processingSeconds: Double = 0

    public init() {}

    public var size: SIMD3<Float> { boundsMax - boundsMin }
}

/// One scan on disk. Stored as `scan.json` in the scan folder.
public struct Scan: Codable, Identifiable, Hashable, Sendable {
    public var id: UUID
    public var name: String
    public var createdAt: Date
    public var updatedAt: Date
    public var mode: ScanMode
    public var status: ScanStatus
    public var resultKind: ResultKind
    public var geoTag: GeoTag?
    public var preset: ProcessingPreset?
    public var lidarSettings: LidarSettings?
    public var stats: ScanStats
    /// Current mesh version. Each edit writes `mesh_v<version>.bin`.
    public var meshVersion: Int
    public var hasWorldMap: Bool
    public var hasFloorPlan: Bool
    public var lastError: String?

    public init(mode: ScanMode, name: String? = nil) {
        let now = Date()
        self.id = UUID()
        self.createdAt = now
        self.updatedAt = now
        self.mode = mode
        self.name = name ?? "\(mode.title) \(Scan.nameFormatter.string(from: now))"
        self.status = .capturing
        self.resultKind = .none
        self.stats = ScanStats()
        self.meshVersion = 0
        self.hasWorldMap = false
        self.hasFloorPlan = false
    }

    static let nameFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "d MMM HH:mm"
        return f
    }()
}
