import Foundation
import simd
import ViaFormFFI

/// Stress tests of a finished part through the C bridge (`vf_stress_*`, header
/// bridge/include/viaform_stress.h): the part's mesh as flat arrays, a printed material, fixtures
/// and load cases on picked faces (or the automatic ones), solved on the engine's own thread.
/// Units: mm, N, N mm, MPa.
enum StressEngine {
    /// The material presets' names, as the engine lists them (PETG first).
    static func materials() -> [StressMaterial] {
        guard let p = vf_stress_materials() else { return [] }
        defer { sc_string_free(p) }
        let rows = (try? JSONSerialization.jsonObject(with: Data(String(cString: p).utf8)) as? [[String: Any]]) ?? []
        return rows.compactMap { r in
            guard let name = r["name"] as? String else { return nil }
            return StressMaterial(name: name, yieldXY: num(r["yield_xy"]), yieldZ: num(r["yield_z"]), source: r["source"] as? String ?? "")
        }
    }

    /// A built-in sample part ("bracket": a 40 x 16 x 6 mm lug with a 5 mm pin hole; "bar").
    static func sample(_ name: String) -> StudyMesh? {
        guard let m = vf_stress_sample(name) else { return nil }
        defer { vf_generate_mesh_free(m) }
        let out = copy(m.pointee)
        return out.triangleCount > 0 ? out : nil
    }

    /// The triangles of the face picked at `point` (connected, normals within `angle` degrees).
    static func pickFace(_ mesh: StudyMesh, at point: Vec3, angle: Double = 25) -> [Int] {
        var pt = [point.x, point.y, point.z]
        let p: UnsafeMutablePointer<CChar>? = mesh.positions.withUnsafeBufferPointer { pos in
            mesh.indices.withUnsafeBufferPointer { idx in
                pt.withUnsafeMutableBufferPointer { q in
                    vf_stress_pick_face(pos.baseAddress, UInt64(mesh.vertexCount), idx.baseAddress, UInt64(idx.count), q.baseAddress, angle)
                }
            }
        }
        guard let p else { return [] }
        defer { sc_string_free(p) }
        let obj = try? JSONSerialization.jsonObject(with: Data(String(cString: p).utf8)) as? [String: Any]
        return (obj?["ok"] as? [Any])?.compactMap { ($0 as? Int) ?? ($0 as? NSNumber)?.intValue } ?? []
    }

    static func copy(_ m: VfGenMesh) -> StudyMesh {
        var out = StudyMesh()
        let nv = Int(m.vertex_count), ni = Int(m.index_count)
        if let p = m.positions, nv > 0 { out.positions = Array(UnsafeBufferPointer(start: p, count: 3 * nv)) }
        if let i = m.indices, ni > 0 { out.indices = Array(UnsafeBufferPointer(start: i, count: ni)) }
        if let s = m.stress, nv > 0 { out.stress = Array(UnsafeBufferPointer(start: s, count: nv)) }
        return out
    }

    static func num(_ v: Any?) -> Double {
        if let d = v as? Double { return d }
        if let i = v as? Int { return Double(i) }
        if let n = v as? NSNumber { return n.doubleValue }
        return .nan
    }

    static func vec(_ v: Any?) -> Vec3 {
        let a = (v as? [Any])?.map { num($0) } ?? []
        return a.count == 3 ? Vec3(a[0], a[1], a[2]) : Vec3(repeating: .nan)
    }

    // MARK: Meshes

