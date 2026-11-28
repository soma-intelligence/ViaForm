#if os(macOS)
import AppKit
import SwiftUI

/// The Make workspace on the Mac, laid out as Fusion's Manufacture workspace (`fusion-desktop.md`
/// 2.12) and its command dialog (1.9): the MAKE ribbon (SETUP, CHECK, PACKAGE, ACTIONS, EXPORT),
/// the Make browser floating over the model, the Build Package dialog on the right, the Checks
/// panel at the bottom and a footer that always says nothing is ordered automatically.
struct MakeWorkspaceMac: View {
    @Environment(\.viaFormTheme) private var theme
    let flow: FlowModel
    let actions: StageActions
    var ribbonLeading: AnyView?
    @Bindable var make: MakeModel
    @State private var showBrowser = true
    @State private var showDialog = false
    @State private var showChecks = false
    @State private var showPrint = false
    @State private var showPart = false
    @State private var selectedPart: String?

    init(flow: FlowModel, actions: StageActions, ribbonLeading: AnyView? = nil) {
        self.flow = flow
        self.actions = actions
        self.ribbonLeading = ribbonLeading
        make = MakeModel.of(actions.model, flow: flow)
    }

    // MARK: What the self test reads

    static let panels = ["SETUP", "CHECK", "PACKAGE", "ACTIONS", "EXPORT"]
    static var footer: String { MakeModel.notice }
    static let runChecksKey = KeyboardShortcut("k", modifiers: [.command, .shift])

    /// The project the window shows, when it is a saved `.viaform`.
    static func project(_ flow: FlowModel) -> URL? {
        guard flow.isProjectFile, let key = flow.documentKey else { return nil }
        return URL(fileURLWithPath: key)
    }

    /// Follows a check's Fix: a stage, the BOM panel or the drawing mode.
    static func route(_ fix: MakeFix, actions: StageActions, design: DesignModel) {
        switch fix {
        case .stage(let w, _): actions.open(w)
        case .bom: actions.showBom()
        case .drawing: actions.open(.design); DrawingModel.of(design).open()
        }
    }

    /// A browser folder's state, as Fusion's CAM browser marks a setup.
    enum RowState: Equatable { case written, stale, error, none }

    struct BrowserRow: Identifiable, Equatable {
        let id: String
        let title: String
        let symbol: String
        let count: Int
        let state: RowState
    }

    /// The Make browser's folders from the last report: Parts, Board, Drawings, Bill of
    /// Materials, Assembly Guide, Manifest.
    static func rows(_ m: MakeModel, stale: Bool) -> [BrowserRow] {
        let r = m.report
        let files = r?.files.map(\.path) ?? []
        func state(_ area: String, prefix: String) -> RowState {
            if r?.checks.contains(where: { $0.area == area && $0.severity == .error }) == true { return .error }
            guard r != nil, m.bundle != nil, files.contains(where: { $0.hasPrefix(prefix) }) else { return r == nil ? .none : .stale }
            return stale ? .stale : .written
        }
        return [
            BrowserRow(id: "parts", title: String(localized: "Parts"), symbol: "cube", count: r?.parts.count ?? 0, state: state("print", prefix: "parts/")),
            BrowserRow(id: "board", title: String(localized: "Gerber"), symbol: "cpu", count: files.filter { $0.hasPrefix("board/gerber/") }.count, state: state("board", prefix: "board/")),
            BrowserRow(id: "drawings", title: String(localized: "Drawings"), symbol: "doc.richtext", count: files.filter { $0.hasPrefix("drawings/") }.count, state: state("drawing", prefix: "drawings/")),
            BrowserRow(id: "bom", title: String(localized: "Bill of Materials"), symbol: "list.bullet.rectangle", count: r?.coverage?.bought_lines ?? 0, state: state("bom", prefix: "bom.csv")),
            BrowserRow(id: "guide", title: String(localized: "Assembly Guide"), symbol: "book.pages", count: files.filter { $0.hasPrefix("guide/") }.count, state: state("guide", prefix: "guide/")),
            BrowserRow(id: "manifest", title: String(localized: "Manifest"), symbol: "checkmark.seal", count: files.isEmpty ? 0 : 1, state: state("output", prefix: "manifest.json")),
        ]
    }

    private var project: URL? { Self.project(flow) }
    private var edited: Bool { ProjectFiles.context(for: actions.model).map(ProjectFiles.isEdited) ?? true }

