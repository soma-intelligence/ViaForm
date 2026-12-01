import XCTest
import simd
@testable import ScanCore

final class GeometryTests: XCTestCase {
    /// Unit cube centered at the origin, outward facing triangles.
    static func cube(size: Float = 1) -> ScanMesh {
        let h = size / 2
        let p: [SIMD3<Float>] = [SIMD3(-h, -h, -h), SIMD3(h, -h, -h), SIMD3(h, h, -h), SIMD3(-h, h, -h),
                                 SIMD3(-h, -h, h), SIMD3(h, -h, h), SIMD3(h, h, h), SIMD3(-h, h, h)]
        let idx: [UInt32] = [0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4,
                             2, 3, 7, 2, 7, 6, 1, 2, 6, 1, 6, 5, 0, 4, 7, 0, 7, 3]
        var m = ScanMesh(positions: p, indices: idx)
        m.computeNormals()
        return m
    }

    func testCubeVolumeAndArea() {
        let m = Self.cube(size: 2)
        XCTAssertEqual(m.signedVolume, 8, accuracy: 1e-4)
        XCTAssertEqual(m.surfaceArea, 24, accuracy: 1e-4)
        XCTAssertEqual(m.closedness, 1, accuracy: 1e-6)
        let (v, exact) = m.estimatedVolume()
        XCTAssertTrue(exact)
        XCTAssertEqual(v, 8, accuracy: 1e-4)
    }

    func testVoxelVolumeOfCubeIsClose() {
        let v = VoxelVolume.estimate(Self.cube(size: 1), maxCells: 64)
        XCTAssertEqual(v, 1, accuracy: 0.1)
    }

    func testBoundsAndCrop() {
        let m = Self.cube(size: 1)
        XCTAssertEqual(m.bounds.size, SIMD3(repeating: 1))
        let cropped = m.cropped(to: BoundingBox(min: SIMD3(-1, -1, -1), max: SIMD3(1, 0, 1)))
        XCTAssertEqual(cropped.triangleCount, 2, "only the bottom face lies below y = 0")
        XCTAssertEqual(m.cropped(to: BoundingBox(min: SIMD3(repeating: -1), max: SIMD3(repeating: 1))).triangleCount, 12)
    }

    func testEncodingRoundTrip() throws {
        var m = Self.cube()
        m.colors = Array(repeating: SIMD3(0.2, 0.4, 0.6), count: m.vertexCount)
        let back = try ScanMesh(data: m.encoded())
        XCTAssertEqual(back.positions, m.positions)
        XCTAssertEqual(back.indices, m.indices)
        XCTAssertEqual(back.colors, m.colors)
    }

    func testFloatersRemoved() {
        var m = Self.cube(size: 1)
        let base = UInt32(m.vertexCount)
        m.positions += [SIMD3(5, 0, 0), SIMD3(5.01, 0, 0), SIMD3(5, 0.01, 0)]
        m.normals += Array(repeating: SIMD3(0, 0, 1), count: 3)
        m.indices += [base, base + 1, base + 2]
        XCTAssertEqual(m.components().count, 2)
        XCTAssertEqual(m.removingFloaters(minFraction: 0.5).triangleCount, 12)
    }

    func testSliceOfCube() {
        let segs = Self.cube(size: 1).slice(atHeight: 0)
        let total = segs.reduce(Float(0)) { $0 + simd_distance($1.0, $1.1) }
        XCTAssertEqual(total, 4, accuracy: 1e-4)
    }
}

final class FusionTests: XCTestCase {
    static func lookAt(eye: SIMD3<Float>, target: SIMD3<Float> = .zero) -> simd_float4x4 {
        let f = simd_normalize(target - eye)
        let x = simd_normalize(simd_cross(f, SIMD3(0, 1, 0)))
        let y = simd_cross(x, f)
        return simd_float4x4(SIMD4(x, 0), SIMD4(y, 0), SIMD4(-f, 0), SIMD4(eye, 1))
    }

    /// Depth map of a sphere of radius r at the origin.
    static func sphereKeyframe(eye: SIMD3<Float>, radius r: Float, index: Int) -> Keyframe {
        let w = 96, h = 72
        let K = Intrinsics(fx: 80, fy: 80, cx: Float(w) / 2, cy: Float(h) / 2)
        let pose = lookAt(eye: eye)
        let rot = simd_float3x3(SIMD3(pose.columns.0.x, pose.columns.0.y, pose.columns.0.z),
                                SIMD3(pose.columns.1.x, pose.columns.1.y, pose.columns.1.z),
                                SIMD3(pose.columns.2.x, pose.columns.2.y, pose.columns.2.z))
        var depth = [Float](repeating: 0, count: w * h)
        for v in 0..<h {
            for u in 0..<w {
                let dc = K.unproject(u: Float(u) + 0.5, v: Float(v) + 0.5, depth: 1)
                let dw = rot * dc
                // |eye + s*dw|² = r²
                let a = simd_dot(dw, dw), b = 2 * simd_dot(eye, dw), c = simd_dot(eye, eye) - r * r
                let disc = b * b - 4 * a * c
                if disc > 0 {
                    let s = (-b - sqrt(disc)) / (2 * a)
                    if s > 0 { depth[v * w + u] = s }
                }
            }
        }
        let info = KeyframeInfo(index: index, timestamp: 0, depthWidth: w, depthHeight: h, intrinsics: K,
                                pose: KeyframeInfo.encode(pose), hasConfidence: false, imageWidth: 0, imageHeight: 0)
        return Keyframe(info: info, depth: depth, confidence: [], rgba: [])
    }

