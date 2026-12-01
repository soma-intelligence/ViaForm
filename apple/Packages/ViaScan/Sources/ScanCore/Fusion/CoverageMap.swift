import Foundation
import simd

/// Live scan quality per 5 cm cell, 0 (never seen) to 1 (seen close and confident).
/// Thread safe: written by the capture queue, read by the renderer.
public final class CoverageMap: @unchecked Sendable {
    public let cellSize: Float
    private var cells: [SIMD3<Int32>: Float] = [:]
    private let lock = NSLock()

    public init(cellSize: Float = 0.05) { self.cellSize = cellSize }

    public var cellCount: Int { lock.withLock { cells.count } }

    /// Observation quality from distance (meters) and confidence (0...2).
    public static func quality(distance: Float, confidence: UInt8) -> Float {
        let d = max(0, min(1, (4.0 - distance) / 3.2)) // 1 at 0.8 m, 0 at 4 m
        let c: Float = confidence >= 2 ? 1 : (confidence == 1 ? 0.6 : 0.25)
        return d * c
    }

    public func observe(_ points: [(SIMD3<Float>, Float)]) {
        lock.withLock {
            for (p, q) in points {
                let key = SIMD3<Int32>((p / cellSize).rounded(.down))
                // Repeated observations raise quality slowly toward the best single view.
                let old = cells[key] ?? 0
                cells[key] = max(old, min(1, old * 0.85 + q * 0.35 + (q > old ? q - old : 0) * 0.5))
            }
        }
    }

    public func quality(at p: SIMD3<Float>) -> Float {
        let key = SIMD3<Int32>((p / cellSize).rounded(.down))
        return lock.withLock { cells[key] ?? 0 }
    }

    /// Mean quality over observed cells and the fraction of good cells.
    public func summary() -> (mean: Float, good: Float) {
        lock.withLock {
            guard !cells.isEmpty else { return (0, 0) }
            let total = cells.values.reduce(0, +)
            let good = cells.values.filter { $0 > 0.6 }.count
            return (total / Float(cells.count), Float(good) / Float(cells.count))
        }
    }

    public func reset() { lock.withLock { cells.removeAll() } }

    /// Heatmap color: red (poor) to yellow to green (good).
    public static func color(_ q: Float) -> SIMD3<Float> {
        let t = max(0, min(1, q))
        return t < 0.5 ? SIMD3(1, t * 2, 0.1) : SIMD3(1 - (t - 0.5) * 2, 1, 0.2)
    }
}
