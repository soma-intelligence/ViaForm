#if os(iOS)
import Foundation
import os

/// One on-screen recommendation during a capture.
public struct CaptureTip: Equatable, Sendable {
    public enum Level: Int, Sendable, Comparable {
        case good, info, warning, stop
        public static func < (a: Level, b: Level) -> Bool { a.rawValue < b.rawValue }
    }
    public var level: Level
    public var symbol: String
    public var text: String
}

/// Live signals measured on each frame, turned into one clear tip at a time.
public struct CaptureSignals: Sendable {
    public var trackingLimited: String?
    /// Camera speed (m/s) and turn rate (rad/s), smoothed.
    public var speed: Float = 0
    public var turnRate: Float = 0
    /// Motion blur of the last frame, in stored image pixels.
    public var blur: Float = 0
    /// Median depth at the centre of the view, meters (0 when unknown).
    public var centerDepth: Float = 0
    /// Share of the centre depth samples with high LiDAR confidence.
    public var highConfidence: Float = 1
    /// Ambient light estimate in lux (ARKit), nil when unknown.
    public var ambientLux: Float?
    /// Seconds since recording started, and since coverage last improved.
    public var elapsed: Double = 0
    public var sinceCoverageGain: Double = 0
    public var coverageGood: Float = 0
    /// Distance from the starting position, meters.
    public var fromStart: Float = 0
    public var thermal: ProcessInfo.ThermalState = .nominal
    public var availableMemory: Int = .max
    public var freeDisk: Int64 = .max
    public var recording = false
    public var pointCloud = false
}

/// Rules that pick the most useful tip. Ordered by what hurts the scan most: anything that
/// would crash or lose data, then tracking, then the LiDAR's working range and surfaces,
/// then speed, then coverage habits.
public enum CaptureCoach {
    /// LiDAR depth is most accurate between about 0.3 and 2.5 m (noise grows with distance²).
    public static let bestRange: ClosedRange<Float> = 0.3...2.5

    public static func tip(_ s: CaptureSignals) -> CaptureTip? {
        if s.availableMemory < 220 << 20 {
            return CaptureTip(level: .stop, symbol: "memorychip", text: "Memory almost full. Stop now to save the scan")
        }
        if s.freeDisk < 400 << 20 {
            return CaptureTip(level: .stop, symbol: "externaldrive.badge.exclamationmark", text: "Storage almost full. Stop now to save the scan")
        }
        if s.thermal == .critical {
            return CaptureTip(level: .stop, symbol: "thermometer.high", text: "Phone too hot. Stop and let it cool")
        }
        if let t = s.trackingLimited {
            return CaptureTip(level: .warning, symbol: "exclamationmark.triangle", text: t)
        }
        if s.thermal == .serious {
            return CaptureTip(level: .warning, symbol: "thermometer.medium", text: "Phone is warm. Capture slowed down to protect it")
        }
        if s.centerDepth > 0 && s.centerDepth < 0.25 {
            return CaptureTip(level: .warning, symbol: "arrow.down.backward.and.arrow.up.forward", text: "Too close. Step back a little")
        }
        if s.blur > 4 || s.turnRate > 1.4 {
            return CaptureTip(level: .warning, symbol: "tortoise", text: "Slow down, the image is blurred")
        }
        if let lux = s.ambientLux, lux < 120 {
            return CaptureTip(level: .info, symbol: "lightbulb", text: "Low light. Turn on lights for sharper colour")
        }
        if s.centerDepth > 3.5 {
            return CaptureTip(level: .info, symbol: "arrow.up.backward.and.arrow.down.forward", text: "Move closer: LiDAR is precise under 2.5 m")
        }
        if s.centerDepth > 0 && s.highConfidence < 0.35 {
            return CaptureTip(level: .info, symbol: "sparkles", text: "Shiny, dark or glass surface. Look at it from another angle")
        }
        guard s.recording else {
            return CaptureTip(level: .good, symbol: "viewfinder", text: s.pointCloud ? "Press record and sweep slowly" : "Press record, then walk around slowly")
        }
        if s.elapsed > 6 && s.speed < 0.03 && s.turnRate < 0.08 && s.sinceCoverageGain > 4 {
            return CaptureTip(level: .info, symbol: "figure.walk", text: "Keep moving: aim at the red areas")
        }
        if s.elapsed > 45 && s.fromStart > 2 && s.coverageGood > 0.6 {
            return CaptureTip(level: .info, symbol: "arrow.triangle.capsulepath", text: "Finish where you started to close the loop")
        }
        if s.speed > 0.05 && s.speed < 0.6 && s.blur < 2.5 {
            return CaptureTip(level: .good, symbol: "checkmark.circle", text: s.centerDepth > 0 && s.centerDepth < 1.2 ? "Great, fine detail range" : "Good pace")
        }
        return nil
    }

    /// Free space on the data volume, in bytes.
    public static func freeDisk() -> Int64 {
        let url = URL(fileURLWithPath: NSHomeDirectory())
        let v = try? url.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return v?.volumeAvailableCapacityForImportantUsage ?? .max
    }

    public static func availableMemory() -> Int {
        let v = Int(os_proc_available_memory())
        return v > 0 ? v : .max
    }
}
#endif
