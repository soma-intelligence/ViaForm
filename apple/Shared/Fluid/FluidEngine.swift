import Foundation
import ViaFormFFI

/// The fluid engine through the C bridge: one stateless JSON call, `vf_fluid_call(op, params)`
/// (bridge/include/viaform_fluid.h, docs/fluid/CASE.md). Replies are `{"ok": result}` or
/// `{"error": message, "code": code}`. Jobs started with `start` live in the engine's own
/// registry; the app polls them by id about four times a second.
enum FluidEngine {
    struct Failure: Error, Equatable {
        let code: String
        let message: String
    }

    /// Runs one op and answers its `ok` value, or the engine's error.
    nonisolated static func call(_ op: String, _ params: [String: Any] = [:]) -> Result<Any, Failure> {
        guard let data = try? JSONSerialization.data(withJSONObject: params),
              let text = String(data: data, encoding: .utf8) else {
            return .failure(Failure(code: "bad_params", message: String(localized: "The fluid case could not be written as JSON.")))
        }
        guard let p = vf_fluid_call(op, text) else {
            return .failure(Failure(code: "bridge", message: String(localized: "The fluid engine did not answer.")))
        }
        defer { sc_string_free(p) }
        let reply = String(cString: p)
        guard let obj = (try? JSONSerialization.jsonObject(with: Data(reply.utf8), options: [.fragmentsAllowed])) as? [String: Any] else {
            return .failure(Failure(code: "bridge", message: String(localized: "The fluid engine answered something unreadable.")))
        }
        if let ok = obj["ok"] { return .success(ok) }
        return .failure(Failure(code: obj["code"] as? String ?? "error", message: obj["error"] as? String ?? "error"))
    }

    /// `call` for ops that answer an object.
    nonisolated static func object(_ op: String, _ params: [String: Any] = [:]) -> Result<[String: Any], Failure> {
        call(op, params).flatMap { v in
            if let o = v as? [String: Any] { return .success(o) }
            return .failure(Failure(code: "bridge", message: String(localized: "The fluid engine answered an unexpected shape for \(op).")))
        }
    }

    // MARK: Ops

    /// The templates and their parameters (`templates`).
    nonisolated static func templates() -> [FluidTemplateInfo] {
        guard case .success(let v) = call("templates"), let rows = v as? [[String: Any]] else { return [] }
        return rows.compactMap { r in
            guard let name = r["name"] as? String else { return nil }
            return FluidTemplateInfo(name: name, description: r["description"] as? String ?? "",
                                     params: (r["params"] as? [String: Any]).map { Array($0.keys).sorted() } ?? [])
        }
    }

    /// A full case, or `{cases: [a, b]}` for a propeller comparison (`template`).
    nonisolated static func template(_ name: String, params: [String: Any]) -> Result<[String: Any], Failure> {
        object("template", ["name": name, "params": params])
    }

    nonisolated static func validate(_ c: [String: Any]) -> Result<FluidValidation, Failure> {
        object("validate", ["case": c]).map(FluidValidation.init)
    }

    nonisolated static func estimate(_ c: [String: Any]) -> Result<FluidEstimate, Failure> {
        object("estimate", ["case": c]).map(FluidEstimate.init)
    }

    /// Starts a case on the engine's own thread; answers the job id.
    nonisolated static func start(_ c: [String: Any]) -> Result<Int, Failure> {
        object("start", ["case": c]).flatMap { o in
            if let j = FluidJSON.int(o["job"]) { return .success(j) }
            return .failure(Failure(code: "bridge", message: String(localized: "The fluid engine started no job.")))
        }
    }

    nonisolated static func poll(_ job: Int, since: Int) -> Result<FluidPoll, Failure> {
        object("poll", ["job": job, "since": since]).map(FluidPoll.init)
    }

    nonisolated static func cancel(_ job: Int) { _ = call("cancel", ["job": job]) }

    nonisolated static func drop(_ job: Int) { _ = call("drop", ["job": job]) }

    /// The result once the job is over (nil while it runs).
    nonisolated static func result(_ job: Int) -> Result<FluidResult?, Failure> {
        object("result", ["job": job]).map { o in
            guard let r = o["result"] as? [String: Any] else { return nil }
            return FluidResult(r)
        }
    }
}