    /// Joins vertices that sit at the same place (scene meshes and STL files repeat them per
    /// face or per triangle), so a picked face grows over its connected triangles.
    static func welded(positions: [Float], indices: [UInt32], tolerance: Float = 1e-4) -> StudyMesh {
        var map: [SIMD3<Int64>: UInt32] = [:]
        var pos: [Float] = []
        var remap = [UInt32](repeating: 0, count: positions.count / 3)
        let q = 1 / max(tolerance, 1e-9)
        for v in 0..<(positions.count / 3) {
            let p = SIMD3(positions[3 * v], positions[3 * v + 1], positions[3 * v + 2])
            let key = SIMD3<Int64>(Int64((p.x * q).rounded()), Int64((p.y * q).rounded()), Int64((p.z * q).rounded()))
            if let i = map[key] {
                remap[v] = i
            } else {
                let i = UInt32(pos.count / 3)
                map[key] = i
                pos += [p.x, p.y, p.z]
                remap[v] = i
            }
        }
        var idx: [UInt32] = []
        idx.reserveCapacity(indices.count)
        for t in stride(from: 0, to: indices.count - 2, by: 3) {
            guard Int(indices[t]) < remap.count, Int(indices[t + 1]) < remap.count, Int(indices[t + 2]) < remap.count else { continue }
            let a = remap[Int(indices[t])], b = remap[Int(indices[t + 1])], c = remap[Int(indices[t + 2])]
            if a != b, b != c, a != c { idx += [a, b, c] }
        }
        var out = StudyMesh()
        out.positions = pos
        out.indices = idx
        return out
    }

    /// The meshes of body `name` in the design's scene, welded into one.
    static func body(_ name: String, in scene: SceneData) -> StudyMesh? {
        var pos: [Float] = [], idx: [UInt32] = []
        for m in scene.meshes where m.body == name {
            let base = UInt32(pos.count / 3)
            for p in m.positions { pos += [p.x, p.y, p.z] }
            idx += m.indices.map { $0 + base }
        }
        guard !idx.isEmpty else { return nil }
        return welded(positions: pos, indices: idx)
    }

    /// An STL file, binary or ASCII, welded.
    static func readSTL(_ url: URL) throws -> StudyMesh {
        let data = try Data(contentsOf: url)
        var pos: [Float] = []
        let binaryCount: Int? = data.count >= 84 ? data.withUnsafeBytes { Int($0.loadUnaligned(fromByteOffset: 80, as: UInt32.self)) } : nil
        if let n = binaryCount, data.count == 84 + 50 * n, n > 0 {
            pos.reserveCapacity(9 * n)
            data.withUnsafeBytes { b in
                for t in 0..<n {
                    let o = 84 + 50 * t + 12
                    for k in 0..<9 { pos.append(b.loadUnaligned(fromByteOffset: o + 4 * k, as: Float.self)) }
                }
            }
        } else {
            let text = String(decoding: data, as: UTF8.self)
            for line in text.split(whereSeparator: \.isNewline) {
                let parts = line.split(whereSeparator: { $0 == " " || $0 == "\t" })
                guard parts.count == 4, parts[0] == "vertex" else { continue }
                for k in 1...3 { pos.append(Float(parts[k]) ?? .nan) }
            }
        }
        guard pos.count >= 9, pos.allSatisfy(\.isFinite) else { throw EngineError(message: String(localized: "No triangles in \(url.lastPathComponent)")) }
        let idx = (0..<UInt32(pos.count / 3)).map { $0 }
        return welded(positions: pos, indices: idx)
    }

    /// Bounds of a mesh, world mm.
    static func bounds(_ m: StudyMesh) -> (Vec3, Vec3) {
        var lo = Vec3(repeating: .greatestFiniteMagnitude), hi = -lo
        for v in 0..<m.vertexCount {
            let p = Vec3(Double(m.positions[3 * v]), Double(m.positions[3 * v + 1]), Double(m.positions[3 * v + 2]))
            lo = simd_min(lo, p)
            hi = simd_max(hi, p)
        }
        return lo.x <= hi.x ? (lo, hi) : (.zero, .zero)
    }

