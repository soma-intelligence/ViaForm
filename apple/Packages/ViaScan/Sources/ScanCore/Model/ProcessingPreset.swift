import Foundation

public enum ProcessingQuality: String, Codable, CaseIterable, Sendable, Identifiable {
    case fast
    case medium
    case hd
    case custom

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .fast: "Fast"
        case .medium: "Medium"
        case .hd: "HD"
        case .custom: "Custom"
        }
    }
}

/// Settings used to turn raw capture data into a result.
public struct ProcessingPreset: Codable, Hashable, Sendable {
    public var quality: ProcessingQuality
    /// TSDF voxel edge in meters.
    public var voxelSize: Float
    /// Truncation distance as a multiple of the voxel size.
    public var truncationVoxels: Float
    /// Use every n-th depth pixel during fusion.
    public var pixelStep: Int
    public var smoothingIterations: Int
    /// Fraction of vertices kept by decimation (1 = no decimation).
    public var keepRatio: Float
    public var removeFloaters: Bool
    /// Object Capture: high feature sensitivity for low texture objects.
    public var highFeatureSensitivity: Bool
    /// Object Capture: separate the object from the background.
    public var objectMasking: Bool

    public init(quality: ProcessingQuality, voxelSize: Float, truncationVoxels: Float = 4, pixelStep: Int,
                smoothingIterations: Int, keepRatio: Float, removeFloaters: Bool = true,
                highFeatureSensitivity: Bool = false, objectMasking: Bool = true) {
        self.quality = quality
        self.voxelSize = voxelSize
        self.truncationVoxels = truncationVoxels
        self.pixelStep = pixelStep
        self.smoothingIterations = smoothingIterations
        self.keepRatio = keepRatio
        self.removeFloaters = removeFloaters
        self.highFeatureSensitivity = highFeatureSensitivity
        self.objectMasking = objectMasking
    }

    public static func preset(_ quality: ProcessingQuality, for mode: ScanMode) -> ProcessingPreset {
        let head = mode == .trueDepth
        switch quality {
        case .fast:
            return ProcessingPreset(quality: .fast, voxelSize: head ? 0.003 : 0.02, pixelStep: 3,
                                    smoothingIterations: 0, keepRatio: 0.5, objectMasking: false)
        case .medium, .custom:
            return ProcessingPreset(quality: quality, voxelSize: head ? 0.002 : 0.01, pixelStep: 2,
                                    smoothingIterations: 1, keepRatio: 1, objectMasking: true)
        case .hd:
            return ProcessingPreset(quality: .hd, voxelSize: head ? 0.001 : 0.005, pixelStep: 1,
                                    smoothingIterations: 2, keepRatio: 1,
                                    highFeatureSensitivity: true, objectMasking: true)
        }
    }
}

/// Depth confidence threshold, matching ARKit `ARConfidenceLevel` raw values.
public enum DepthConfidence: Int, Codable, CaseIterable, Sendable, Identifiable {
    case low = 0
    case medium = 1
    case high = 2

    public var id: Int { rawValue }
    public var title: String {
        switch self {
        case .low: "Low"
        case .medium: "Medium"
        case .high: "High"
        }
    }
}

public enum ScanResolution: String, Codable, CaseIterable, Sendable, Identifiable {
    case auto
    case low
    case high

    public var id: String { rawValue }
    public var title: String {
        switch self {
        case .auto: "Auto"
        case .low: "Low"
        case .high: "High"
        }
    }
}

/// LiDAR capture settings. The standard LiDAR mode uses `.automatic`.
public struct LidarSettings: Codable, Hashable, Sendable {
    public var minConfidence: DepthConfidence
    /// Depth range kept, in meters. LiDAR hardware range is about 0.25 m to 5 m.
    public var minRange: Float
    public var maxRange: Float
    public var maskPeople: Bool
    public var resolution: ScanResolution

    public init(minConfidence: DepthConfidence = .medium, minRange: Float = 0.25, maxRange: Float = 4.0,
                maskPeople: Bool = false, resolution: ScanResolution = .auto) {
        self.minConfidence = minConfidence
        self.minRange = minRange
        self.maxRange = maxRange
        self.maskPeople = maskPeople
        self.resolution = resolution
    }

    public static let automatic = LidarSettings()
    public static let hardwareRange: ClosedRange<Float> = 0.25...5.0

    /// Voxel size forced by the resolution choice, or nil to keep the preset value.
    public var voxelOverride: Float? {
        switch resolution {
        case .auto: nil
        case .low: 0.02
        case .high: 0.005
        }
    }
}
