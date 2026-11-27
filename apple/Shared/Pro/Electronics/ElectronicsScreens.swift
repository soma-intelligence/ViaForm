import SwiftUI

/// Electronics domain screens of Pro Lab: stackup and impedance, signal and power integrity,
/// SPICE, the interactive router and multi-board systems. Each screen drives `ProEngine`
/// commands (ecad.*, sipi.*, spice.*, route.*, system.*) and draws the replies.
struct ElectronicsToolScreen: View {
    let tool: ProTool

    var body: some View {
        switch tool {
        case .stackup: ElecStackupScreen()
        case .sipi: ElecSIPIScreen()
        case .spice: ElecSpiceScreen()
        case .routing: ElecRoutingScreen()
        case .system: ElecSystemScreen()
        default: ProCommandList(prefixes: [], tool: tool)
        }
    }
}

// MARK: - Engine reply

/// One engine reply kept by a screen: the raw value for the JSON disclosure, or the failure.
struct ElecReply {
    var value: Any?
    var failure: ProEngine.Failure?

    var obj: [String: Any] { value as? [String: Any] ?? [:] }
    var ok: Bool { failure == nil && value != nil }

    /// Params go to the engine as JSON text (Sendable), so callers keep their dictionaries.
    @MainActor static func run(_ id: String, _ params: [String: Any] = [:]) async -> ElecReply {
        guard JSONSerialization.isValidJSONObject(params),
              let data = try? JSONSerialization.data(withJSONObject: params),
              let text = String(data: data, encoding: .utf8) else {
            return ElecReply(value: nil, failure: ProEngine.Failure(code: "bad_params", message: "params are not JSON"))
        }
        switch await ProEngine.callText(id, text) {
        case .success(let s):
            let v = try? JSONSerialization.jsonObject(with: Data(s.utf8), options: [.fragmentsAllowed])
            return ElecReply(value: v ?? NSNull(), failure: nil)
        case .failure(let f):
            return ElecReply(value: nil, failure: f)
        }
    }
}

/// The failure of a reply in red, then its raw JSON folded away.
struct ElecReplyFooter: View {
    let reply: ElecReply?
    var title: LocalizedStringKey = "Raw JSON"

    var body: some View {
        if let reply {
            if let f = reply.failure {
                Label(f.message.isEmpty ? f.code : f.message, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
            }
            if let v = reply.value {
                DisclosureGroup(title) {
                    ProResultView(result: .success(v))
                        .frame(maxHeight: 260)
                }
                .font(.callout)
            }
        }
    }
}

// MARK: - Key numbers

/// One key number: small caption, big rounded value, unit.
struct ElecStat: View {
    let title: LocalizedStringKey
    let value: String
    var unit: String = ""
    var tint: Color = .primary

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            HStack(alignment: .firstTextBaseline, spacing: 3) {
                Text(value)
                    .font(.system(.title, design: .rounded).weight(.semibold))
                    .monospacedDigit()
                    .foregroundStyle(tint)
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
                if !unit.isEmpty {
                    Text(unit).font(.callout).foregroundStyle(.secondary)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A grid of key numbers that wraps on narrow widths.
struct ElecStatGrid<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 130), spacing: 16, alignment: .leading)],
                  alignment: .leading, spacing: 12) {
            content
        }
        .padding(.vertical, 4)
    }
}

/// A pass or fail badge.
struct ElecPassBadge: View {
    let pass: Bool
    var passText: LocalizedStringKey = "Pass"
    var failText: LocalizedStringKey = "Fail"

    var body: some View {
        Label(pass ? passText : failText, systemImage: pass ? "checkmark.circle.fill" : "xmark.octagon.fill")
            .font(.callout.weight(.semibold))
            .foregroundStyle(pass ? .green : .red)
    }
}

/// A row for an engine issue: severity icon, message, code.
struct ElecIssueRow: View {
    let issue: [String: Any]

    var body: some View {
        let severity = issue.str("severity") ?? "error"
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: severity == "error" ? "xmark.octagon.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(severity == "error" ? .red : .orange)
            VStack(alignment: .leading, spacing: 2) {
                Text(issue.str("message") ?? "")
                    .textSelection(.enabled)
                if let code = issue.str("code") {
                    Text(code).font(.caption.monospaced()).foregroundStyle(.secondary)
                }
            }
        }
    }
}

// MARK: - Formatting

enum ElecFormat {
    /// A plain number with a fixed number of decimals; a dash when missing.
    static func num(_ v: Double?, _ digits: Int = 2) -> String {
        guard let v, v.isFinite else { return "-" }
        return v.formatted(.number.precision(.fractionLength(digits)))
    }

    /// Value and unit with an SI prefix (1.2e9, "Hz" gives "1.2", "GHz").
    static func si(_ v: Double?, _ unit: String, digits: Int = 3) -> (String, String) {
        guard let v, v.isFinite else { return ("-", unit) }
        let prefixes: [(Double, String)] = [(1e12, "T"), (1e9, "G"), (1e6, "M"), (1e3, "k"), (1, ""),
                                            (1e-3, "m"), (1e-6, "µ"), (1e-9, "n"), (1e-12, "p"), (1e-15, "f")]
        let a = abs(v)
        let (scale, p) = a == 0 ? (1, "") : (prefixes.first { a >= $0.0 * 0.9995 } ?? (1e-15, "f"))
        let scaled = v / scale
        let s = scaled.formatted(.number.precision(.significantDigits(1...digits)))
        return (s, p + unit)
    }

    static func siText(_ v: Double?, _ unit: String, digits: Int = 3) -> String {
        let (a, b) = si(v, unit, digits: digits)
        return b.isEmpty ? a : "\(a) \(b)"
    }
}

extension Dictionary where Key == String, Value == Any {
    /// Numbers of an array field.
    func elecNums(_ k: String) -> [Double] { (self[k] as? [Any])?.compactMap { ($0 as? NSNumber)?.doubleValue } ?? [] }
    /// Objects of an array field.
    func elecObjs(_ k: String) -> [[String: Any]] { self[k] as? [[String: Any]] ?? [] }
}

/// Keeps at most `limit` evenly spaced samples (for charts over long series).
func elecDecimate<T>(_ items: [T], limit: Int) -> [T] {
    guard items.count > limit, limit > 1 else { return items }
    let step = Double(items.count - 1) / Double(limit - 1)
    return (0..<limit).map { items[Int((Double($0) * step).rounded())] }
}

/// An x, y sample for Swift Charts.
struct ElecPoint: Identifiable {
    let index: Int
    let x: Double
    let y: Double
    var series: String = ""
    var id: String { "\(series)#\(index)" }
}
