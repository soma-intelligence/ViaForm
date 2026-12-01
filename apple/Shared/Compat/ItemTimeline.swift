import SwiftUI

/// The versions of one item, newest first, in the look of Fusion's version history: the version
/// (its tag, else `V<n>`), the date, the save's message and the checks run on that version with
/// their result. Each row offers Add Tag. The Mac item sheet and the iPad item screen share it.
struct ItemTimeline: View {
    @Environment(\.viaFormTheme) private var theme
    let versions: [CompatVersion]
    let onTag: (CompatVersion) -> Void
    /// False inside a page that scrolls on its own (the iPad and iPhone item sheet): the rows then
    /// sit in that page, so a finger never lands in a second scroll view.
    var scrolls = true

    /// Newest first.
    static func ordered(_ versions: [CompatVersion]) -> [CompatVersion] {
        versions.sorted { $0.number > $1.number }
    }

    var body: some View {
        if versions.isEmpty {
            Text("No versions yet. Save the project to make the first one.")
                .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(VFSpace.l)
        } else {
            if scrolls {
                ScrollView { rows }
            } else {
                rows
            }
        }
    }

    private var rows: some View {
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(Self.ordered(versions)) { v in
                row(v)
                VFHairline()
            }
        }
    }

    private func row(_ v: CompatVersion) -> some View {
        VStack(alignment: .leading, spacing: VFSpace.xs) {
            HStack(spacing: VFSpace.m) {
                Text(v.label).font(VFFont.rowEmphasis).foregroundStyle(theme.ink)
                Text(String(v.commit.prefix(8))).font(VFFont.mono).foregroundStyle(theme.inkSecondary)
                Spacer()
                Text(v.date.formatted(date: .abbreviated, time: .shortened))
                    .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                Button("Add Tag") { onTag(v) }
                    .buttonStyle(.vfSecondary)
                    .accessibilityLabel(Text("Add Tag to \(v.label)"))
            }
            if !v.message.isEmpty {
                Text(v.message).font(VFFont.row).foregroundStyle(theme.ink).lineLimit(2)
            }
            ForEach(Array(v.checks.enumerated()), id: \.offset) { _, c in
                HStack(spacing: VFSpace.s) {
                    VFStatusDot(status: c.passed ? .current : .failed, reason: c.check)
                    Text(c.check).font(VFFont.small).foregroundStyle(theme.inkSecondary)
                    Text(c.passed ? String(localized: "Passed") : String(localized: "Failed"))
                        .font(VFFont.small).foregroundStyle(c.passed ? theme.inkSecondary : theme.danger)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .padding(.horizontal, VFSpace.l).padding(.vertical, VFSpace.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
    }
}
