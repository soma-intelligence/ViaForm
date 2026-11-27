import Foundation
import simd

/// Axis aligned box in meters.
public struct BoundingBox: Codable, Hashable, Sendable {
    public var min: SIMD3<Float>
    public var max: SIMD3<Float>

    public init(min: SIMD3<Float>, max: SIMD3<Float>) {
        self.min = min
        self.max = max
    }

    public static let empty = BoundingBox(min: SIMD3(repeating: .greatestFiniteMagnitude),
                                          max: SIMD3(repeating: -.greatestFiniteMagnitude))

    public init<S: Sequence>(points: S) where S.Element == SIMD3<Float> {
        var box = BoundingBox.empty
        for p in points { box.extend(p) }
        self = box
    }

    public var isEmpty: Bool { any(min .> max) }
    public var size: SIMD3<Float> { isEmpty ? .zero : max - min }
    public var center: SIMD3<Float> { (min + max) * 0.5 }
    public var volume: Float { let s = size; return s.x * s.y * s.z }
    public var diagonal: Float { simd_length(size) }

    public mutating func extend(_ p: SIMD3<Float>) {
        min = simd_min(min, p)
        max = simd_max(max, p)
    }

    public func contains(_ p: SIMD3<Float>) -> Bool {
        all(p .>= min) && all(p .<= max)
    }

    public func union(_ other: BoundingBox) -> BoundingBox {
        BoundingBox(min: simd_min(min, other.min), max: simd_max(max, other.max))
    }

    /// The 8 corners, used to draw the box.
    public var corners: [SIMD3<Float>] {
        [SIMD3(min.x, min.y, min.z), SIMD3(max.x, min.y, min.z), SIMD3(max.x, max.y, min.z), SIMD3(min.x, max.y, min.z),
         SIMD3(min.x, min.y, max.z), SIMD3(max.x, min.y, max.z), SIMD3(max.x, max.y, max.z), SIMD3(min.x, max.y, max.z)]
    }

    /// Corner index pairs for the 12 edges.
    public static let edges: [(Int, Int)] = [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4),
                                             (0, 4), (1, 5), (2, 6), (3, 7)]
}

public enum MetricFormat {
    /// Formats a length in meters with a unit that fits its size.
    public static func length(_ meters: Float) -> String {
        let m = abs(meters)
        if m < 0.01 { return String(format: "%.1f mm", meters * 1000) }
        if m < 1 { return String(format: "%.1f cm", meters * 100) }
        return String(format: "%.2f m", meters)
    }

    public static func area(_ squareMeters: Float) -> String {
        squareMeters < 0.01 ? String(format: "%.1f cm²", squareMeters * 10_000) : String(format: "%.2f m²", squareMeters)
    }

    public static func volume(_ cubicMeters: Float) -> String {
        if cubicMeters < 0.001 { return String(format: "%.1f cm³", cubicMeters * 1_000_000) }
        if cubicMeters < 1 { return String(format: "%.2f L", cubicMeters * 1000) }
        return String(format: "%.3f m³", cubicMeters)
    }

    public static func size(_ s: SIMD3<Float>) -> String {
        "\(length(s.x)) × \(length(s.y)) × \(length(s.z))"
    }
}