    var body: some View {
        let f = theme.fusion
        VStack(spacing: 0) {
            ribbon
            ZStack(alignment: .topTrailing) {
                DesignCanvas(model: actions.model, pcb: actions.pcb, flow: flow, workspace: .make, actions: actions,
                             dialogInInspector: false,
                             fusion: FusionCanvasChrome(browser: showBrowser ? AnyView(FusionBrowserPanel(shown: $showBrowser) { browser }) : nil,
                                                        status: statusText))
                if showDialog {
                    buildDialog
                        .padding(.top, FusionTokens.cube + 20)
                        .padding(.trailing, VFSpace.m)
                } else if showPrint || showPart {
                    settingsDialog
                        .padding(.top, FusionTokens.cube + 20)
                        .padding(.trailing, VFSpace.m)
                }
            }
            if showChecks {
                Rectangle().fill(f.line).frame(height: 1)
                checksPanel.frame(height: 220)
            }
            footer
        }
        .background(f.canvas)
        .onAppear {
            make.load(project: project)
            // `--make-checks` (screenshots): run the checks and show the panel at launch.
            if ProcessInfo.processInfo.arguments.contains("--make-checks") { showChecks = true; runChecks() }
        }
        .onChange(of: flow.documentKey) { _, _ in
            make.load(project: project)
            if ProcessInfo.processInfo.arguments.contains("--make-checks") { showChecks = true; runChecks() }
        }
        .onChange(of: make.lastMode) { _, mode in
            if (mode == "check" || mode == "build"), make.errorCount > 0 { showChecks = true }
        }
    }

    // MARK: Ribbon

    private var ribbon: some View {
        let f = theme.fusion
        return HStack(alignment: .center, spacing: 0) {
            if let ribbonLeading { ribbonLeading }
            VStack(alignment: .leading, spacing: 0) {
                FusionTabs(tabs: ["MAKE"], tab: .constant("MAKE"))
                HStack(spacing: 0) {
                    panel("SETUP", [
                        item("printer", String(localized: "Print Settings")) { showPrint = true; showPart = false; showDialog = false },
                        item("slider.horizontal.3", String(localized: "Part Settings"), disabled: selectedPart == nil ? String(localized: "Select a part in the browser first") : nil) {
                            showPart = true; showPrint = false; showDialog = false
                        },
                    ])
                    rule
                    panel("CHECK", [
                        item("checklist", String(localized: "Run Checks"), key: Self.runChecksKey,
                             disabled: make.isRunning ? String(localized: "A Make job is running") : nil) { runChecks() },
                    ])
                    rule
                    panel("PACKAGE", [
                        item("shippingbox", String(localized: "Build Package")) { showDialog = true; showPrint = false; showPart = false },
                    ])
                    rule
                    panel("ACTIONS", [
                        item("checkmark.seal", String(localized: "Verify Bundle"), disabled: make.isRunning ? String(localized: "A Make job is running") : nil) { verify() },
                        item("folder", String(localized: "Reveal in Finder"), disabled: make.bundle == nil ? String(localized: "Build the bundle first") : nil) {
                            if let b = make.bundle { NSWorkspace.shared.activateFileViewerSelecting([b]) }
                        },
                        item("doc.zipper", String(localized: "Export as Zip"), disabled: make.isRunning ? String(localized: "A Make job is running") : nil) {
                            make.settings.outputs.zip = true
                            showDialog = true
                        },
                    ])
                    rule
                    panel("EXPORT", [
                        item("square.and.arrow.up", String(localized: "Export Design"),
                             disabled: actions.model.snapshot.bodies.isEmpty ? String(localized: "The design has no body yet. Model a part in Design first.") : nil) { actions.run("make.export") },
                        item("list.bullet.rectangle", String(localized: "Bill of Materials")) { actions.run("make.bom") },
                        item("cpu", String(localized: "Export KiCad Board"), disabled: actions.unavailableReason("make.kicad")) { actions.run("make.kicad") },
                    ])
                    Spacer(minLength: 0)
                }
                .frame(height: FusionTokens.panelRow)
            }
        }
        .frame(height: FusionTokens.ribbonHeight)
        .background(f.surface)
        .overlay(alignment: .bottom) { Rectangle().fill(f.lineSoft).frame(height: 1) }
        .vfEngineGate()
    }

    private var rule: some View { Rectangle().fill(theme.fusion.line).frame(width: 1, height: 44) }

    private struct Item: Identifiable {
        let symbol: String
        let title: String
        var key: KeyboardShortcut?
        var disabled: String?
        let action: () -> Void
        var id: String { title }
    }

