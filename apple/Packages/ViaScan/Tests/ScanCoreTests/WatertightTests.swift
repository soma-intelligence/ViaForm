import XCTest
import simd
@testable import ScanCore

final class WatertightTests: XCTestCase {
    /// A 10 cm cube scanned without its bottom face (it rested on a table), plus a stray piece.
    func openCube() -> ScanMesh {
        var m = ScanMesh()
        let n = 20
        func quad(_ o: SIMD3<Float>, _ u: SIMD3<Float>, _ v: SIMD3<Float>) {
            let base = UInt32(m.positions.count)
            for j in 0...n { for i in 0...n { m.positions.append(o + u * (Float(i) / Float(n)) + v * (Float(j) / Float(n))) } }
            for j in 0..<n { for i in 0..<n {
                let a = base + UInt32(j * (n + 1) + i)
                m.indices += [a, a + 1, a + UInt32(n + 2), a, a + UInt32(n + 2), a + UInt32(n + 1)]
            } }
        }
        let s: Float = 0.1
        quad(SIMD3(0, s, 0), SIMD3(s, 0, 0), SIMD3(0, 0, s))      // top
        quad(SIMD3(0, 0, 0), SIMD3(s, 0, 0), SIMD3(0, s, 0))      // sides
        quad(SIMD3(0, 0, s), SIMD3(s, 0, 0), SIMD3(0, s, 0))
        quad(SIMD3(0, 0, 0), SIMD3(0, 0, s), SIMD3(0, s, 0))
        quad(SIMD3(s, 0, 0), SIMD3(0, 0, s), SIMD3(0, s, 0))
        quad(SIMD3(0.3, 0.3, 0.3), SIMD3(0.005, 0, 0), SIMD3(0, 0.005, 0)) // floater
        m.computeNormals()
        return m
    }

    func testOpenScanBecomesClosedSolid() throws {
        var o = Watertight.Options()
        o.resolution = 120
        let (solid, report) = try Watertight.solidify(openCube(), options: o)
        XCTAssertGreaterThan(report.closedness, 0.999)
        XCTAssertGreaterThan(solid.signedVolume, 0)
        XCTAssertEqual(report.volume, 0.001, accuracy: 0.00015) // 1 litre
        XCTAssertLessThan(solid.bounds.max.x, 0.12) // the floater is gone
    }
}
