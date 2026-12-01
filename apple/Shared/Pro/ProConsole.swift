import SwiftUI

/// Every engine command with its schema, a JSON params editor and the reply. Also the fallback
/// screen for tools whose dedicated screen lists the commands it covers.
struct ProCommandList: View {
    /// Command id prefixes to show (e.g. ["gdt."]); empty shows all.
    let prefixes: [String]
    var tool: ProTool? = nil
    @State private var commands: [ProEngine.Command] = []
    @State private var filter = ""

    var body: some View {
        List {
            ForEach(shown) { c in
                NavigationLink(value: c) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(c.id).font(.system(.body, design: .monospaced))
                        if !c.summary.isEmpty {
                            Text(c.summary).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                        }
                    }
                }
            }
        }
        .searchable(text: $filter)
        .navigationDestination(for: ProEngine.Command.self) { ProCommandRunner(command: $0) }
        .overlay {
            if commands.isEmpty { ContentUnavailableView("No commands", systemImage: "terminal") }
        }
        .task { commands = ProEngine.commands() }
    }

    private var shown: [ProEngine.Command] {
        commands.filter { c in
            (prefixes.isEmpty || prefixes.contains { c.id.hasPrefix($0) })
                && (filter.isEmpty || c.id.localizedCaseInsensitiveContains(filter)
                    || c.summary.localizedCaseInsensitiveContains(filter))
        }
    }
}

struct ProCommandRunner: View {
    let command: ProEngine.Command
    @State private var params = "{}"
    @State private var reply: Result<String, ProEngine.Failure>?

    var body: some View {
        Form {
            if !command.summary.isEmpty { Section { Text(command.summary) } }
            Section("Params") {
                TextEditor(text: $params)
                    .font(.system(.caption, design: .monospaced))
                    .frame(minHeight: 120)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                ProRunButton("Run") { reply = await ProEngine.callText(command.id, params) }
            }
            if let reply {
                Section("Reply") {
                    switch reply {
                    case .success(let s):
                        Text(s).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                    case .failure(let f):
                        Text("\(f.code): \(f.message)").foregroundStyle(.red).textSelection(.enabled)
                    }
                }
            }
            Section("Input schema") {
                Text(command.input).font(.system(.caption2, design: .monospaced)).textSelection(.enabled)
            }
            Section("Output schema") {
                Text(command.output).font(.system(.caption2, design: .monospaced)).textSelection(.enabled)
            }
        }
        .navigationTitle(command.id)
    }
}
