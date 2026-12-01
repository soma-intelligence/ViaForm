import Foundation
import ViaFormFFI

/// The pro engine behind Pro Lab: every pro crate (measurements, tests, scan, inspection,
/// sensors, smoothing, surrogate, learning, GD&T, CAM, fatigue, stackup, SI/PI, SPICE, routing,
/// multi-board, history) answers through one C entry point, `vf_pro_run(command, params)`
/// (bridge/include/viaform_pro.h). Replies are `{"ok": value}` or
/// `{"error": {"code", "message"}}`. Calls run off the main thread.
enum ProEngine {
    struct Failure: Error, CustomStringConvertible {
        let code: String
        let message: String
        var description: String { "\(code): \(message)" }
    }

    /// One command as the engine lists it.
    struct Command: Identifiable, Hashable {
        let id: String
        let domain: String
        let summary: String
        let input: String
        let output: String
    }

    /// Runs a command synchronously. Prefer `call` from the UI.
    static func runSync(_ id: String, _ params: Any = [String: Any]()) -> Result<Any, Failure> {
        guard let json = encode(params) else {
            return .failure(Failure(code: "bad_params", message: "params are not JSON"))
        }
        return decode(raw(id, json))
    }

    /// Runs a command on a background thread.
    static func call(_ id: String, _ params: Any = [String: Any]()) async -> Result<Any, Failure> {
        guard let json = encode(params) else {
            return .failure(Failure(code: "bad_params", message: "params are not JSON"))
        }
        let reply = await Task.detached(priority: .userInitiated) { raw(id, json) }.value
        return decode(reply)
    }

    /// The engine's raw reply text for JSON params text.
    private static func raw(_ id: String, _ json: String) -> String {
        guard let p = vf_pro_run(id, json) else {
            return #"{"error":{"code":"no_reply","message":"no reply from the engine"}}"#
        }
        defer { sc_string_free(p) }
        return String(cString: p)
    }

    private static func encode(_ params: Any) -> String? {
        guard JSONSerialization.isValidJSONObject(params),
              let data = try? JSONSerialization.data(withJSONObject: params) else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// Same as `call`, raw JSON params text in, pretty JSON text out (for the console).
    static func callText(_ id: String, _ paramsText: String) async -> Result<String, Failure> {
        let text = paramsText.trimmingCharacters(in: .whitespacesAndNewlines)
        let params: Any
        if text.isEmpty {
            params = [String: Any]()
        } else if let obj = try? JSONSerialization.jsonObject(with: Data(text.utf8)) {
            params = obj
        } else {
            return .failure(Failure(code: "bad_json", message: "params are not valid JSON"))
        }
        return await call(id, params).map(pretty)
    }

    /// Every command the engine knows, sorted by id.
    static func commands() -> [Command] {
        guard let p = vf_pro_schemas() else { return [] }
        defer { sc_string_free(p) }
        guard let obj = try? JSONSerialization.jsonObject(with: Data(String(cString: p).utf8)) as? [String: Any]
        else { return [] }
        let root = (obj["ok"] as? [String: Any]) ?? obj
        let list = root["commands"] as? [[String: Any]] ?? []
        return list.compactMap { c in
            guard let id = c["id"] as? String else { return nil }
            return Command(
                id: id,
                domain: c["domain"] as? String ?? String(id.split(separator: ".").first ?? ""),
                summary: c["summary"] as? String ?? "",
                input: c["input"].map(pretty) ?? "{}",
                output: c["output"].map(pretty) ?? "{}")
        }.sorted { $0.id < $1.id }
    }

    static func decode(_ text: String) -> Result<Any, Failure> {
        guard let obj = try? JSONSerialization.jsonObject(with: Data(text.utf8), options: [.fragmentsAllowed]) as? [String: Any]
        else { return .failure(Failure(code: "bad_reply", message: text)) }
        if let err = obj["error"] as? [String: Any] {
            return .failure(Failure(code: err["code"] as? String ?? "error", message: err["message"] as? String ?? ""))
        }
        if let err = obj["error"] as? String { return .failure(Failure(code: "error", message: err)) }
        return .success(obj["ok"] ?? NSNull())
    }

    static func pretty(_ value: Any) -> String {
        if value is NSNull { return "null" }
        if JSONSerialization.isValidJSONObject(value),
           let d = try? JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys]),
           let s = String(data: d, encoding: .utf8) { return trimFloatNoise(s) }
        if let d = try? JSONSerialization.data(withJSONObject: [value], options: []),
           let s = String(data: d, encoding: .utf8) { return String(s.dropFirst().dropLast()) }
        return "\(value)"
    }

    private static let noisyNumber = try! NSRegularExpression(pattern: #"-?\d+\.\d{10,}(?:[eE][-+]?\d+)?"#)

    /// JSONSerialization prints 0.1 as 0.10000000000000001: re-print such numbers with the
    /// shortest description that reads back to the same Double.
    static func trimFloatNoise(_ json: String) -> String {
        let ns = json as NSString
        var out = json
        for m in noisyNumber.matches(in: json, range: NSRange(location: 0, length: ns.length)).reversed() {
            let text = ns.substring(with: m.range)
            guard let d = Double(text), let r = Range(m.range, in: out) else { continue }
            out.replaceSubrange(r, with: "\(d)")
        }
        return out
    }
}

/// Small typed readers over the engine's JSON replies.
extension Dictionary where Key == String, Value == Any {
    func num(_ k: String) -> Double? { (self[k] as? NSNumber)?.doubleValue }
    func str(_ k: String) -> String? { self[k] as? String }
    func obj(_ k: String) -> [String: Any]? { self[k] as? [String: Any] }
    func arr(_ k: String) -> [Any]? { self[k] as? [Any] }
}
