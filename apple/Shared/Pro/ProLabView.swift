import SwiftUI

/// Pro Lab: the pro tools (real to virtual, generative, mechanical, electronics, project) over
/// the pro engine. A window on the Mac, a full-screen sheet on iPad.
struct ProLabView: View {
    @State private var selection: ProTool? = .measure
    @Environment(\.dismiss) private var dismiss
    var showsClose = false

    var body: some View {
        NavigationSplitView {
            List(selection: $selection) {
                ForEach(ProDomain.allCases) { domain in
                    Section(domain.title) {
                        ForEach(domain.tools) { tool in
                            Label(tool.title, systemImage: tool.symbol).tag(tool)
                        }
                    }
                }
            }
            .navigationTitle("Pro Lab")
            #if os(macOS)
            .navigationSplitViewColumnWidth(min: 200, ideal: 230)
            #endif
            .toolbar {
                if showsClose {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Close") { dismiss() }
                    }
                }
            }
        } detail: {
            if let tool = selection {
                NavigationStack {
                    tool.screen
                        .navigationTitle(tool.title)
                        #if os(iOS)
                        .navigationBarTitleDisplayMode(.inline)
                        #endif
                }
                .id(tool)
            } else {
                ContentUnavailableView("Pick a tool", systemImage: "wrench.and.screwdriver")
            }
        }
    }
}

/// Shared building blocks for the tool screens.
struct ProRunButton: View {
    let title: LocalizedStringKey
    let action: () async -> Void
    @State private var running = false

    init(_ title: LocalizedStringKey, action: @escaping () async -> Void) {
        self.title = title
        self.action = action
    }

    var body: some View {
        Button {
            running = true
            Task { await action(); running = false }
        } label: {
            HStack(spacing: 6) {
                if running { ProgressView().controlSize(.small) }
                Text(title)
            }
        }
        .buttonStyle(.borderedProminent)
        .disabled(running)
    }
}

/// Shows an engine reply: an error in red, or the value as JSON.
struct ProResultView: View {
    let result: Result<Any, ProEngine.Failure>?

    var body: some View {
        switch result {
        case .none:
            EmptyView()
        case .failure(let f)?:
            Label(f.message.isEmpty ? f.code : "\(f.code): \(f.message)", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.red)
                .textSelection(.enabled)
        case .success(let v)?:
            ScrollView(.horizontal) {
                Text(ProEngine.pretty(v))
                    .font(.system(.caption, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}

/// A labelled number field for tool forms.
struct ProNumberField: View {
    let label: LocalizedStringKey
    @Binding var value: Double
    var unit: String = ""

    var body: some View {
        LabeledContent {
            HStack(spacing: 4) {
                TextField("", value: $value, format: .number)
                    .multilineTextAlignment(.trailing)
                    #if os(iOS)
                    .keyboardType(.decimalPad)
                    #endif
                    .frame(minWidth: 56, maxWidth: 120)
                if !unit.isEmpty { Text(unit).foregroundStyle(.secondary).fixedSize() }
            }
        } label: {
            // Wrap a long label rather than truncate it on a phone.
            Text(label).fixedSize(horizontal: false, vertical: true)
        }
    }
}
