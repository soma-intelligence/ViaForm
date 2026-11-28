import SwiftUI

// Small shared pieces for the generative and mechanical Pro Lab screens: big metric tiles, a
// density heatmap, a collapsed raw JSON view and readers over the engine's JSON.

/// A key number, big, with its label and unit.
struct GMMetric: View {
    let label: LocalizedStringKey
    let value: String
    var unit: String = ""
    var tint: Color = .primary

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.caption).foregroundStyle(.secondary)
            HStack(alignment: .firstTextBaseline, spacing: 3) {
                Text(value)
                    .font(.system(.title2, design: .rounded).weight(.semibold))
                    .monospacedDigit()
                    .foregroundStyle(tint)
                if !unit.isEmpty { Text(unit).font(.callout).foregroundStyle(.secondary) }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A row of metrics that wraps on narrow widths.
struct GMMetricRow<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 16) { content }
            VStack(alignment: .leading, spacing: 10) { content }
        }
        .padding(.vertical, 4)
    }
}

/// The raw reply, collapsed.
struct GMRawJSON: View {
    let value: Any?
    var title: LocalizedStringKey = "Raw JSON"

    var body: some View {
        if let value {
            DisclosureGroup(title) {
                ScrollView(.horizontal) {
                    Text(ProEngine.pretty(value))
                        .font(.system(.caption, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 320)
            }
        }
    }
}

/// An engine error line.
struct GMError: View {
    let failure: ProEngine.Failure?

    var body: some View {
        if let f = failure {
            Label(f.message.isEmpty ? f.code : "\(f.code): \(f.message)", systemImage: "exclamationmark.triangle.fill")
                .foregroundStyle(.red)
                .textSelection(.enabled)
        }
    }
}

/// A row-major 2D scalar field drawn as cells, 0 white to 1 accent (or a custom range).
struct GMHeatmap: View {
    let nx: Int
    let ny: Int
    /// Index i + nx * j, j = 0 at the bottom.
    let values: [Double]
    var range: ClosedRange<Double> = 0...1
    var tint: Color = .accentColor

    var body: some View {
        Canvas { ctx, size in
            guard nx > 0, ny > 0, values.count >= nx * ny else { return }
            let cw = size.width / CGFloat(nx)
            let ch = size.height / CGFloat(ny)
            let span = max(range.upperBound - range.lowerBound, 1e-12)
            ctx.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.secondary.opacity(0.08)))
            for j in 0..<ny {
                for i in 0..<nx {
                    let v = (values[i + nx * j] - range.lowerBound) / span
                    let t = min(max(v, 0), 1)
                    guard t > 0.01 else { continue }
                    let r = CGRect(x: CGFloat(i) * cw, y: size.height - CGFloat(j + 1) * ch, width: cw + 0.5, height: ch + 0.5)
                    ctx.fill(Path(r), with: .color(tint.opacity(t)))
                }
            }
        }
        .aspectRatio(CGFloat(max(nx, 1)) / CGFloat(max(ny, 1)), contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(.separator))
    }
}

/// Number formatting for the screens.
enum GMFormat {
    static func n(_ v: Double?, _ digits: Int = 2) -> String {
        guard let v, v.isFinite else { return "–" }
        // A tiny negative value would print as "-0.000".
        let scale = pow(10, Double(digits))
        let shown = (v * scale).rounded() == 0 ? 0 : v
        return shown.formatted(.number.precision(.fractionLength(digits)))
    }

    static func sig(_ v: Double?, _ digits: Int = 3) -> String {
        guard let v, v.isFinite else { return "–" }
        let a = abs(v)
        if a != 0 && (a >= 1e6 || a < 1e-3) {
            return v.formatted(.number.notation(.scientific).precision(.significantDigits(digits)))
        }
        return v.formatted(.number.precision(.significantDigits(digits)))
    }

    static func pct(_ v: Double?, _ digits: Int = 1) -> String {
        guard let v, v.isFinite else { return "–" }
        // A tiny negative value would print as "-0.000".
        let scale = pow(10, Double(digits))
        let shown = (v * scale).rounded() == 0 ? 0 : v
        return shown.formatted(.number.precision(.fractionLength(digits))) + " %"
    }

    static func duration(_ seconds: Double?) -> String {
        guard let s = seconds, s.isFinite else { return "–" }
        if s < 60 { return n(s, 1) + " s" }
        let m = Int(s) / 60
        return "\(m) min \(Int(s) % 60) s"
    }
}

/// Readers over untyped JSON values.
enum GMJSON {
    static func doubles(_ v: Any?) -> [Double] {
        (v as? [Any])?.compactMap { ($0 as? NSNumber)?.doubleValue } ?? []
    }

    static func dicts(_ v: Any?) -> [[String: Any]] {
        (v as? [Any])?.compactMap { $0 as? [String: Any] } ?? []
    }

    static func matrix(_ v: Any?) -> [[Double]] {
        (v as? [Any])?.map(doubles) ?? []
    }

    static func strings(_ v: Any?) -> [String] {
        (v as? [Any])?.compactMap { $0 as? String } ?? []
    }

    static func bool(_ v: Any?) -> Bool? {
        (v as? NSNumber)?.boolValue
    }

    /// Parses a comma or space separated list of numbers.
    static func parseList(_ text: String) -> [Double] {
        text.split(whereSeparator: { ",; \n\t".contains($0) }).compactMap { Double($0) }
    }

    static func listText(_ values: [Double]) -> String {
        values.map { v in v == v.rounded() ? String(Int(v)) : String(v) }.joined(separator: ", ")
    }
}

/// Scratch folder of the Pro Lab files (never /tmp).
enum GMFiles {
    static func folder(_ name: String) -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-pro", isDirectory: true)
            .appendingPathComponent(name, isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }
}

/// Engine calls for these screens. Params are encoded on the main actor and only JSON text
/// crosses to the engine's thread, so no non-Sendable value leaves the caller's isolation.
@MainActor
enum GMEngine {
    static func call(_ id: String, _ params: [String: Any] = [:]) async -> Result<Any, ProEngine.Failure> {
        guard JSONSerialization.isValidJSONObject(params),
              let data = try? JSONSerialization.data(withJSONObject: params),
              let json = String(data: data, encoding: .utf8)
        else { return .failure(ProEngine.Failure(code: "bad_params", message: "params are not JSON")) }
        switch await ProEngine.callText(id, json) {
        case .success(let text):
            guard let value = try? JSONSerialization.jsonObject(with: Data(text.utf8), options: [.fragmentsAllowed]) else {
                return .failure(ProEngine.Failure(code: "bad_reply", message: String(text.prefix(200))))
            }
            return .success(value)
        case .failure(let f):
            return .failure(f)
        }
    }
}
