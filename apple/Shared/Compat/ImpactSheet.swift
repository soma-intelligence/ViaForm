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

// MARK: - Save As onto a project that has a history

/// What a Save As does with the history the destination project already has (VF-42).
enum HistoryChoice: Equatable {
    /// Keep that history and record this save on top of it, as one more commit on its timeline.
    case keep
    /// Replace it with the history of the project being saved from (destructive, asked twice).
    case replace
    case cancel
}

/// A window's history question. `ask` suspends the save until it is answered; the window
/// disappearing answers Cancel, so the save queue never hangs on a dialog nobody can answer.
@MainActor @Observable
final class HistoryPrompt {
    /// The destination's file name while the question is on screen.
    var project: String?
    /// The second step: the replace is destructive and asked again.
    var confirmingReplace = false
    private var continuation: CheckedContinuation<HistoryChoice, Never>?

    func ask(_ project: String) async -> HistoryChoice {
        answer(.cancel)
        return await withCheckedContinuation { (k: CheckedContinuation<HistoryChoice, Never>) in
            continuation = k
            confirmingReplace = false
            self.project = project
        }
    }

    func answer(_ choice: HistoryChoice) {
        guard let k = continuation else { return }
        continuation = nil
        project = nil
        confirmingReplace = false
        k.resume(returning: choice)
    }

    func cancelPending() { answer(.cancel) }
}

extension View {
    /// The Save As history question, on the Mac and the iPad alike.
    func historyChoiceDialog(_ prompt: HistoryPrompt) -> some View { modifier(HistoryChoiceDialog(prompt: prompt)) }
}

private struct HistoryChoiceDialog: ViewModifier {
    @Bindable var prompt: HistoryPrompt

    /// A dismissal that no button answered (a tap outside, Escape) is Cancel. It is judged on the
    /// next turn of the run loop, after a button's own action has run.
    private func shown(_ step2: Bool) -> Binding<Bool> {
        Binding(
            get: { prompt.project != nil && prompt.confirmingReplace == step2 },
            set: { on in
                guard !on else { return }
                DispatchQueue.main.async {
                    if prompt.project != nil, prompt.confirmingReplace == step2 { prompt.answer(.cancel) }
                }
            })
    }

    func body(content: Content) -> some View {
        let name = prompt.project ?? ""
        content
            .confirmationDialog("\(name) already has a history", isPresented: shown(false), titleVisibility: .visible) {
                Button("Keep History and Add This Save") { prompt.answer(.keep) }
                Button("Replace with This Project's History", role: .destructive) { prompt.confirmingReplace = true }
                Button("Cancel", role: .cancel) { prompt.answer(.cancel) }
            } message: {
                Text("Keep it and this save goes on top as one more version, or replace it with the history of the project you are saving from.")
            }
            .alert("Replace the history of \(name)?", isPresented: shown(true)) {
                Button("Replace", role: .destructive) { prompt.answer(.replace) }
                Button("Cancel", role: .cancel) { prompt.answer(.cancel) }
            } message: {
                Text("Its current history is deleted once the save is in place. This cannot be undone.")
            }
    }
}
