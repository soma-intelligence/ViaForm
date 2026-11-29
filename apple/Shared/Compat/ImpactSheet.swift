import SwiftUI

/// What a save would break: one row per link (a requirement the saved version no longer meets),
/// asked before the save finishes. Cancel is the default action and Escape cancels; Save Anyway
/// writes the project with the links broken (the Data Panel shows them as broken).
struct ImpactSheet: View {
    @Environment(\.viaFormTheme) private var theme
    let breaks: [CompatBreak]
    let onSave: () -> Void
    let onCancel: () -> Void

    private enum Metrics {
        static let listMaxHeight: CGFloat = 280
        static let minWidth: CGFloat = 440
    }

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
            .frame(maxHeight: Metrics.listMaxHeight)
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
        .frame(minWidth: Metrics.minWidth)
        .background(theme.panel)
        #if os(macOS)
        .onExitCommand(perform: onCancel)
        #endif
        // Only the two buttons answer: a swipe or click away would leave the save waiting.
        .interactiveDismissDisabled()
    }
}

/// One question the impact sheet asks: the links a save would break and who waits for the answer.
@MainActor
final class ImpactRequest: Identifiable {
    let breaks: [CompatBreak]
    fileprivate var continuation: CheckedContinuation<Bool, Never>?
    init(breaks: [CompatBreak]) { self.breaks = breaks }
}

/// A window's impact question (VF-42). `ask` suspends the save until the sheet is answered;
/// `cancelPending` (the window disappearing) answers a waiting save with Cancel, so the save
/// queue never hangs on a sheet nobody can answer.
@MainActor @Observable
final class ImpactPrompt {
    var request: ImpactRequest?

    func ask(_ breaks: [CompatBreak]) async -> Bool {
        // A second save asked while one waits cancels the first.
        answer(false)
        return await withCheckedContinuation { (k: CheckedContinuation<Bool, Never>) in
            let r = ImpactRequest(breaks: breaks)
            r.continuation = k
            request = r
        }
    }

    /// Answers the waiting save: true for Save Anyway.
    func answer(_ saveAnyway: Bool) {
        guard let r = request else { return }
        request = nil
        let k = r.continuation
        r.continuation = nil
        k?.resume(returning: saveAnyway)
    }

    func cancelPending() { answer(false) }
}