    /// Area-weighted normal and centroid of triangles `tris`.
    static func faceFrame(_ m: StudyMesh, triangles tris: [Int]) -> (normal: Vec3, center: Vec3) {
        var n = Vec3.zero, c = Vec3.zero, area = 0.0
        func at(_ i: UInt32) -> Vec3 { let k = Int(i) * 3; return Vec3(Double(m.positions[k]), Double(m.positions[k + 1]), Double(m.positions[k + 2])) }
        for t in tris where 3 * t + 2 < m.indices.count {
            let a = at(m.indices[3 * t]), b = at(m.indices[3 * t + 1]), d = at(m.indices[3 * t + 2])
            let f = simd_cross(b - a, d - a)
            let w = simd_length(f) / 2
            n += f
            c += (a + b + d) / 3 * w
            area += w
        }
        let l = simd_length(n)
        return (l > 0 ? n / l : Vec3(0, 0, 1), area > 0 ? c / area : .zero)
    }
}

/// A printed material preset, as the engine lists it.
struct StressMaterial: Hashable, Sendable {
    var name: String
    /// In-layer and interlayer strength, MPa.
    var yieldXY: Double
    var yieldZ: Double
    var source: String
}

/// One load case's figures, as the engine reports them.
struct StressCaseResult: Hashable, Sendable {
    var name: String
    var note: String
    var maxVonMises: Double
    var safetyFactor: Double
    var utilisation: Double
    /// "in_layer" or "interlayer".
    var mode: String
    var criticalAt: Vec3
    var maxDisplacement: Double
    var displacementAt: Vec3
    var warnings: [String]

    var modeTitle: String {
        mode == "interlayer" ? String(localized: "Interlayer") : String(localized: "In layer")
    }
}

/// What the automatic setup inferred, one row.
struct StressInferred: Hashable, Sendable {
    var caseName: String
    var kind: String
    var what: String
    var rule: String
}

/// A finished test's report.
struct StressReport: Hashable, Sendable {
    var name = ""
    var material = ""
    var voxel = 0.0
    var elements = 0
    var fill = 0.0
    var cases: [StressCaseResult] = []
    var inferred: [StressInferred] = []
    var minSafetyFactor = Double.nan
    var governingCase = ""
    var safetyTarget = 2.0
    var passed = false
    var seconds = 0.0
    var warnings: [String] = []

    var governingIndex: Int? { cases.firstIndex { $0.name == governingCase } }

    init() {}

    init(_ o: [String: Any]) {
        typealias E = StressEngine
        name = o["name"] as? String ?? ""
        material = o["material"] as? String ?? ""
        voxel = E.num(o["voxel"])
        elements = o["elements"] as? Int ?? 0
        fill = E.num(o["fill"])
        cases = (o["cases"] as? [[String: Any]] ?? []).map { c in
            StressCaseResult(name: c["name"] as? String ?? "", note: c["note"] as? String ?? "",
                             maxVonMises: E.num(c["max_von_mises"]), safetyFactor: c["safety_factor"] == nil || c["safety_factor"] is NSNull ? .infinity : E.num(c["safety_factor"]),
                             utilisation: E.num(c["utilisation"]), mode: c["mode"] as? String ?? "",
                             criticalAt: E.vec(c["critical_at"]), maxDisplacement: E.num(c["max_displacement"]),
                             displacementAt: E.vec(c["displacement_at"]), warnings: c["warnings"] as? [String] ?? [])
        }
        inferred = (o["inferred"] as? [[String: Any]] ?? []).map { r in
            StressInferred(caseName: r["case"] as? String ?? "", kind: r["kind"] as? String ?? "", what: r["what"] as? String ?? "", rule: r["rule"] as? String ?? "")
        }
        minSafetyFactor = o["min_safety_factor"] == nil || o["min_safety_factor"] is NSNull ? .infinity : E.num(o["min_safety_factor"])
        governingCase = o["governing_case"] as? String ?? ""
        safetyTarget = E.num(o["safety_target"])
        passed = o["passed"] as? Bool ?? false
        seconds = E.num(o["seconds"])
        warnings = o["warnings"] as? [String] ?? []
    }
}