// MARK: - JSON helpers

enum FluidJSON {
    nonisolated static func num(_ v: Any?) -> Double? {
        if let d = v as? Double { return d }
        if let i = v as? Int { return Double(i) }
        if let n = v as? NSNumber { return n.doubleValue }
        return nil
    }

    nonisolated static func int(_ v: Any?) -> Int? {
        if let i = v as? Int { return i }
        if let n = v as? NSNumber { return n.intValue }
        if let d = v as? Double, d.isFinite { return Int(d) }
        return nil
    }

    nonisolated static func nums(_ v: Any?) -> [Double] { (v as? [Any])?.compactMap { num($0) } ?? [] }

    nonisolated static func vec3(_ v: Any?) -> SIMD3<Double>? {
        let a = nums(v)
        return a.count == 3 ? SIMD3(a[0], a[1], a[2]) : nil
    }

    /// Mean of a `{mean, std}` block, or a bare number.
    nonisolated static func mean(_ v: Any?) -> Double? {
        if let o = v as? [String: Any] { return num(o["mean"]) }
        return num(v)
    }

    nonisolated static func std(_ v: Any?) -> Double? { (v as? [String: Any]).flatMap { num($0["std"]) } }

    /// f32 little-endian base64, as the engine writes slices and signals.
    nonisolated static func floats(_ v: Any?) -> [Float] {
        guard let s = v as? String, let d = Data(base64Encoded: s) else { return [] }
        let n = d.count / 4
        var out = [Float](repeating: 0, count: n)
        d.withUnsafeBytes { b in
            for i in 0..<n { out[i] = Float(bitPattern: UInt32(littleEndian: b.loadUnaligned(fromByteOffset: 4 * i, as: UInt32.self))) }
        }
        return out
    }

    /// A deep copy through JSON (case dictionaries are plain JSON values).
    nonisolated static func copy(_ o: [String: Any]) -> [String: Any] {
        guard let d = try? JSONSerialization.data(withJSONObject: o),
              let c = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return o }
        return c
    }

    nonisolated static func text(_ o: Any, pretty: Bool = false) -> String {
        guard JSONSerialization.isValidJSONObject(o),
              let d = try? JSONSerialization.data(withJSONObject: o, options: pretty ? [.prettyPrinted, .sortedKeys] : [.sortedKeys]) else { return "" }
        return String(decoding: d, as: UTF8.self)
    }
}

// MARK: - Replies

struct FluidTemplateInfo: Equatable, Sendable {
    let name: String
    let description: String
    let params: [String]
}

/// One validation error or warning, with its stable code (docs/fluid/CASE.md, Validation).
struct FluidIssue: Equatable, Hashable, Sendable, Identifiable {
    let code: String
    let message: String
    let path: String?
    var id: String { code + "|" + (path ?? "") + "|" + message }

    nonisolated init(code: String, message: String, path: String? = nil) {
        self.code = code
        self.message = message
        self.path = path
    }

    nonisolated init?(_ v: Any?) {
        guard let o = v as? [String: Any], let c = o["code"] as? String else { return nil }
        self.init(code: c, message: o["message"] as? String ?? c, path: o["path"] as? String)
    }
}

struct FluidValidation: Sendable {
    let ok: Bool
    let errors: [FluidIssue]
    let warnings: [FluidIssue]
    /// Resolved set-up: fluid, cells, levels, time step, Mach numbers, backend.
    let backend: String?
    let physicalMach: Double?
    let tau: Double?
    let bladePassingHz: Double?
    let fluidRho: Double?
    let fluidNu: Double?
    let fluidC: Double?

    nonisolated init(_ o: [String: Any]) {
        ok = o["ok"] as? Bool ?? false
        errors = (o["errors"] as? [Any] ?? []).compactMap(FluidIssue.init)
        warnings = (o["warnings"] as? [Any] ?? []).compactMap(FluidIssue.init)
        let s = o["summary"] as? [String: Any] ?? [:]
        backend = s["backend"] as? String
        physicalMach = FluidJSON.num(s["physical_mach"])
        tau = FluidJSON.num(s["tau"])
        bladePassingHz = FluidJSON.num(s["blade_passing_hz"])
        let f = s["fluid"] as? [String: Any] ?? [:]
        fluidRho = FluidJSON.num(f["rho"])
        fluidNu = FluidJSON.num(f["nu"])
        fluidC = FluidJSON.num(f["c"])
    }
}

