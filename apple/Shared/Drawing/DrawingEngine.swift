import Foundation
import ViaFormFFI

/// An error from the drawing engine, with its message and code (`invalid_params`, `not_found`,
/// `format`, `geometry`, `io`, `cancelled`).
struct DrawingError: Error, LocalizedError, Equatable {
    let message: String
    var code: String = "invalid_params"
    var errorDescription: String? { message }
}

/// The drawing engine (`vf_drawing_*`, viaform-drawing/1): one drawing document, its view cache
/// and its undo. JSON in and out; with a design, the op reads that design's session (held for
/// the call), so views, updates and exports see the bodies as they are.
final class DrawingEngine: @unchecked Sendable {
    private let raw: OpaquePointer?
    private let lock = NSLock()

    init() { raw = vf_drawing_new() }

    deinit { vf_drawing_free(raw) }

    /// One command; throws the engine's error. The reply's `ok`, whatever its JSON type.
    func callAny(_ op: String, _ params: [String: Any] = [:], design: DesignModel?) throws -> Any {
        lock.lock()
        defer { lock.unlock() }
        guard let raw else { throw DrawingError(message: "the drawing engine did not start") }
        let text = Self.encode(params)
        let reply: String
        if let cad = design?.engine {
            reply = cad.withSession { RustFlow.take(vf_drawing_call(raw, $0, op, text)) }
        } else {
            reply = RustFlow.take(vf_drawing_call(raw, nil, op, text))
        }
        guard let obj = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any] else {
            throw DrawingError(message: "unreadable reply from the drawing engine", code: "format")
        }
        if let e = obj["error"] as? String { throw DrawingError(message: e, code: obj["code"] as? String ?? "invalid_params") }
        return obj["ok"] ?? NSNull()
    }

    /// One command whose reply is an object.
    @discardableResult
    func call(_ op: String, _ params: [String: Any] = [:], design: DesignModel?) throws -> [String: Any] {
        let v = try callAny(op, params, design: design)
        return v as? [String: Any] ?? ["value": v]
    }

    /// One command decoded as `T` (the reply's `ok`).
    func decode<T: Decodable>(_ type: T.Type, _ op: String, _ params: [String: Any] = [:], design: DesignModel?) throws -> T {
        let v = try callAny(op, params, design: design)
        let data = try JSONSerialization.data(withJSONObject: v, options: [.fragmentsAllowed])
        return try JSONDecoder().decode(T.self, from: data)
    }

    /// Starts the background update of every stale view (the design is read now, under its
    /// session lock; the views are computed on the engine's thread).
    func startUpdate(design: DesignModel) throws -> DrawingUpdateJob {
        lock.lock()
        defer { lock.unlock() }
        guard let raw else { throw DrawingError(message: "no drawing open") }
        let cad = design.engine
        var err: UnsafeMutablePointer<CChar>?
        let job = cad.withSession { vf_drawing_update_start(raw, $0, nil, &err) }
        guard let job else {
            let reply = err.map { RustFlow.take($0) } ?? ""
            let obj = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any]
            throw DrawingError(message: obj?["error"] as? String ?? "the update could not start", code: obj?["code"] as? String ?? "invalid_params")
        }
        return DrawingUpdateJob(raw: job)
    }

    /// Takes a finished job's views into the drawing; throws the job's error (cancelled, or what
    /// failed), in which case the drawing keeps its last good views.
    @discardableResult
    func finishUpdate(_ job: DrawingUpdateJob) throws -> Int {
        lock.lock()
        defer { lock.unlock() }
        let reply = RustFlow.take(vf_drawing_update_finish(raw, job.raw))
        let obj = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any] ?? [:]
        if let e = obj["error"] as? String { throw DrawingError(message: e, code: obj["code"] as? String ?? "invalid_params") }
        return (obj["ok"] as? [String: Any])?["updated"] as? Int ?? 0
    }

    static func encode(_ params: [String: Any]) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: params) else { return "{}" }
        return String(data: data, encoding: .utf8) ?? "{}"
    }
}

/// One background update of a drawing's views (`vf_drawing_update_*`): poll it for progress,
/// cancel it with Stop, hand it to `DrawingEngine.finishUpdate` once it finished.
final class DrawingUpdateJob: @unchecked Sendable {
    struct Poll: Equatable {
        var done = 0
        var total = 0
        var label = ""
        /// nil while running; "ok" or the error code once finished.
        var finished: String?
        var error: String?
    }

    fileprivate let raw: OpaquePointer

    fileprivate init(raw: OpaquePointer) { self.raw = raw }

    deinit { vf_drawing_update_free(raw) }

    func poll() -> Poll {
        let reply = RustFlow.take(vf_drawing_update_poll(raw))
        let obj = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any] ?? [:]
        var p = Poll(done: obj["done"] as? Int ?? 0, total: obj["total"] as? Int ?? 0, label: obj["label"] as? String ?? "")
        if let f = obj["finished"] as? [String: Any] {
            p.finished = f["ok"] != nil ? "ok" : (f["code"] as? String ?? "error")
            p.error = f["error"] as? String
        }
        return p
    }

    func cancel() { vf_drawing_update_cancel(raw) }
}
