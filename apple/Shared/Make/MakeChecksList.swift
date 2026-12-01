import SwiftUI

/// The Make checks grouped Errors, Warnings, Notes. Each row has an SF Symbol and a text label
/// for its severity (colour is never the only cue), the title, the detail, the fix hint in
/// secondary text and a Fix button when the check has a target.
struct MakeChecksList: View {
    let checks: [MakeCheck]
    var fix: (MakeCheck) -> Void

    struct Group: Identifiable {
        let severity: MakeCheck.Severity
        let checks: [MakeCheck]
        var id: String { severity.rawValue }
    }

    static func groups(_ checks: [MakeCheck]) -> [Group] {
        [MakeCheck.Severity.error, .warning, .info].compactMap { s in
            let c = checks.filter { $0.severity == s }
            return c.isEmpty ? nil : Group(severity: s, checks: c)
        }
    }

    static func title(_ s: MakeCheck.Severity) -> String {
        switch s {
        case .error: String(localized: "Errors")
        case .warning: String(localized: "Warnings")
        case .info: String(localized: "Notes")
        }
    }

    static func label(_ s: MakeCheck.Severity) -> String {
        switch s {
        case .error: String(localized: "Error")
        case .warning: String(localized: "Warning")
        case .info: String(localized: "Note")
        }
    }

    static func symbol(_ s: MakeCheck.Severity) -> String {
        switch s {
        case .error: "xmark.octagon.fill"
        case .warning: "exclamationmark.triangle.fill"
        case .info: "info.circle"
        }
    }

    static func tint(_ s: MakeCheck.Severity) -> Color {
        switch s {
        case .error: .red
        case .warning: .orange
        case .info: .secondary
        }
    }

    var body: some View {
        if checks.isEmpty {
            ContentUnavailableView(String(localized: "No checks yet"), systemImage: "checklist",
                                   description: Text(String(localized: "Run Checks to see what blocks the bundle.")))
        } else {
            List {
                ForEach(Self.groups(checks)) { g in
                    Section("\(Self.title(g.severity)) (\(g.checks.count))") {
                        ForEach(g.checks) { c in row(c) }
                    }
                }
            }
        }
    }

    private func row(_ c: MakeCheck) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: Self.symbol(c.severity))
                .foregroundStyle(Self.tint(c.severity))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(Self.label(c.severity)).font(.caption.weight(.semibold)).foregroundStyle(Self.tint(c.severity))
                    Text(c.title).font(.callout.weight(.medium))
                }
                if !c.detail.isEmpty { Text(c.detail).font(.callout) }
                if !c.hint.isEmpty { Text(c.hint).font(.caption).foregroundStyle(.secondary) }
            }
            Spacer(minLength: 8)
            if c.target != nil {
                Button(String(localized: "Fix")) { fix(c) }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .accessibilityLabel(String(localized: "Fix \(c.title)"))
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .contain)
    }
}
