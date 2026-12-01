import XCTest
import simd
@testable import ScanCore

final class TextureTests: XCTestCase {
    func testAtlasProducesValidUVsAndImage() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = KeyframeStore(directory: dir)
        try SyntheticScene.writeKeyframes(to: store, count: 16)
        var preset = ProcessingPreset.preset(.medium, for: .lidar)
        preset.voxelSize = 0.02
        let start = Date()
        let mesh = try ScanProcessor.process(store: store, mode: .lidar, preset: preset, settings: nil) { _ in }
        print("textured in", Date().timeIntervalSince(start), "s,", mesh.triangleCount, "triangles")
        XCTAssertTrue(mesh.hasTexture)
        XCTAssertEqual(mesh.uvs.count, mesh.vertexCount)
        XCTAssertTrue(mesh.uvs.allSatisfy { $0.x >= 0 && $0.x <= 1 && $0.y >= 0 && $0.y <= 1 })
        let size = try XCTUnwrap(mesh.texture.flatMap { ImageDecoding.size($0.jpeg) })
        XCTAssertEqual(size.x, 2048)
        XCTAssertLessThanOrEqual(size.y, 2048)
        // Round trip through the mesh file keeps UVs.
        let back = try ScanMesh(data: mesh.encoded())
        XCTAssertEqual(back.uvs.count, mesh.uvs.count)
        // GLB carries the texture.
        let glb = try SceneExporters.glb(mesh)
        XCTAssertNotNil(glb.range(of: Data("TEXCOORD_0".utf8)))
        XCTAssertNotNil(glb.range(of: Data("mimeType".utf8)))
        if let out = ProcessInfo.processInfo.environment["SOMA_ATLAS_OUT"] { try mesh.texture?.jpeg.write(to: URL(fileURLWithPath: out)) }
    }

    func testGainsEqualiseExposure() {
        // View 1 is 20 % darker than view 0 on every seam.
        let seams = (0..<50).map { i -> (Int, Int, SIMD3<Float>, SIMD3<Float>) in
            let c = SIMD3<Float>(repeating: 0.3 + Float(i) * 0.01)
            return (0, 1, c, c * 0.8)
        }
        let g = TextureAtlas.solveGains(views: 2, seams: seams)
        let ratio = (g[1] / g[0]).x
        XCTAssertEqual(ratio, 1.25, accuracy: 0.08)
    }
}
