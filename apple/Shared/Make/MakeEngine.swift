import Foundation
import ViaFormFFI

/// One check of the Make bundle: printability, board, BOM, drawing, guide, revision or output.
/// Errors block the export; warnings and notes never do. Every warning and error has a fix hint.
struct MakeCheck: Decodable, Identifiable, Hashable {
    enum Severity: String, Decodable { case error, warning, info }
    let checkID: String
    let area: String
    let severity: Severity
    let title: String
    let detail: String
    let hint: String
    let target: MakeTarget?

    var id: String { "\(checkID)|\(title)" }

    enum CodingKeys: String, CodingKey {
        case checkID = "id", area, severity, title, detail, hint, target
    }
}

/// Where a check's Fix goes: a pipeline stage id, or `bom` (the BOM panel), `drawing` (the
/// drawing mode); and the object in it.
struct MakeTarget: Decodable, Hashable {
    let stage: String
    let object: String?
}

struct MakePart: Decodable, Hashable {
    let key: String
    let file: String
    /// The design bodies the part is made of.
    let bodies: [String]
    let qty: Int
    let process: String
    let material: String
    let nozzle_mm: Double
}

struct MakeFileEntry: Decodable, Hashable {
    let path: String
    let sha256: String
    let bytes: Int
}

struct MakeCoverage: Decodable, Hashable {
    let bought_lines: Int
    let priced: Int
    let share: Double
}

/// What a check or a build answered.
struct MakeReport: Decodable {
    let checks: [MakeCheck]
    let errors: Int
    let warnings: Int
    let coverage: MakeCoverage?
    let parts: [MakePart]
    let files: [MakeFileEntry]
    let dir: String?
    let zip: String?
    let manifest_sha256: String?
}

/// What a verify answered: the files that differ from a rebuild from the project inside.
struct MakeVerify: Decodable {
    let same: Bool
    let differing: [String]
    let missing: [String]
    let extra: [String]
    let entries_match: Bool
}

/// The outputs a build writes.
struct MakeOutputs: Codable, Equatable {
    var step = true
    var threeMF = true
    var board = true
    var drawings = true
    var bom = true
    var guide = true
    var zip = false

    enum CodingKeys: String, CodingKey {
        case step, threeMF = "three_mf", board, drawings, bom, guide, zip
    }

    init() {}

    /// A missing key keeps its default, as the Rust side reads it.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        step = try c.decodeIfPresent(Bool.self, forKey: .step) ?? step
        threeMF = try c.decodeIfPresent(Bool.self, forKey: .threeMF) ?? threeMF
        board = try c.decodeIfPresent(Bool.self, forKey: .board) ?? board
        drawings = try c.decodeIfPresent(Bool.self, forKey: .drawings) ?? drawings
        bom = try c.decodeIfPresent(Bool.self, forKey: .bom) ?? bom
        guide = try c.decodeIfPresent(Bool.self, forKey: .guide) ?? guide
        zip = try c.decodeIfPresent(Bool.self, forKey: .zip) ?? zip
    }
}

/// The choices for one part, keyed by its component or body name.
struct MakePartSettings: Codable, Equatable {
    /// `print`, `machine` or `buy`.
    var process: String?
    var material: String?
    var nozzleMM: Double?
    /// `print_face` or `as_modelled`.
    var orientation: String?

    enum CodingKeys: String, CodingKey {
        case process, material, nozzleMM = "nozzle_mm", orientation
    }
}

/// The project's `make.json` (viaform-make-settings/1).
struct MakeSettings: Codable, Equatable {
    var format = "viaform-make-settings"
    var version = 1
    var printer = "Generic 256"
    var bedMM: [Double] = [256, 256, 256]
    var nozzleMM = 0.4
    var layerMM = 0.2
    var material = "PLA"
    var overhangDeg = 45.0
    var minWallMM: Double?
    var outputs = MakeOutputs()
    var parts: [String: MakePartSettings] = [:]

    enum CodingKeys: String, CodingKey {
        case format, version, printer, bedMM = "bed_mm", nozzleMM = "nozzle_mm", layerMM = "layer_mm", material
        case overhangDeg = "overhang_deg", minWallMM = "min_wall_mm", outputs, parts
    }

    init() {}

    /// A missing key keeps its default, as the Rust side reads it.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        format = try c.decodeIfPresent(String.self, forKey: .format) ?? format
        version = try c.decodeIfPresent(Int.self, forKey: .version) ?? version
        printer = try c.decodeIfPresent(String.self, forKey: .printer) ?? printer
        bedMM = try c.decodeIfPresent([Double].self, forKey: .bedMM) ?? bedMM
        nozzleMM = try c.decodeIfPresent(Double.self, forKey: .nozzleMM) ?? nozzleMM
        layerMM = try c.decodeIfPresent(Double.self, forKey: .layerMM) ?? layerMM
        material = try c.decodeIfPresent(String.self, forKey: .material) ?? material
        overhangDeg = try c.decodeIfPresent(Double.self, forKey: .overhangDeg) ?? overhangDeg
        minWallMM = try c.decodeIfPresent(Double.self, forKey: .minWallMM)
        outputs = try c.decodeIfPresent(MakeOutputs.self, forKey: .outputs) ?? outputs
        parts = try c.decodeIfPresent([String: MakePartSettings].self, forKey: .parts) ?? parts
    }

    /// The settings as the engine's JSON object (the `settings` of a job's params).
    var json: [String: Any] {
        guard let d = try? JSONEncoder().encode(self), let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return [:] }
        return o
    }
}