    private func item(_ symbol: String, _ title: String, key: KeyboardShortcut? = nil, disabled: String? = nil, _ action: @escaping () -> Void) -> Item {
        Item(symbol: symbol, title: title, key: key, disabled: disabled, action: action)
    }

    private func panel(_ name: String, _ items: [Item]) -> some View {
        let f = theme.fusion
        return VStack(spacing: 2) {
            HStack(spacing: 1) {
                ForEach(items) { i in
                    Button(action: i.action) {
                        Image(systemName: i.symbol)
                            .symbolRenderingMode(.palette)
                            .foregroundStyle(f.iconTint, f.inkSoft)
                            .font(VFFont.glyph(FusionTokens.icon))
                            .frame(width: FusionTokens.iconCell.width, height: FusionTokens.iconCell.height)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .keyboardShortcut(i.key)
                    .help(i.disabled.map { "\(i.title)\n\($0)" } ?? i.title)
                    .accessibilityLabel(i.title)
                    .vfDisabled(i.disabled != nil, reason: i.disabled ?? "")
                }
            }
            Menu {
                ForEach(items) { i in
                    Button { i.action() } label: { Label(i.title, systemImage: i.symbol) }.disabled(i.disabled != nil)
                }
            } label: {
                FusionLegend(text: name)
            }
            .menuStyle(.button).buttonStyle(.plain)
            .menuIndicator(.hidden)
            .fixedSize()
        }
        .padding(.horizontal, 5)
        .frame(height: FusionTokens.panelRow)
    }

    // MARK: Browser

    private var browser: some View {
        let stale = make.isStale(project: project)
        return List {
            DisclosureGroup(isExpanded: .constant(true)) {
                ForEach(Self.rows(make, stale: stale)) { r in
                    if r.id == "parts" {
                        DisclosureGroup {
                            ForEach(make.report?.parts ?? [], id: \.key) { p in
                                Button {
                                    selectedPart = p.key
                                    actions.model.selectedBodies = Set(p.bodies)
                                } label: {
                                    Label("\(p.key) x\(p.qty)", systemImage: processSymbol(p.process))
                                        .fontWeight(selectedPart == p.key ? .semibold : .regular)
                                }
                                .buttonStyle(.plain)
                                .accessibilityAddTraits(selectedPart == p.key ? .isSelected : [])
                            }
                        } label: { browserRow(r) }
                    } else {
                        browserRow(r)
                    }
                }
            } label: {
                Label(String(localized: "Make"), systemImage: "shippingbox")
            }
        }
        .listStyle(.sidebar)
        .frame(height: 260)
    }

    private func processSymbol(_ p: String) -> String {
        switch p {
        case "print": "printer"
        case "machine": "gearshape"
        case "buy": "cart"
        default: "questionmark.circle"
        }
    }

    private func browserRow(_ r: BrowserRow) -> some View {
        HStack(spacing: VFSpace.xs) {
            Label(r.count > 0 ? "\(r.title) \(r.count)" : r.title, systemImage: r.symbol)
            Spacer(minLength: 0)
            switch r.state {
            case .written:
                Image(systemName: "checkmark.circle.fill").foregroundStyle(.green).accessibilityLabel(String(localized: "Written"))
            case .stale:
                Image(systemName: "exclamationmark.circle.fill").foregroundStyle(.orange).accessibilityLabel(String(localized: "Needs build"))
                    .help(String(localized: "Needs build: the project changed since the last report"))
            case .error:
                Image(systemName: "xmark.octagon.fill").foregroundStyle(.red).accessibilityLabel(String(localized: "Has an error"))
            case .none:
                EmptyView()
            }
        }
    }

    // MARK: Build Package dialog

    private var buildDialog: some View {
        let f = theme.fusion
        let out = project.map(make.output(for:))
        return VStack(alignment: .leading, spacing: 0) {
            FusionCardHeader(title: String(localized: "Build Package"), folded: .constant(false), close: { showDialog = false })
            VStack(alignment: .leading, spacing: VFSpace.s) {
                FusionSection(title: "Output")
                HStack {
                    Text(out?.lastPathComponent ?? String(localized: "Next to the saved project")).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 4)
                    Button(String(localized: "Choose…")) { chooseFolder() }.controlSize(.small)
                }
                FusionSection(title: "Include")
                Toggle(String(localized: "STEP per part"), isOn: $make.settings.outputs.step)
                Toggle(String(localized: "3MF per printed part"), isOn: $make.settings.outputs.threeMF)
                Toggle(String(localized: "Board files"), isOn: $make.settings.outputs.board)
                Toggle(String(localized: "Drawings"), isOn: $make.settings.outputs.drawings)
                Toggle(String(localized: "Bill of Materials"), isOn: $make.settings.outputs.bom)
                Toggle(String(localized: "Assembly Guide"), isOn: $make.settings.outputs.guide)
                Toggle(String(localized: "Zip"), isOn: $make.settings.outputs.zip)
                LabeledContent(String(localized: "Build date"), value: MakeModel.builtOn())
                HStack(spacing: VFSpace.m) {
                    Label("\(make.errorCount)", systemImage: "xmark.octagon.fill").foregroundStyle(make.errorCount > 0 ? .red : f.inkSoft)
                        .accessibilityLabel(String(localized: "\(make.errorCount) errors"))
                    Label("\(make.warningCount)", systemImage: "exclamationmark.triangle.fill").foregroundStyle(make.warningCount > 0 ? .orange : f.inkSoft)
                        .accessibilityLabel(String(localized: "\(make.warningCount) warnings"))
                    if make.report == nil { Text(String(localized: "Not checked yet")).foregroundStyle(f.inkSoft) }
                }
                if let r = make.running {
                    HStack {
                        ProgressView(value: r.total > 0 ? Double(r.done) / Double(r.total) : 0)
                        Button(String(localized: "Stop")) { make.stop() }
                            .keyboardShortcut(".", modifiers: .command)
                            .controlSize(.small)
                    }
                    Text(r.label).font(FusionTokens.caption).foregroundStyle(f.inkSoft)
                }
                if let msg = make.message {
                    Text(msg).font(FusionTokens.caption).foregroundStyle(make.messageIsError ? .red : f.inkSoft)
                }
            }
            .font(FusionTokens.row)
            .toggleStyle(.checkbox)
            .padding(VFSpace.s)
            Rectangle().fill(f.line).frame(height: 1)
            HStack {
                Spacer()
                Button(make.buildTitle(project: project, edited: edited)) { build() }
                    .buttonStyle(.borderedProminent)
                    .vfDisabled(make.buildBlockedReason != nil, reason: make.buildBlockedReason ?? "")
                Button(String(localized: "Cancel")) { showDialog = false }
                    .keyboardShortcut(.cancelAction)
            }
            .controlSize(.small)
            .padding(VFSpace.s)
        }
        .frame(width: FusionTokens.dialogWidth)
        .background(f.card)
        .overlay(Rectangle().strokeBorder(f.line, lineWidth: 1))
        .onAppear { if make.report == nil && project != nil { runChecks() } }
    }

