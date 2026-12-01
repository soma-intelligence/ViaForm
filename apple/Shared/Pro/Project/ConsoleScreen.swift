import SwiftUI
import ViaFormFFI

/// One engine command as `vf_pro_schemas()` lists it, with its tested example params.
struct ConsoleCommand: Identifiable, Hashable {
    let id: String
    let domain: String
    let summary: String
    let input: String
    let output: String
    /// Pretty JSON of the schema `example`, nil when the command has none.
    let example: String?

    /// Reads every command from the engine, sorted by id. Example paths under /tmp are moved
    /// to the app's temporary folder so they also work on iPad.
    static func load() -> [ConsoleCommand] {
        guard let p = vf_pro_schemas() else { return [] }
        defer { sc_string_free(p) }
        guard let obj = try? JSONSerialization.jsonObject(with: Data(String(cString: p).utf8)) as? [String: Any]
        else { return [] }
        let root = (obj["ok"] as? [String: Any]) ?? obj
        let list = root["commands"] as? [[String: Any]] ?? []
        let tmp = FileManager.default.temporaryDirectory.path
        return list.compactMap { c in
            guard let id = c["id"] as? String else { return nil }
            return ConsoleCommand(
                id: id,
                domain: c["domain"] as? String ?? String(id.split(separator: ".").first ?? ""),
                summary: c["summary"] as? String ?? "",
                input: c["input"].map(ProEngine.pretty) ?? "{}",
                output: c["output"].map(ProEngine.pretty) ?? "{}",
                example: c["example"].map { ProEngine.pretty(relocate($0, tmp: tmp)) })
        }.sorted { $0.id < $1.id }
    }

    private static func relocate(_ v: Any, tmp: String) -> Any {
        switch v {
        case let s as String where s.hasPrefix("/tmp/"):
            return (tmp as NSString).appendingPathComponent(String(s.dropFirst(5)))
        case let d as [String: Any]:
            return d.mapValues { relocate($0, tmp: tmp) }
        case let a as [Any]:
            return a.map { relocate($0, tmp: tmp) }
        default:
            return v
        }
    }
}

/// Console: every engine command, filtered by domain and text, each with a runner whose params
/// start from the command's tested example.
struct ConsoleScreen: View {
    @State private var commands: [ConsoleCommand] = []
    @State private var loaded = false
    @State private var domain: ProDomain?
    @State private var filter = ""

    var body: some View {
        List {
            Section {
                ForEach(shown) { c in
                    NavigationLink(value: c) {
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text(c.id).font(.system(.body, design: .monospaced))
                                if c.example != nil {
                                    Image(systemName: "text.badge.checkmark")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                        .help("Has example params")
                                }
                            }
                            if !c.summary.isEmpty {
                                Text(c.summary).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                            }
                        }
                    }
                }
            } header: {
                DomainChips(selection: $domain, counts: counts)
                    .textCase(nil)
                    .padding(.bottom, 4)
            } footer: {
                if !shown.isEmpty { Text("\(shown.count) commands") }
            }
        }
        .searchable(text: $filter, prompt: "Command or summary")
        .navigationDestination(for: ConsoleCommand.self) { ConsoleRunner(command: $0) }
        .overlay {
            if loaded && commands.isEmpty {
                ContentUnavailableView("No commands", systemImage: "terminal",
                                       description: Text("The engine did not list any command."))
            } else if loaded && shown.isEmpty {
                ContentUnavailableView.search(text: filter)
            }
        }
        .task {
            commands = ConsoleCommand.load()
            loaded = true
        }
    }

    private var counts: [ProDomain: Int] {
        Dictionary(grouping: commands, by: \.domain).reduce(into: [:]) { out, kv in
            if let d = ProDomain(rawValue: kv.key) { out[d] = kv.value.count }
        }
    }

    private var shown: [ConsoleCommand] {
        commands.filter { c in
            (domain == nil || c.domain == domain?.rawValue)
                && (filter.isEmpty || c.id.localizedCaseInsensitiveContains(filter)
                    || c.summary.localizedCaseInsensitiveContains(filter))
        }
    }
}

private struct DomainChips: View {
    @Binding var selection: ProDomain?
    let counts: [ProDomain: Int]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                chip("All", count: counts.values.reduce(0, +), on: selection == nil) { selection = nil }
                ForEach(ProDomain.allCases) { d in
                    chip(d.title, count: counts[d] ?? 0, on: selection == d) {
                        selection = selection == d ? nil : d
                    }
                }
            }
            .padding(.vertical, 2)
        }
    }

    private func chip(_ title: LocalizedStringKey, count: Int, on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Text(title)
                Text("\(count)").foregroundStyle(on ? Color.white.opacity(0.8) : Color.secondary)
            }
            .font(.callout)
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(on ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.fill.tertiary), in: Capsule())
            .foregroundStyle(on ? Color.white : Color.primary)
        }
        .buttonStyle(.plain)
    }
}

/// Runs one command: params editor prefilled with the example, the reply, and the schemas.
struct ConsoleRunner: View {
    let command: ConsoleCommand
    @State private var params: String
    @State private var reply: Result<String, ProEngine.Failure>?
    @State private var elapsed: Duration?

    init(command: ConsoleCommand) {
        self.command = command
        _params = State(initialValue: command.example ?? "{}")
    }

    var body: some View {
        Form {
            Section {
                if !command.summary.isEmpty { Text(command.summary) }
                LabeledContent("Domain", value: command.domain)
            }
            Section {
                TextEditor(text: $params)
                    .font(.system(.caption, design: .monospaced))
                    .frame(minHeight: 140)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                HStack {
                    if let example = command.example {
                        Button("Example", systemImage: "arrow.counterclockwise") { params = example }
                            .disabled(params == example)
                            .help("Reset to the tested example")
                    }
                    Button("Clear", systemImage: "xmark") { params = "{}" }
                    Spacer()
                    ProRunButton("Run") {
                        let start = ContinuousClock.now
                        reply = await ProEngine.callText(command.id, params)
                        elapsed = ContinuousClock.now - start
                    }
                    .keyboardShortcut(.return, modifiers: .command)
                }
                .buttonStyle(.bordered)
                .lineLimit(1)
            } header: {
                Text("Params")
            } footer: {
                Text(command.example == nil ? "This command has no example: params start empty." : "Prefilled with the command's tested example.")
            }
            if let reply {
                Section {
                    switch reply {
                    case .success(let s):
                        ScrollView(.horizontal) {
                            Text(s).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                        }
                    case .failure(let f):
                        Label("\(f.code): \(f.message)", systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.red)
                            .textSelection(.enabled)
                    }
                } header: {
                    HStack {
                        Text("Reply")
                        Spacer()
                        if let elapsed {
                            Text(elapsed, format: .units(allowed: [.seconds, .milliseconds], width: .abbreviated))
                                .monospacedDigit()
                        }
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
        .formStyle(.grouped)
        .navigationTitle(command.id)
    }
}