/// A stress test running in the engine on its own thread: progress to poll, cancel, then its
/// report, its fields per vertex and the files it writes.
final class StressJob: @unchecked Sendable {
    struct Progress: Sendable, Equatable {
        var running = true
        /// "voxelising", "solving", "mapping" or "done".
        var stage = "starting"
        var caseIndex = 0
        var cases = 1
        var fraction = 0.0
        var seconds = 0.0
    }

    private let pointer: OpaquePointer

    /// Starts the test on `mesh` (nil: the request names a sample or a file).
    init(mesh: StudyMesh?, request: String) throws {
        var err: UnsafeMutablePointer<CChar>?
        let pos = mesh?.positions ?? [], idx = mesh?.indices ?? []
        let p: OpaquePointer? = pos.withUnsafeBufferPointer { pb in
            idx.withUnsafeBufferPointer { ib in
                vf_stress_start(pos.isEmpty ? nil : pb.baseAddress, UInt64(pos.count / 3), idx.isEmpty ? nil : ib.baseAddress, UInt64(idx.count), request, &err)
            }
        }
        guard let p else {
            var message = String(localized: "The stress test could not start")
            if let err {
                if let obj = try? JSONSerialization.jsonObject(with: Data(String(cString: err).utf8)) as? [String: Any], let e = obj["error"] as? String { message = e }
                sc_string_free(err)
            }
            throw EngineError(message: message)
        }
        pointer = p
    }

    deinit { vf_stress_free(pointer) }

    func cancel() { vf_stress_cancel(pointer) }

    var progress: Progress {
        guard let p = vf_stress_progress(pointer) else { return Progress(running: false) }
        defer { sc_string_free(p) }
        let o = (try? JSONSerialization.jsonObject(with: Data(String(cString: p).utf8)) as? [String: Any]) ?? [:]
        return Progress(running: o["running"] as? Bool ?? false, stage: o["stage"] as? String ?? "",
                        caseIndex: o["case"] as? Int ?? 0, cases: o["cases"] as? Int ?? 1,
                        fraction: StressEngine.num(o["fraction"]).isNaN ? 0 : StressEngine.num(o["fraction"]),
                        seconds: StressEngine.num(o["seconds"]).isNaN ? 0 : StressEngine.num(o["seconds"]))
    }

    /// Waits for the run (call off the main actor), then reads its report.
    func report() throws -> StressReport {
        guard let p = vf_stress_report(pointer) else { throw EngineError(message: String(localized: "No reply from the stress engine")) }
        defer { sc_string_free(p) }
        let obj = try? JSONSerialization.jsonObject(with: Data(String(cString: p).utf8)) as? [String: Any]
        if let e = obj?["error"] as? String { throw EngineError(message: e) }
        guard let ok = obj?["ok"] as? [String: Any] else { throw EngineError(message: String(localized: "The engine answered no report")) }
        return StressReport(ok)
    }

    /// Waits, then the part's mesh with one value per vertex: `field` 0 von Mises (MPa), 1
    /// utilisation (1 / safety factor); `caseIndex` nil for the worst over the cases.
    func field(case caseIndex: Int?, field: Int) -> StudyMesh? {
        guard let m = vf_stress_field(pointer, Int64(caseIndex ?? -1), UInt32(field)) else { return nil }
        defer { vf_generate_mesh_free(m) }
        return StressEngine.copy(m.pointee)
    }

    /// Writes the report (JSON and the two map images) into `dir`; answers the paths.
    func write(to dir: URL) throws -> [String] {
        guard let p = vf_stress_write(pointer, dir.path) else { throw EngineError(message: String(localized: "No reply from the stress engine")) }
        defer { sc_string_free(p) }
        let obj = try? JSONSerialization.jsonObject(with: Data(String(cString: p).utf8)) as? [String: Any]
        if let e = obj?["error"] as? String { throw EngineError(message: e) }
        return obj?["ok"] as? [String] ?? []
    }
}
