import XCTest
import simd
@testable import ScanCore

final class ViaFormExportTests: XCTestCase {
    /// A 92 x 18 x 61 mm box in metres, Y up, as a fused scan would come out (2 % too big).
    private func boardMesh() -> ScanMesh {
        var m = GeometryTests.cube(size: 1)
        m.positions = m.positions.map { $0 * SIMD3<Float>(0.0920, 0.0180, 0.0614) * 1.02 }
        return m
    }

    private func objectScan() -> Scan {
        var s = Scan(mode: .objectCapture, name: "Board")
        s.stats.imageCount = 140
        s.preset = .preset(.hd, for: .objectCapture)
        return s
    }

    func testRecordWithReferenceIsScaledAndVerified() throws {
        let mesh = boardMesh()
        let scanMM = 92.0 * 1.02
        let rec = try ViaFormScan.record(scan: objectScan(), mesh: mesh,
                                         capture: .init(deviceModel: "iPhone18,2", osVersion: "27.2", coverage: 0.91,
                                                        coachTips: ["slow_down"], processingSite: .iphone),
                                         references: [.init(source: .caliper, measuredMM: 92.0, scanMM: scanMM)])
        XCTAssertEqual(rec.record, "viaform.scan/1")
        XCTAssertEqual(rec.device.sensor, .photo)
        XCTAssertEqual(rec.capture.method, .objectCapture)
        XCTAssertEqual(rec.capture.images, 140)
        XCTAssertTrue(rec.scale.verified)
        XCTAssertEqual(rec.scale.factor, 1 / 1.02, accuracy: 1e-9)
        XCTAssertEqual(rec.references[0].afterMM, 92.0, accuracy: 1e-6)
        // Exported frame is Z up: X, depth, height.
        XCTAssertEqual(rec.object.bboxMM[0], 92.0, accuracy: 0.01)
        XCTAssertEqual(rec.object.bboxMM[1], 61.4, accuracy: 0.01)
        XCTAssertEqual(rec.object.bboxMM[2], 18.0, accuracy: 0.01)
        XCTAssertEqual(rec.object.sizeClass, .from3to15cm)
        XCTAssertEqual(rec.scale.sigmaMM, 1.0, accuracy: 1e-9)
        XCTAssertEqual(rec.scale.sigmaBasis, "reference")
    }

    func testRecordWithoutReferenceIsUnverifiedWithWiderSigma() throws {
        var scan = Scan(mode: .lidar)
        scan.stats.keyframeCount = 212
        var room = GeometryTests.cube(size: 1)
        room.positions = room.positions.map { $0 * 3 } // 3 m cube
        let rec = try ViaFormScan.record(scan: scan, mesh: room)
        XCTAssertFalse(rec.scale.verified)
        XCTAssertEqual(rec.scale.factor, 1)
        XCTAssertEqual(rec.object.sizeClass, .from60cmTo5m)
        XCTAssertEqual(rec.scale.sigmaMM, 30, accuracy: 1e-6) // 1 % of 3 m beats the 20 mm budget
        XCTAssertEqual(rec.capture.method, .lidarTSDF)
        XCTAssertEqual(rec.capture.keyframes, 212)
    }

    func testJSONMatchesSchemaKeys() throws {
        let rec = try ViaFormScan.record(scan: objectScan(), mesh: boardMesh(),
                                         references: [.init(source: .probe, measuredMM: 42.3, scanMM: 42.95)])
        let data = try ViaFormScan.encode(rec)
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(json["record"] as? String, "viaform.scan/1")
        for key in ["id", "created", "app", "device", "capture", "processing", "object", "scale", "frame", "references", "payload"] {
            XCTAssertNotNil(json[key], "missing \(key)")
        }
        let object = try XCTUnwrap(json["object"] as? [String: Any])
        XCTAssertEqual((object["bbox_mm"] as? [Double])?.count, 3)
        XCTAssertEqual(object["size_class"] as? String, "3-15cm")
        let scale = try XCTUnwrap(json["scale"] as? [String: Any])
        XCTAssertEqual(scale["unit"] as? String, "mm")
        XCTAssertNotNil(scale["sigma_mm"] as? Double)
        let ref = try XCTUnwrap((json["references"] as? [[String: Any]])?.first)
        XCTAssertEqual(ref["source"] as? String, "probe")
        XCTAssertNotNil(ref["measured_mm"]); XCTAssertNotNil(ref["scan_mm"]); XCTAssertNotNil(ref["after_mm"])
        let capture = try XCTUnwrap(json["capture"] as? [String: Any])
        XCTAssertEqual(capture["method"] as? String, "object_capture")
        let created = try XCTUnwrap(json["created"] as? String)
        XCTAssertNotNil(ISO8601DateFormatter().date(from: created))
        // Round trip.
        XCTAssertEqual(try ViaFormScan.decode(data), rec)
    }

    func testWritePackageWritesScaledMillimetrePLY() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("viascan-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let mesh = boardMesh()
        let pkg = try ViaFormScan.writePackage(scan: objectScan(), mesh: mesh, to: dir, name: "board",
                                               references: [.init(source: .caliper, measuredMM: 92.0, scanMM: 92.0 * 1.02)])
        XCTAssertEqual(pkg.lastPathComponent, "board.vfscan")
        let rec = try ViaFormScan.decode(Data(contentsOf: pkg.appendingPathComponent("scan.json")))
        XCTAssertEqual(rec.payload.mesh, "mesh.ply")

        let ply = try Data(contentsOf: pkg.appendingPathComponent("mesh.ply"))
        let headerEnd = try XCTUnwrap(ply.range(of: Data("end_header\n".utf8)))
        let header = String(decoding: ply[..<headerEnd.upperBound], as: UTF8.self)
        XCTAssertTrue(header.contains("unit millimeters"))
        XCTAssertTrue(header.contains("element vertex \(mesh.vertexCount)"))
        XCTAssertTrue(header.contains("element face \(mesh.triangleCount)"))
        // First vertex: (-46, -9, -30.7) mm Y up becomes (x, -z, y) Z up, after correction.
        let body = ply[headerEnd.upperBound...]
        let floats = (0..<3).map { i in
            body.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: i * 4, as: Float.self) }
        }
        XCTAssertEqual(floats[0], -46.0, accuracy: 0.01)
        XCTAssertEqual(floats[1], 30.7, accuracy: 0.01)
        XCTAssertEqual(floats[2], -9.0, accuracy: 0.01)
    }

    func testRejectsModesWithoutMeshAndBadReferences() {
        XCTAssertThrowsError(try ViaFormScan.record(scan: Scan(mode: .roomPlan), mesh: boardMesh())) {
            XCTAssertEqual($0 as? ViaFormScan.ExportError, .unsupportedMode(.roomPlan))
        }
        XCTAssertThrowsError(try ViaFormScan.record(scan: objectScan(), mesh: ScanMesh())) {
            XCTAssertEqual($0 as? ViaFormScan.ExportError, .emptyMesh)
        }
        XCTAssertThrowsError(try ViaFormScan.record(scan: objectScan(), mesh: boardMesh(),
                                                    references: [.init(source: .known, measuredMM: 0, scanMM: 10)])) {
            XCTAssertEqual($0 as? ViaFormScan.ExportError, .invalidReference)
        }
    }
}
