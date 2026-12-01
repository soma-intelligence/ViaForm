import XCTest
import simd
@testable import ScanCore

final class ParametricTests: XCTestCase {
    /// A 40 × 30 cm table top, a cylinder (r 5 cm, h 20 cm) and a sphere (r 8 cm), with noise.
    func syntheticScene() -> ([SIMD3<Float>], [SIMD3<Float>]) {
        var p: [SIMD3<Float>] = [], n: [SIMD3<Float>] = []
        var rng = SystemRandomNumberGenerator()
        func noise() -> Float { Float.random(in: -0.0008...0.0008, using: &rng) }
        for _ in 0..<12000 {
            p.append(SIMD3(Float.random(in: -0.2...0.2), 0.7 + noise(), Float.random(in: -0.15...0.15))); n.append(SIMD3(0, 1, 0))
        }
        for _ in 0..<8000 {
            let a = Float.random(in: 0..<(2 * .pi)), h = Float.random(in: 0...0.2)
            let d = SIMD3(cos(a), 0, sin(a))
            p.append(SIMD3(0.5, 0.7, 0) + d * (0.05 + noise()) + SIMD3(0, h, 0)); n.append(d)
        }
        for _ in 0..<8000 {
            let v = simd_normalize(SIMD3(Float.random(in: -1...1), Float.random(in: -1...1), Float.random(in: -1...1)))
            p.append(SIMD3(-0.5, 0.9, 0.1) + v * (0.08 + noise())); n.append(v)
        }
        return (p, n)
    }

    func testFindsPlaneCylinderAndSphere() throws {
        let (p, n) = syntheticScene()
        let model = try PrimitiveFitter.fit(points: p, normals: n)
        let plane = try XCTUnwrap(model.primitives.first { $0.kind == .plane })
        XCTAssertEqual(abs(plane.axis.y), 1, accuracy: 0.01)
        let rect = try XCTUnwrap(plane.rectangle)
        XCTAssertEqual(max(rect.x, rect.y), 0.4, accuracy: 0.02)
        XCTAssertEqual(min(rect.x, rect.y), 0.3, accuracy: 0.02)
        let cyl = try XCTUnwrap(model.primitives.first { $0.kind == .cylinder })
        XCTAssertEqual(cyl.radius, 0.05, accuracy: 0.002)
        XCTAssertEqual(cyl.height, 0.2, accuracy: 0.01)
        XCTAssertEqual(abs(cyl.axis.y), 1, accuracy: 0.02)
        let sph = try XCTUnwrap(model.primitives.first { $0.kind == .sphere })
        XCTAssertEqual(sph.radius, 0.08, accuracy: 0.002)
        XCTAssertGreaterThan(model.coverage, 0.9)

        let scad = String(decoding: ParametricExporters.openSCAD(model), as: UTF8.self)
        XCTAssertTrue(scad.contains("cylinder(d = cyl"))
        let py = String(decoding: ParametricExporters.fusionScript(model), as: UTF8.self)
        XCTAssertTrue(py.contains("def run(context):"))
        XCTAssertFalse(py.contains("\t"))
        let mesh = ParametricExporters.mesh(model)
        XCTAssertGreaterThan(mesh.triangleCount, 100)
        if let out = ProcessInfo.processInfo.environment["SOMA_PARAM_OUT"] {
            try py.write(toFile: out + ".py", atomically: true, encoding: .utf8)
            try scad.write(toFile: out + ".scad", atomically: true, encoding: .utf8)
        }
    }
}
