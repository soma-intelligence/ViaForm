import SwiftUI

/// What a save would break: one row per link (a requirement the saved version no longer meets),
/// asked before the save finishes. Cancel is the default action and Escape cancels; Save Anyway
/// writes the project with the links broken (the Data Panel shows them as broken).
struct ImpactSheet: View {
    @Environment(\.viaFormTheme) private var theme
    let breaks: [CompatBreak]
    let onSave: () -> Void
    let onCancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: VFSpace.m) {
            Text(breaks.count == 1 ? String(localized: "1 link would break") : String(localized: "\(breaks.count) links would break"))
                .font(VFFont.title).foregroundStyle(theme.ink)
            Text("Saving changes what these links rely on. Nothing is lost: the earlier version stays in the history.")
                .font(VFFont.row).foregroundStyle(theme.inkSecondary)
            ScrollView {
                VStack(alignment: .leading, spacing: VFSpace.s) {
                    ForEach(breaks) { b in
                        VStack(alignment: .leading, spacing: VFSpace.xxs) {
                            Text("\(b.requirer) needs \(b.provider) \(b.interface)")
                                .font(VFFont.rowEmphasis).foregroundStyle(theme.ink)
                            if !b.reason.isEmpty {
                                Text(b.reason).font(VFFont.small).foregroundStyle(theme.danger)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
            .frame(maxHeight: 280)
            .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: VFSpace.m) {
                Button("Save Anyway", role: .destructive, action: onSave)
                    .buttonStyle(.vfSecondary)
                Spacer()
                Button("Cancel", role: .cancel, action: onCancel)
                    .buttonStyle(.vfPrimary)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(VFSpace.xl)
        .frame(minWidth: 440)
        .background(theme.panel)
        #if os(macOS)
        .onExitCommand(perform: onCancel)
        #endif
        // Only the two buttons answer: a swipe or click away would leave the save waiting.
        .interactiveDismissDisabled()
    }
}