    // MARK: Print and Part Settings

    private var settingsDialog: some View {
        let f = theme.fusion
        return VStack(alignment: .leading, spacing: 0) {
            FusionCardHeader(title: showPart ? String(localized: "Part Settings") : String(localized: "Print Settings"),
                             folded: .constant(false), close: { showPrint = false; showPart = false })
            Form {
                if showPart, let key = selectedPart {
                    partFields(key)
                } else {
                    TextField(String(localized: "Printer"), text: $make.settings.printer)
                    number(String(localized: "Bed X (mm)"), $make.settings.bedMM[0])
                    number(String(localized: "Bed Y (mm)"), $make.settings.bedMM[1])
                    number(String(localized: "Bed Z (mm)"), $make.settings.bedMM[2])
                    number(String(localized: "Nozzle (mm)"), $make.settings.nozzleMM)
                    number(String(localized: "Layer (mm)"), $make.settings.layerMM)
                    TextField(String(localized: "Material"), text: $make.settings.material)
                    number(String(localized: "Overhang (°)"), $make.settings.overhangDeg)
                    number(String(localized: "Minimum wall (mm)"), Binding(get: { make.settings.minWallMM ?? 2 * make.settings.nozzleMM },
                                                                            set: { make.settings.minWallMM = $0 }))
                }
            }
            .formStyle(.columns)
            .font(FusionTokens.row)
            .controlSize(.small)
            .padding(VFSpace.s)
            Rectangle().fill(f.line).frame(height: 1)
            HStack {
                Spacer()
                Button(String(localized: "OK")) { showPrint = false; showPart = false; runChecks() }.buttonStyle(.borderedProminent)
            }
            .controlSize(.small)
            .padding(VFSpace.s)
        }
        .frame(width: FusionTokens.dialogWidth)
        .background(f.card)
        .overlay(Rectangle().strokeBorder(f.line, lineWidth: 1))
    }

