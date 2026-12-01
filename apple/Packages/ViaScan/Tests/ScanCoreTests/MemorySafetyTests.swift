import XCTest
import simd
@testable import ScanCore

final class MemorySafetyTests: XCTestCase {
    func testVolumeStopsAllocatingAtCap() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = KeyframeStore(directory: dir)
        try SyntheticScene.writeKeyframes(to: store, count: 4)
        let volume = TSDFVolume(voxelSize: 0.005, truncation: 0.02, maxBlocks: 50)
        for info in store.allInfos { volume.integrate(try store.load(info), filter: .init()) }
        XCTAssertEqual(volume.blockCount, 50)
        XCTAssertTrue(volume.isFull)
    }

    func testVoxelGrowsWithSurfaceToFitBudget() {
        // A 60 m² room at 5 mm would need far more than 20k blocks.
        let blocks = ScanProcessor.estimatedBlocks(area: 60, voxel: 0.005, truncationVoxels: 4)
        XCTAssertGreaterThan(blocks, 20_000)
        var voxel: Float = 0.005
        while ScanProcessor.estimatedBlocks(area: 60, voxel: voxel, truncationVoxels: 4) > 16_000 { voxel *= 1.25 }
        XCTAssertLessThan(voxel, 0.05)
    }

    func testProcessingSucceedsUnderTinyBudgetByCoarsening() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = KeyframeStore(directory: dir)
        try SyntheticScene.writeKeyframes(to: store, count: 12)
        let infos = store.allInfos
        let preset = ProcessingPreset.preset(.hd, for: .lidar)
        let (requested, filter) = ScanProcessor.filter(mode: .lidar, preset: preset, settings: nil)
        let voxel = try ScanProcessor.chooseVoxel(store: store, infos: infos, filter: filter, requested: requested,
                                                  truncation: { ScanProcessor.truncation(voxel: $0, preset: preset, mode: .lidar) },
                                                  maxBlocks: 400)
        XCTAssertGreaterThan(voxel, requested)
        let fused = try ScanProcessor.fuse(store: store, infos: infos, mode: .lidar, preset: preset, filter: filter,
                                           voxel: voxel * 1.5, maxBlocks: 400) { _ in }
        XCTAssertNotNil(fused)
    }

    func testLivePointAccumulatorIsBounded() {
        var acc = VoxelPointAccumulator(voxelSize: 0.01, maxPoints: 100)
        for i in 0..<1000 { acc.add(SIMD3(Float(i) * 0.02, 0, 0), color: .one) }
        XCTAssertEqual(acc.count, 100)
    }

    func testFusionBudgetBounds() {
        XCTAssertGreaterThan(MemoryBudget.fusionBlocks(available: 1 << 30), 10_000)
        XCTAssertEqual(MemoryBudget.fusionBlocks(available: 0), (48 << 20) / TSDFVolume.bytesPerBlock)
    }
}