    func testSphereFusion() {
        let r: Float = 0.3
        let volume = TSDFVolume(voxelSize: 0.01, truncation: 0.04)
        var filter = TSDFVolume.Filter(minConfidence: 0, pixelStep: 1)
        filter.maxDepth = 3
        var i = 0
        for elevation: Float in [-0.6, 0, 0.6] {
            for k in 0..<12 {
                let a = Float(k) / 12 * 2 * .pi
                let eye = SIMD3(cos(a) * cos(elevation), sin(elevation), sin(a) * cos(elevation)) * 1.0
                volume.integrate(Self.sphereKeyframe(eye: eye, radius: r, index: i), filter: filter)
                i += 1
            }
        }
        let mesh = SurfaceNets.mesh(volume)
        XCTAssertGreaterThan(mesh.triangleCount, 1000)
        let errors = mesh.positions.map { abs(simd_length($0) - r) }
        let mean = errors.reduce(0, +) / Float(errors.count)
        XCTAssertLessThan(mean, 0.01, "mean radial error \(mean)")
        // Outward orientation: normals point away from the center on average.
        let outward = zip(mesh.positions, mesh.normals).map { simd_dot(simd_normalize($0), $1) }.reduce(0, +) / Float(mesh.vertexCount)
        XCTAssertGreaterThan(outward, 0.8)
        // Volume is close to the analytic value when nearly closed.
        let (vol, _) = mesh.estimatedVolume()
        XCTAssertEqual(vol, 4 / 3 * .pi * r * r * r, accuracy: 0.02)
    }

    func testKeyframeStoreRoundTrip() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let store = KeyframeStore(directory: dir)
        let kf = Self.sphereKeyframe(eye: SIMD3(0, 0, 1), radius: 0.3, index: 0)
        try store.append(depth: kf.depth, width: kf.info.depthWidth, height: kf.info.depthHeight, confidence: nil, jpeg: nil,
                         imageSize: .zero, intrinsics: kf.info.intrinsics, pose: kf.info.cameraToWorld, timestamp: 1)
        try store.flush()
        let reopened = KeyframeStore(directory: dir)
        XCTAssertEqual(reopened.count, 1)
        let back = try reopened.load(reopened.allInfos[0])
        for (a, b) in zip(back.depth, kf.depth) { XCTAssertEqual(a, b, accuracy: 0.0001) }
    }
}

final class ExportTests: XCTestCase {
    func testFormats() throws {
        var m = GeometryTests.cube()
        m.colors = Array(repeating: SIMD3(1, 0, 0), count: m.vertexCount)
        let stl = MeshExporters.stl(m)
        XCTAssertEqual(stl.count, 84 + 12 * 50)
        let ply = MeshExporters.ply(m)
        XCTAssertTrue(String(decoding: ply.prefix(600), as: UTF8.self).contains("element face 12"))
        let obj = String(decoding: MeshExporters.obj(m), as: UTF8.self)
        XCTAssertEqual(obj.components(separatedBy: "\nf ").count - 1, 12)
        let glb = try SceneExporters.glb(m)
        XCTAssertEqual(glb.prefix(4), Data("glTF".utf8))
        XCTAssertEqual(glb.count % 4, 0)
        let gltf = try SceneExporters.gltf(m)
        XCTAssertNotNil(try JSONSerialization.jsonObject(with: gltf))
        let dae = String(decoding: SceneExporters.dae(m), as: UTF8.self)
        XCTAssertTrue(dae.contains("<triangles count=\"12\""))
        let cadSTL = MeshExporters.stl(m, options: .cad)
        XCTAssertEqual(cadSTL.count, stl.count)
    }

    func testFloorPlanSVG() {
        let plan = FloorPlan(segments: [.init(a: .zero, b: SIMD2(4, 0), kind: .wall)],
                             floors: [[.zero, SIMD2(4, 0), SIMD2(4, 3), SIMD2(0, 3)]], source: "test")
        XCTAssertEqual(plan.floorArea, 12, accuracy: 1e-5)
        let svg = String(decoding: SceneExporters.svg(plan), as: UTF8.self)
        XCTAssertTrue(svg.contains("Floor area 12.00 m²"))
    }
}

extension simd_float4x4 {
    init(translation t: SIMD3<Float>) {
        self = matrix_identity_float4x4
        columns.3 = SIMD4(t, 1)
    }
}

final class PipelineTests: XCTestCase {
    func testSyntheticScenePipeline() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let store = KeyframeStore(directory: dir)
        try SyntheticScene.writeKeyframes(to: store, count: 24)
        let preset = ProcessingPreset.preset(.medium, for: .lidar)
        let estimate = ScanProcessor.estimateSeconds(infos: store.allInfos, mode: .lidar, preset: preset, settings: nil)
        XCTAssertGreaterThan(estimate, 0)
        let mesh = try ScanProcessor.process(store: store, mode: .lidar, preset: preset, settings: nil) { _ in }
        XCTAssertGreaterThan(mesh.triangleCount, 5000)
        XCTAssertTrue(mesh.hasColors)
        let b = mesh.bounds
        XCTAssertEqual(b.max.y, 0.6, accuracy: 0.04, "sphere top at 0.6 m")
        XCTAssertEqual(b.min.y, 0, accuracy: 0.04, "floor at 0 m")
        let plan = FloorPlan.fromMesh(mesh, sliceHeight: 0.15)
        XCTAssertFalse(plan.segments.isEmpty)
    }
}
