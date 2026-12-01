import XCTest
import simd
@testable import ScanCore

/// The research based steps of the pipeline: depth preprocessing, SDF pose refinement,
/// best view colouring and statistical outlier removal.
final class ResearchTests: XCTestCase {
    func testFlyingPixelsAtDepthEdgeAreRejected() {
        let w = 64, h = 48
        var depth = [Float](repeating: 0, count: w * h)
        for v in 0..<h {
            for u in 0..<w {
                // Foreground plane at 1 m on the left, background at 2 m on the right,
                // and one column of mixed pixels in between.
                depth[v * w + u] = u < 30 ? 1.0 : (u == 30 ? 1.5 : 2.0)
            }
        }
        let K = Intrinsics(fx: 50, fy: 50, cx: 32, cy: 24)
        let p = DepthPreprocessor.Parameters(minDepth: 0.2, maxDepth: 5, minConfidence: 0)
        let wts = DepthPreprocessor.weights(depth: depth, confidence: [], width: w, height: h, intrinsics: K, parameters: p)
        for v in 1..<(h - 1) {
            XCTAssertEqual(wts[v * w + 30], 0, "mixed pixel kept at row \(v)")
            XCTAssertEqual(wts[v * w + 29], 0, "foreground edge pixel kept")
            XCTAssertGreaterThan(wts[v * w + 10], 0)
            XCTAssertGreaterThan(wts[v * w + 50], 0)
        }
        // Inverse variance: the far plane weighs less than the near one.
        XCTAssertLessThan(wts[20 * w + 50], wts[20 * w + 10])
    }

    func testPoseRefinementRemovesDrift() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = KeyframeStore(directory: dir)
        try SyntheticScene.writeKeyframes(to: store, count: 24)
        let infos = store.allInfos
        let volume = TSDFVolume(voxelSize: 0.01, truncation: 0.04)
        let filter = TSDFVolume.Filter(minConfidence: 0, minDepth: 0.2, maxDepth: 5, pixelStep: 1)
        let params = DepthPreprocessor.Parameters(minDepth: 0.2, maxDepth: 5, minConfidence: 0)
        for info in infos.dropLast() {
            let kf = try store.load(info)
            volume.integrate(kf, filter: filter, weights: DepthPreprocessor.weights(kf, parameters: params))
        }
        let kf = try store.load(infos.last!)
        let truth = kf.info.cameraToWorld
        let drift = PoseRefiner.exp(omega: SIMD3(0.006, -0.012, 0.009), translation: SIMD3(0.015, -0.01, 0.012))
        let start = drift * truth
        let points = PoseRefiner.points(kf, weights: DepthPreprocessor.weights(kf, parameters: params), step: 3)
        let result = PoseRefiner.refine(volume, points: points, initial: start)
        XCTAssertTrue(result.accepted)
        func translationError(_ m: simd_float4x4) -> Float {
            simd_distance(SIMD3(m.columns.3.x, m.columns.3.y, m.columns.3.z), SIMD3(truth.columns.3.x, truth.columns.3.y, truth.columns.3.z))
        }
        XCTAssertGreaterThan(translationError(start), 0.02)
        XCTAssertLessThan(translationError(result.pose), 0.005, "residual drift \(translationError(result.pose))")
        XCTAssertLessThan(result.residualAfter, result.residualBefore)
    }

    func testStatisticalOutlierRemoval() {
        var cloud = PointCloud()
        for y in 0..<60 { for x in 0..<60 { cloud.positions.append(SIMD3(Float(x) * 0.01, 0, Float(y) * 0.01)) } }
        let planeCount = cloud.count
        var rng = SystemRandomNumberGenerator()
        for _ in 0..<40 {
            cloud.positions.append(SIMD3(Float.random(in: 0...0.6, using: &rng), Float.random(in: 0.08...0.3, using: &rng),
                                         Float.random(in: 0...0.6, using: &rng)))
        }
        let clean = cloud.removingStatisticalOutliers(k: 8, stdRatio: 2, cellSize: 0.03)
        let kept = clean.positions.filter { abs($0.y) < 1e-6 }.count
        let noise = clean.count - kept
        XCTAssertGreaterThan(Float(kept) / Float(planeCount), 0.95)
        XCTAssertLessThan(noise, 4, "outliers left: \(noise)")
    }

    func testPointCloudModeOutputsCleanSurfacePoints() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = KeyframeStore(directory: dir)
        try SyntheticScene.writeKeyframes(to: store, count: 24)
        let cloud = try ScanProcessor.processPointCloud(store: store, preset: .preset(.medium, for: .pointCloud), settings: nil) { _ in }
        XCTAssertGreaterThan(cloud.count, 5000)
        XCTAssertTrue(cloud.hasNormals)
        XCTAssertEqual(cloud.colors.count, cloud.count)
        XCTAssertEqual(cloud.bounds.max.y, 0.6, accuracy: 0.03)
    }
}