    @ViewBuilder private func partFields(_ key: String) -> some View {
        let p = Binding(get: { make.settings.parts[key] ?? MakePartSettings() }, set: { make.settings.parts[key] = $0 })
        Text(key).font(FusionTokens.row.weight(.semibold))
        Picker(String(localized: "Process"), selection: Binding(get: { p.wrappedValue.process ?? "print" }, set: { p.wrappedValue.process = $0 })) {
            Text(String(localized: "Printed")).tag("print")
            Text(String(localized: "Machined")).tag("machine")
            Text(String(localized: "Bought")).tag("buy")
        }
        TextField(String(localized: "Material"), text: Binding(get: { p.wrappedValue.material ?? make.settings.material }, set: { p.wrappedValue.material = $0 }))
        number(String(localized: "Nozzle (mm)"), Binding(get: { p.wrappedValue.nozzleMM ?? make.settings.nozzleMM }, set: { p.wrappedValue.nozzleMM = $0 }))
        Picker(String(localized: "Orientation"), selection: Binding(get: { p.wrappedValue.orientation ?? "print_face" }, set: { p.wrappedValue.orientation = $0 })) {
            Text(String(localized: "Print Face")).tag("print_face")
            Text(String(localized: "As Modelled")).tag("as_modelled")
        }
    }

    private func number(_ title: String, _ value: Binding<Double>) -> some View {
        TextField(title, value: value, format: .number.precision(.fractionLength(0...3)))
    }

    // MARK: Checks panel and footer

    private var checksPanel: some View {
        let f = theme.fusion
        return VStack(spacing: 0) {
            HStack {
                Text("CHECKS").font(FusionTokens.header).foregroundStyle(f.inkSoft)
                Spacer()
                Button { showChecks = false } label: { Image(systemName: "xmark") }
                    .buttonStyle(.plain).foregroundStyle(f.inkSoft)
                    .accessibilityLabel(String(localized: "Close Checks"))
            }
            .padding(.horizontal, VFSpace.s)
            .frame(height: FusionTokens.browserHeader)
            .background(f.surface)
            MakeChecksList(checks: make.report?.checks ?? []) { c in
                make.open(c) { Self.route($0, actions: actions, design: actions.model) }
            }
        }
        .background(f.card)
    }

    private var footer: some View {
        let f = theme.fusion
        return HStack(spacing: VFSpace.xs) {
            Image(systemName: "info.circle").accessibilityHidden(true)
            Text(Self.footer)
            Spacer()
            if !showChecks, make.report != nil {
                Button(String(localized: "Checks (\(make.errorCount) errors, \(make.warningCount) warnings)")) { showChecks = true }
                    .buttonStyle(.plain)
            }
        }
        .font(FusionTokens.caption)
        .foregroundStyle(f.inkSoft)
        .padding(.horizontal, VFSpace.s)
        .frame(height: FusionTokens.bottomBar + 4)
        .background(f.surface)
        .overlay(alignment: .top) { Rectangle().fill(f.line).frame(height: 1) }
    }

    private var statusText: String {
        if let r = make.running { return "\(r.label) \(r.done)/\(r.total)" }
        guard let r = make.report else { return String(localized: "Not checked yet") }
        return String(localized: "\(r.errors) errors | \(r.warnings) warnings")
    }

    // MARK: Actions

    private func runChecks() {
        guard let project else {
            make.message = String(localized: "Save the project to run the Make checks")
            make.messageIsError = true
            showDialog = true
            return
        }
        make.runChecks(project: project)
    }

    private func build() {
        let design = actions.model
        Task {
            await make.build(project: project, edited: edited) {
                await withCheckedContinuation { (k: CheckedContinuation<URL?, Never>) in
                    FileActions.save(design) { ok in k.resume(returning: ok ? Self.project(flow) : nil) }
                }
            }
        }
    }

    private func verify() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.prompt = String(localized: "Verify")
        panel.message = String(localized: "Choose a Make bundle folder")
        if let b = make.bundle { panel.directoryURL = b.deletingLastPathComponent() }
        if panel.runModal() == .OK, let url = panel.url { make.verifyBundle(url) }
    }

    private func chooseFolder() {
        let panel = NSSavePanel()
        panel.canCreateDirectories = true
        panel.prompt = String(localized: "Choose")
        panel.nameFieldStringValue = project.map { MakeModel.defaultOutput(for: $0).lastPathComponent } ?? "make"
        if let p = project { panel.directoryURL = p.deletingLastPathComponent() }
        if panel.runModal() == .OK, let url = panel.url { make.outputFolder = url }
    }
}
#endif
