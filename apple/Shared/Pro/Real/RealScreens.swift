import SwiftUI

/// Real to virtual screens of Pro Lab: measurement records, the tap test, scan to CAD, the
/// inspection loop and the sensor kit. Each screen is a guided form over `ProEngine` commands.
struct RealToolScreen: View {
    let tool: ProTool

    var body: some View {
        switch tool {
        case .measure: RealMeasureScreen()
        case .testlab: RealTestLabScreen()
        case .scan: RealScanScreen()
        case .inspect: RealInspectScreen()
        case .sensors: RealSensorsScreen()
        default: ProCommandList(prefixes: [], tool: tool)
        }
    }
}

// MARK: - Engine access

/// Engine calls for the real screens. Params go through JSON text so nothing non-Sendable
/// crosses into the engine's background task.
@MainActor
enum RealEngine {
    static func run(_ id: String, _ params: [String: Any] = [:]) async -> Result<Any, ProEngine.Failure> {
        guard let text = encode(params)
        else { return .failure(ProEngine.Failure(code: "bad_params", message: "params are not JSON")) }
        return await run(id, text: text)
    }

    static func encode(_ params: [String: Any]) -> String? {
        guard JSONSerialization.isValidJSONObject(params),
              let data = try? JSONSerialization.data(withJSONObject: params) else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func run(_ id: String, text: String) async -> Result<Any, ProEngine.Failure> {
        switch await ProEngine.callText(id, text) {
        case .failure(let f):
            return .failure(f)
        case .success(let reply):
            if reply == "null" { return .success(NSNull()) }
            guard let value = try? JSONSerialization.jsonObject(with: Data(reply.utf8), options: [.fragmentsAllowed])
            else { return .failure(ProEngine.Failure(code: "bad_reply", message: reply)) }
            return .success(value)
        }
    }
}

/// Scratch folder for recordings, meshes and records (never /tmp on iOS).
enum RealFiles {
    static var directory: URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-pro", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    static func url(_ name: String) -> URL { directory.appendingPathComponent(name) }
}

// MARK: - Step flows

/// Results of an ordered flow of engine commands (scan, inspection), keyed by step.
@MainActor @Observable
final class RealFlow {
    private(set) var results: [String: Result<Any, ProEngine.Failure>] = [:]
    private(set) var running: String?

    /// Runs one step; returns its value on success.
    @discardableResult
    func run(_ key: String, _ command: String, _ params: [String: Any]) async -> [String: Any]? {
        running = key
        guard let text = RealEngine.encode(params) else {
            results[key] = .failure(ProEngine.Failure(code: "bad_params", message: "params are not JSON"))
            running = nil
            return nil
        }
        let r = await RealEngine.run(command, text: text)
        results[key] = r
        running = nil
        if case .success(let v) = r { return v as? [String: Any] ?? [:] }
        return nil
    }

    func record(_ key: String, _ result: Result<Any, ProEngine.Failure>) { results[key] = result }

    func value(_ key: String) -> [String: Any]? {
        if case .success(let v)? = results[key] { return v as? [String: Any] }
        return nil
    }

    func failure(_ key: String) -> ProEngine.Failure? {
        if case .failure(let f)? = results[key] { return f }
        return nil
    }

    func done(_ key: String) -> Bool { value(key) != nil }

    func clear() {
        results = [:]
        running = nil
    }

    func clear(from keys: ArraySlice<String>) {
        for k in keys { results[k] = nil }
    }
}

/// One step of a flow: tick, title, command, one-line summary, and its run button.
struct RealStepRow: View {
    let index: Int
    let title: LocalizedStringKey
    let command: String
    let summary: String?
    let failure: ProEngine.Failure?
    let isDone: Bool
    let isRunning: Bool
    let isEnabled: Bool
    let action: () async -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            statusIcon.frame(width: 22)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.body.weight(.medium))
                Text(command).font(.caption.monospaced()).foregroundStyle(.secondary)
                if let failure {
                    Text(failure.message.isEmpty ? failure.code : failure.message)
                        .font(.caption)
                        .foregroundStyle(.red)
                        .textSelection(.enabled)
                } else if let summary {
                    Text(summary).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
                }
            }
            Spacer(minLength: 8)
            Button(isDone ? "Run again" : "Run") { Task { await action() } }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(!isEnabled || isRunning)
        }
        .padding(.vertical, 2)
    }

    @ViewBuilder private var statusIcon: some View {
        if isRunning {
            ProgressView().controlSize(.small)
        } else if failure != nil {
            Image(systemName: "exclamationmark.circle.fill").foregroundStyle(.red)
        } else if isDone {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
        } else {
            Text("\(index)")
                .font(.caption.monospacedDigit().weight(.semibold))
                .foregroundStyle(.secondary)
                .frame(width: 20, height: 20)
                .overlay(Circle().stroke(.secondary.opacity(0.5)))
        }
    }
}

// MARK: - Display helpers

/// A key number shown big with its label and unit.
struct RealStat: View {
    let label: LocalizedStringKey
    let value: String
    var unit: String = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.caption).foregroundStyle(.secondary)
            HStack(alignment: .firstTextBaseline, spacing: 3) {
                Text(value).font(.title2.weight(.semibold).monospacedDigit())
                if !unit.isEmpty { Text(unit).font(.callout).foregroundStyle(.secondary) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A row of key numbers.
struct RealStats<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(alignment: .top, spacing: 16) { content }
            .padding(.vertical, 4)
    }
}

/// The raw engine reply, folded away.
struct RealRawReply: View {
    let value: Any?
    var title: LocalizedStringKey = "Raw reply"

    var body: some View {
        if let value {
            DisclosureGroup(title) {
                ScrollView(.horizontal) {
                    Text(ProEngine.pretty(value))
                        .font(.caption.monospaced())
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 320)
            }
        }
    }
}

/// An engine failure in red.
struct RealFailureLabel: View {
    let failure: ProEngine.Failure

    var body: some View {
        Label(failure.message.isEmpty ? failure.code : failure.message, systemImage: "exclamationmark.triangle")
            .foregroundStyle(.red)
            .textSelection(.enabled)
    }
}

enum RealFormat {
    /// Fixed decimals, with tiny numerical noise shown as zero.
    static func fixed(_ x: Double?, _ digits: Int = 3) -> String {
        guard let x, x.isFinite else { return "n/a" }
        let v = abs(x) < pow(10, -Double(digits + 2)) ? 0 : x
        return v.formatted(.number.precision(.fractionLength(digits)).grouping(.never))
    }

    static func sig(_ x: Double?, _ digits: Int = 4) -> String {
        guard let x, x.isFinite else { return "n/a" }
        return x.formatted(.number.precision(.significantDigits(digits)).grouping(.never))
    }

    static func percent(_ x: Double?) -> String {
        guard let x, x.isFinite else { return "n/a" }
        return (x * 100).formatted(.number.precision(.fractionLength(1))) + " %"
    }

    static func shortHash(_ s: String?) -> String {
        guard let s else { return "n/a" }
        let tail = s.split(separator: ":").last.map(String.init) ?? s
        return String(tail.prefix(12))
    }

    static func vector(_ v: [Any]?, _ digits: Int = 1) -> String {
        let nums = (v ?? []).compactMap { ($0 as? NSNumber)?.doubleValue }
        return nums.map { fixed($0, digits) }.joined(separator: " x ")
    }
}

extension Array where Element == Any {
    var realDoubles: [Double] { compactMap { ($0 as? NSNumber)?.doubleValue } }
    var realObjects: [[String: Any]] { compactMap { $0 as? [String: Any] } }
}