/// A running check, build or verify (`vf_make_*`): it runs on a Rust thread; polling and
/// finishing are cheap and safe from any thread.
final class MakeJobHandle: @unchecked Sendable {
    private let raw: OpaquePointer
    private let lock = NSLock()

    fileprivate init(_ raw: OpaquePointer) { self.raw = raw }

    deinit { vf_make_free(raw) }

    struct Status: Decodable {
        let state: String
        let done: Int
        let total: Int
        let label: String
        let error: String?
    }

    func poll() -> Status {
        lock.lock()
        defer { lock.unlock() }
        let text = RustFlow.take(vf_make_poll(raw))
        return (try? JSONDecoder().decode(Status.self, from: Data(text.utf8)))
            ?? Status(state: "failed", done: 0, total: 0, label: "", error: "unreadable reply from the Make engine")
    }

    func cancel() {
        lock.lock()
        defer { lock.unlock() }
        vf_make_cancel(raw)
    }

    /// The reply's `ok` as JSON data; throws the engine's error (`running`, `cancelled`, `failed`).
    func finish() throws -> Data {
        lock.lock()
        defer { lock.unlock() }
        let text = RustFlow.take(vf_make_finish(raw))
        guard let obj = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] else {
            throw MakeError(message: "unreadable reply from the Make engine", code: "failed")
        }
        if let e = obj["error"] as? String { throw MakeError(message: e, code: obj["code"] as? String ?? "failed") }
        return try JSONSerialization.data(withJSONObject: obj["ok"] ?? NSNull(), options: [.fragmentsAllowed])
    }
}

struct MakeError: Error, LocalizedError, Equatable {
    let message: String
    var code: String
    var errorDescription: String? { message }
}

/// The Make bundle engine (`viaform_make` through `vf_make_*`).
enum MakeEngine {
    /// Starts a `check`, `build` or `verify`; with the pipeline handle, a build is also a
    /// `make.bundle` job of the pipeline.
    static func start(_ mode: String, _ params: [String: Any], flow: OpaquePointer?) throws -> MakeJobHandle {
        let data = try JSONSerialization.data(withJSONObject: params)
        let text = String(decoding: data, as: UTF8.self)
        var err: UnsafeMutablePointer<CChar>?
        guard let raw = vf_make_start(mode, text, flow, &err) else {
            let reply = RustFlow.take(err)
            let obj = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any]
            throw MakeError(message: obj?["error"] as? String ?? "The Make job did not start", code: obj?["code"] as? String ?? "invalid_params")
        }
        return MakeJobHandle(raw)
    }

    /// The project's `make.json`, the defaults when it has none or cannot be read.
    static func readSettings(_ project: URL) -> MakeSettings {
        (try? loadSettings(project).get()) ?? MakeSettings()
    }

    /// The project's `make.json` (the defaults when it has none), or why it cannot be read: a
    /// newer ViaForm wrote it, or it is broken.
    static func loadSettings(_ project: URL) -> Result<MakeSettings, MakeError> {
        let text = RustFlow.take(vf_make_settings_read(project.path))
        guard let obj = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] else {
            return .failure(MakeError(message: "unreadable reply from the Make engine", code: "failed"))
        }
        if let e = obj["error"] as? String { return .failure(MakeError(message: e, code: obj["code"] as? String ?? "io")) }
        guard let ok = obj["ok"], let data = try? JSONSerialization.data(withJSONObject: ok) else {
            return .failure(MakeError(message: "unreadable reply from the Make engine", code: "failed"))
        }
        do { return .success(try JSONDecoder().decode(MakeSettings.self, from: data)) } catch {
            return .failure(MakeError(message: "make.json: \(error.localizedDescription)", code: "format"))
        }
    }

    /// Writes `make.json` into the project, every other entry kept. nil when written, else why not.
    static func writeSettings(_ s: MakeSettings, into project: URL) -> String? {
        guard let data = try? JSONEncoder().encode(s) else { return String(localized: "The Make settings could not be encoded") }
        let text = RustFlow.take(vf_make_settings_write(project.path, String(decoding: data, as: UTF8.self)))
        let obj = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any]
        if obj?["ok"] != nil { return nil }
        return obj?["error"] as? String ?? String(localized: "The Make settings could not be written")
    }
}
