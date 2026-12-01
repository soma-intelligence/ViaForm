import Foundation
import ViaFormFFI

/// The compat engine (`vf_compat_*`, viaform-compat): which items a project holds, what each
/// provides and requires, how that moved over the saves and what breaks when one changes.
/// One handle per window. Every call holds the lock, so a worker and the main thread never
/// overlap; a call that reads the open design holds that design's session for its duration.
final class CompatEngine: @unchecked Sendable {
    private let handle: OpaquePointer?
    private let lock = NSLock()

    init() { handle = vf_compat_new() }
    deinit { vf_compat_free(handle) }

    /// One `vf_compat_call`. Returns the `ok` value (any JSON); throws the engine's message.
    @discardableResult
    func call(_ op: String, _ params: [String: Any] = [:], design: CADEngine? = nil) throws -> Any {
        try Self.parse(callText(op, Self.encode(params), design: design))
    }

    /// The same call with the params already as JSON text and the reply as text (what crosses
    /// to a worker: plain dictionaries are not Sendable).
    func callText(_ op: String, _ json: String, design: CADEngine? = nil) -> String {
        lock.lock()
        defer { lock.unlock() }
        guard let handle else { return #"{"error":"the compat engine did not start"}"# }
        if let design {
            return design.withSession { Self.take(vf_compat_call(handle, $0, op, json)) }
        }
        return Self.take(vf_compat_call(handle, nil, op, json))
    }

    /// The reply text, freed. A nil reply is an error, not an empty success (`RustFlow.take` reads nil as `{}`).
    private static func take(_ p: UnsafeMutablePointer<CChar>?) -> String {
        guard let p else { return #"{"error":"the compat engine gave no reply"}"# }
        defer { sc_string_free(p) }
        return String(cString: p)
    }

    static func encode(_ params: [String: Any]) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: params) else { return "{}" }
        return String(data: data, encoding: .utf8) ?? "{}"
    }

    /// `{"ok": v}` gives `v`, `{"error": m}` throws `m`.
    static func parse(_ reply: String) throws -> Any {
        guard let object = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any] else {
            throw AssembleError("unreadable engine reply")
        }
        if let e = object["error"] as? String { throw AssembleError(e) }
        return object["ok"] ?? NSNull()
    }
}