struct FluidEstimate: Equatable, Sendable {
    let cells: Int
    let cellsPerLevel: [Int]
    let grid: [Int]
    let cell: Double
    let steps: Int
    let durationS: Double
    let memoryCPU: Double
    let memoryGPU: Double
    let wallCPU: Double
    let wallGPU: Double?
    let backend: String
    let warnings: [FluidIssue]

    nonisolated init(_ o: [String: Any]) {
        warnings = (o["warnings"] as? [Any] ?? []).compactMap(FluidIssue.init)
        cells = FluidJSON.int(o["cells"]) ?? 0
        cellsPerLevel = (o["cells_per_level"] as? [Any] ?? []).compactMap(FluidJSON.int)
        grid = (o["grid"] as? [Any] ?? []).compactMap(FluidJSON.int)
        cell = FluidJSON.num(o["cell"]) ?? .nan
        steps = FluidJSON.int(o["steps"]) ?? 0
        durationS = FluidJSON.num(o["duration_s"]) ?? .nan
        memoryCPU = FluidJSON.num(o["memory_cpu_gb"]) ?? .nan
        memoryGPU = FluidJSON.num(o["memory_gpu_gb"]) ?? .nan
        wallCPU = FluidJSON.num(o["wall_cpu_s"]) ?? .nan
        wallGPU = FluidJSON.num(o["wall_gpu_s"])
        backend = o["backend"] as? String ?? ""
    }
}

/// One progress report of a running job.
struct FluidProgress: Equatable, Sendable {
    var step = 0
    var steps = 0
    var timeS = 0.0
    var fraction = 0.0
    var residual = Double.nan
    var wallS = 0.0
    var etaS = 0.0
    var phase = ""
    /// Current loads per reported body: thrust (or the force along z) and shaft power.
    var loads: [String: (thrust: Double?, power: Double?, torque: Double?)] = [:]

    nonisolated init() {}

    nonisolated init(_ o: [String: Any]) {
        step = FluidJSON.int(o["step"]) ?? 0
        steps = FluidJSON.int(o["steps"]) ?? 0
        timeS = FluidJSON.num(o["time_s"]) ?? 0
        fraction = FluidJSON.num(o["fraction"]) ?? 0
        residual = FluidJSON.num(o["residual"]) ?? .nan
        wallS = FluidJSON.num(o["wall_s"]) ?? 0
        etaS = FluidJSON.num(o["eta_s"]) ?? 0
        phase = o["phase"] as? String ?? ""
        for pair in o["loads"] as? [Any] ?? [] {
            guard let a = pair as? [Any], a.count == 2, let name = a[0] as? String, let l = a[1] as? [String: Any] else { continue }
            let force = FluidJSON.vec3(l["force_n"])
            loads[name] = (FluidJSON.num(l["thrust_n"]) ?? force?.z, FluidJSON.num(l["power_w"]), FluidJSON.num(l["axis_torque_nm"]))
        }
    }

    static func == (a: FluidProgress, b: FluidProgress) -> Bool {
        a.step == b.step && a.steps == b.steps && a.timeS == b.timeS && a.phase == b.phase
    }
}

struct FluidPoll: Sendable {
    let state: String
    let progress: FluidProgress?
    let history: [FluidProgress]
    let next: Int
    let error: String?

    nonisolated init(_ o: [String: Any]) {
        state = o["state"] as? String ?? "failed"
        progress = (o["progress"] as? [String: Any]).map(FluidProgress.init)
        history = (o["history"] as? [Any] ?? []).compactMap { ($0 as? [String: Any]).map(FluidProgress.init) }
        next = FluidJSON.int(o["next"]) ?? 0
        if let e = o["error"] as? [String: Any] { error = e["message"] as? String ?? e["code"] as? String } else { error = o["error"] as? String }
    }

    var over: Bool { state == "done" || state == "cancelled" || state == "failed" }
}
