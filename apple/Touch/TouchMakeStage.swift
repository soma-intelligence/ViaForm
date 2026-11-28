#if os(iOS)
import SwiftUI
import UniformTypeIdentifiers

/// The iPad Make stage in Shapr3D's grammar (`shapr3d-ipad.md` 2.8 and 7.1): Package, Checks,
/// Print Settings and Verify in the tool column on the left; the stage card on the right with
/// the bundle's inputs, the last report, the running job with Stop and a chip that always says
/// nothing is ordered automatically. Package opens a sheet laid out as Shapr3D's Export sheet:
/// the outputs on the left, each output's options on the right, Export at the top, blocked only
/// by errors; the bundle goes out as a zip through Files or the share sheet (AirDrop to the Mac).
@MainActor
@Observable
final class TouchMakeState {
    enum Sheet: String, Identifiable {
        case package, checks, settings, verify
        var id: String { rawValue }
    }
    var sheet: Sheet?

    private final class Slot {
        weak var design: DesignModel?
        let state: TouchMakeState
        init(_ d: DesignModel, _ s: TouchMakeState) { design = d; state = s }
    }
    private static var registry: [ObjectIdentifier: Slot] = [:]

    static func of(_ design: DesignModel) -> TouchMakeState {
        registry = registry.filter { $0.value.design != nil }
        if let s = registry[ObjectIdentifier(design)] { return s.state }
        let s = TouchMakeState()
        registry[ObjectIdentifier(design)] = Slot(design, s)
        return s
    }
}

@MainActor
enum TouchMake {
    /// The tool column's tiles, top to bottom.
    static let tools: [(id: TouchMakeState.Sheet, title: String, symbol: String)] = [
        (.package, String(localized: "Package"), "shippingbox"),
        (.checks, String(localized: "Checks"), "checklist"),
        (.settings, String(localized: "Print Settings"), "printer"),
        (.verify, String(localized: "Verify"), "checkmark.seal"),
    ]
    static var chip: String { MakeModel.notice }

    /// The outputs of the Export sheet's left list.
    static let outputs: [(id: String, title: String, symbol: String)] = [
        ("step", String(localized: "STEP"), "cube"),
        ("three_mf", String(localized: "3MF"), "printer"),
        ("board", String(localized: "Board"), "cpu"),
        ("drawings", String(localized: "Drawings"), "doc.richtext"),
        ("bom", String(localized: "Bill of Materials"), "list.bullet.rectangle"),
        ("guide", String(localized: "Assembly Guide"), "book.pages"),
    ]

    static func project(_ flow: FlowModel) -> URL? {
        guard flow.isProjectFile, let key = flow.documentKey else { return nil }
        return URL(fileURLWithPath: key)
    }

    /// Saves the project of `design`'s window at its path, else as `<name>.viaform` in Documents.
    @MainActor static func save(design: DesignModel, flow: FlowModel) async -> URL? {
        guard let c = ProjectFiles.context(for: design) else { return nil }
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        let name = design.snapshot.name.replacingOccurrences(of: "/", with: "-")
        let url = project(flow) ?? docs.appendingPathComponent("\(name.isEmpty ? "Untitled" : name).\(ProjectFiles.projectExtension)")
        return await ProjectFiles.save(url, in: c) ? url : nil
    }

    /// The iPad writes bundles into the app's Documents folder (shown in Files).
    static func output(for project: URL) -> URL {
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        return docs.appendingPathComponent(MakeModel.defaultOutput(for: project).lastPathComponent, isDirectory: true)
    }
}

/// The left column on the Make stage.
struct TouchMakeTools: View {
    @Environment(\.viaFormTheme) private var theme
    let design: DesignModel

    var body: some View {
        let state = TouchMakeState.of(design)
        VStack(spacing: VFSpace.s) {
            ForEach(TouchMake.tools, id: \.id) { t in
                Button { state.sheet = t.id } label: {
                    VStack(spacing: 4) {
                        Image(systemName: t.symbol).font(VFFont.glyph(20))
                        Text(t.title).font(VFFont.small).multilineTextAlignment(.center).lineLimit(2)
                    }
                    .foregroundStyle(theme.ink)
                    .frame(width: 72, height: 64)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.vfTouch)
                .accessibilityLabel(t.title)
            }
        }
        .padding(VFSpace.s)
        .vfSurface(.panel)
    }
}

/// The right card on the Make stage, and the sheets the tool column opens.
struct TouchMakeStage: View {
    @Environment(\.viaFormTheme) private var theme
    let design: DesignModel
    let flow: FlowModel
    let open: (Workspace) -> Void
    let export: (ExportKind) -> Void
    let showBom: () -> Void
    @Bindable private var make: MakeModel
    @Bindable private var state: TouchMakeState
    @State private var exporting = false
    @State private var picking = false

    init(design: DesignModel, flow: FlowModel, open: @escaping (Workspace) -> Void, export: @escaping (ExportKind) -> Void,
         showBom: @escaping () -> Void) {
        self.design = design
        self.flow = flow
        self.open = open
        self.export = export
        self.showBom = showBom
        make = MakeModel.of(design, flow: flow)
        state = TouchMakeState.of(design)
    }

    private var project: URL? { TouchMake.project(flow) }
    private var edited: Bool { ProjectFiles.context(for: design).map(ProjectFiles.isEdited) ?? true }

    var body: some View {
        VStack(alignment: .trailing, spacing: VFSpace.s) {
            noticeChip
            TouchMakeInspector(flow: flow, open: open)
            if let r = make.running { progress(r) }
            if make.report != nil || make.message != nil { summary }
        }
        .onAppear {
            load()
            // `--make-package` (screenshots): the Package sheet opens with the stage.
            if ProcessInfo.processInfo.arguments.contains("--make-package") { state.sheet = .package }
        }
        .onChange(of: flow.documentKey) { _, _ in load() }
        .sheet(item: $state.sheet) { s in
            NavigationStack { sheet(s) }
        }
        .fileExporter(isPresented: $exporting, item: make.zipFile ?? URL(fileURLWithPath: "/dev/null"), contentTypes: [.zip],
                      defaultFilename: make.zipFile?.lastPathComponent) { _ in }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.folder]) { r in
            if case .success(let url) = r {
                let scoped = url.startAccessingSecurityScopedResource()
                make.verifyBundle(url)
                if scoped { Task { await make.waitIdle(); url.stopAccessingSecurityScopedResource() } }
            }
        }
    }

    private func load() {
        make.load(project: project)
        if let p = project, make.outputFolder == nil { make.outputFolder = TouchMake.output(for: p) }
    }

    private var noticeChip: some View {
        Label(TouchMake.chip, systemImage: "info.circle")
            .font(VFFont.small)
            .foregroundStyle(theme.inkSecondary)
            .padding(.horizontal, 12)
            .frame(minHeight: 30)
            .background(Capsule().fill(theme.panel))
            .overlay(Capsule().strokeBorder(theme.hairline, lineWidth: 1))
            .accessibilityAddTraits(.isStaticText)
    }

    private func progress(_ r: (label: String, done: Int, total: Int)) -> some View {
        TouchInspectorCard(title: r.label, symbol: "hourglass", subtitle: r.total > 0 ? "\(r.done) / \(r.total)" : nil) {
            ProgressView(value: r.total > 0 ? Double(r.done) / Double(r.total) : 0).padding(.vertical, VFSpace.s)
            Button(String(localized: "Stop"), role: .destructive) { make.stop() }
                .frame(minHeight: VFSize.touchTarget)
        }
    }

    private var summary: some View {
        TouchInspectorCard(title: String(localized: "Last report"), symbol: "checklist",
                           subtitle: make.report.map { String(localized: "\($0.errors) errors, \($0.warnings) warnings") }) {
            if let msg = make.message {
                Text(msg).font(VFFont.small).foregroundStyle(make.messageIsError ? .red : theme.inkSecondary).padding(.top, VFSpace.s)
            }
            if let z = make.zipFile {
                HStack {
                    ShareLink(item: z) { Label(String(localized: "Share"), systemImage: "square.and.arrow.up") }
                    Spacer()
                    Button(String(localized: "Save to Files")) { exporting = true }
                }
                .frame(minHeight: VFSize.touchTarget)
            }
        }
    }

    @ViewBuilder private func sheet(_ s: TouchMakeState.Sheet) -> some View {
        switch s {
        case .package: TouchMakePackageSheet(make: make, project: project, edited: edited, save: saveProject, close: { state.sheet = nil },
                                             share: { exporting = true })
        case .checks:
            MakeChecksList(checks: make.report?.checks ?? []) { c in
                state.sheet = nil
                make.open(c) { fix in
                    switch fix {
                    case .stage(let w, _): open(w)
                    case .bom: showBom()
                    case .drawing: open(.design); DrawingModel.of(design).open()
                    }
                }
            }
            .navigationTitle(String(localized: "Checks"))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(String(localized: "Done")) { state.sheet = nil } }
                ToolbarItem(placement: .primaryAction) {
                    Button(String(localized: "Run Checks")) { make.runChecks(project: project) }.disabled(make.isRunning || project == nil)
                }
            }
            .onAppear { if make.report == nil, project != nil { make.runChecks(project: project) } }
        case .settings: TouchMakeSettingsSheet(make: make, close: { state.sheet = nil; make.runChecks(project: project) })
        case .verify:
            Form {
                Section {
                    if let b = make.bundle {
                        Button(String(localized: "Verify the last bundle")) { make.verifyBundle(b) }
                    }
                    Button(String(localized: "Choose a bundle folder")) { picking = true }
                } footer: {
                    Text(String(localized: "Verify rebuilds the bundle from the project inside it and compares every file."))
                }
                if let v = make.verify {
                    Section(String(localized: "Result")) {
                        Label(v.same && v.entries_match ? String(localized: "Same as a rebuild") : String(localized: "Differs from a rebuild"),
                              systemImage: v.same && v.entries_match ? "checkmark.seal.fill" : "xmark.octagon.fill")
                        ForEach(v.differing + v.missing + v.extra, id: \.self) { Text($0).font(VFFont.small) }
                    }
                }
            }
            .navigationTitle(String(localized: "Verify"))
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button(String(localized: "Done")) { state.sheet = nil } } }
        }
    }

    /// Saves the window's project where it is, or a new one in the app's Documents folder.
    private func saveProject() async -> URL? {
        await TouchMake.save(design: design, flow: flow)
    }
}

/// Package: Shapr3D's Export sheet. Left, the bundle's outputs as starred rows; right, the
/// options of the selected output; top, Cancel, the counts and Export.
struct TouchMakePackageSheet: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var make: MakeModel
    let project: URL?
    let edited: Bool
    let save: @MainActor () async -> URL?
    let close: () -> Void
    let share: () -> Void
    @State private var selected = "step"

    static func exportTitle(_ m: MakeModel, project: URL?, edited: Bool) -> String {
        m.buildTitle(project: project, edited: edited) == String(localized: "Build") ? String(localized: "Export") : String(localized: "Save and Export")
    }

    var body: some View {
        HStack(spacing: 0) {
            List(selection: Binding(get: { selected }, set: { selected = $0 ?? selected })) {
                Section(String(localized: "Bundle")) {
                    ForEach(TouchMake.outputs, id: \.id) { o in
                        HStack {
                            Image(systemName: included(o.id) ? "star.fill" : "star")
                                .foregroundStyle(included(o.id) ? Color.yellow : theme.inkTertiary)
                                .onTapGesture { toggle(o.id) }
                                .accessibilityLabel(included(o.id) ? String(localized: "Included") : String(localized: "Not included"))
                            Label(o.title, systemImage: o.symbol)
                        }
                        .tag(o.id)
                    }
                }
            }
            .frame(width: 280)
            Divider()
            Form { options }
        }
        .navigationTitle(String(localized: "Package"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(String(localized: "Cancel"), action: close) }
            ToolbarItem(placement: .principal) {
                HStack(spacing: 12) {
                    Label("\(make.errorCount)", systemImage: "xmark.octagon.fill").foregroundStyle(make.errorCount > 0 ? .red : theme.inkSecondary)
                        .accessibilityLabel(String(localized: "\(make.errorCount) errors"))
                    Label("\(make.warningCount)", systemImage: "exclamationmark.triangle.fill").foregroundStyle(make.warningCount > 0 ? .orange : theme.inkSecondary)
                        .accessibilityLabel(String(localized: "\(make.warningCount) warnings"))
                }
                .font(VFFont.small)
            }
            ToolbarItem(placement: .confirmationAction) {
                Button(Self.exportTitle(make, project: project, edited: edited)) {
                    Task {
                        await make.build(project: project, edited: edited, zip: true, save: save)
                        await make.waitIdle()
                        if make.zipFile != nil { close(); share() }
                    }
                }
                .vfDisabled(make.buildBlockedReason != nil, reason: make.buildBlockedReason ?? "")
            }
        }
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 4) {
                if let r = make.running {
                    HStack {
                        ProgressView(value: r.total > 0 ? Double(r.done) / Double(r.total) : 0)
                        Button(String(localized: "Stop"), role: .destructive) { make.stop() }
                    }
                }
                if let reason = make.buildBlockedReason, !make.isRunning {
                    Text(reason).font(VFFont.small).foregroundStyle(.red)
                }
                Label(TouchMake.chip, systemImage: "info.circle").font(VFFont.small).foregroundStyle(theme.inkSecondary)
            }
            .padding()
        }
        .onAppear { if make.report == nil, project != nil { make.runChecks(project: project) } }
    }

    private func included(_ id: String) -> Bool {
        let o = make.settings.outputs
        switch id {
        case "step": return o.step
        case "three_mf": return o.threeMF
        case "board": return o.board
        case "drawings": return o.drawings
        case "bom": return o.bom
        default: return o.guide
        }
    }

    private func toggle(_ id: String) {
        switch id {
        case "step": make.settings.outputs.step.toggle()
        case "three_mf": make.settings.outputs.threeMF.toggle()
        case "board": make.settings.outputs.board.toggle()
        case "drawings": make.settings.outputs.drawings.toggle()
        case "bom": make.settings.outputs.bom.toggle()
        default: make.settings.outputs.guide.toggle()
        }
    }

    @ViewBuilder private var options: some View {
        let title = TouchMake.outputs.first { $0.id == selected }?.title ?? ""
        Section(title) {
            Toggle(String(localized: "Include"), isOn: Binding(get: { included(selected) }, set: { if $0 != included(selected) { toggle(selected) } }))
            switch selected {
            case "three_mf":
                NumberField(String(localized: "Nozzle"), value: $make.settings.nozzleMM, unit: .length, range: 0.1...2)
                TextField(String(localized: "Material"), text: $make.settings.material)
                Text(String(localized: "Each printed part lies on its print face unless its part settings say As Modelled."))
                    .font(VFFont.small).foregroundStyle(theme.inkSecondary)
            case "board":
                let board = make.report?.files.map(\.path).filter { $0.hasPrefix("board/") } ?? []
                if board.isEmpty {
                    Text(String(localized: "Gerber, drill, pick and place and the KiCad board, once built.")).foregroundStyle(theme.inkSecondary)
                } else {
                    ForEach(board, id: \.self) { Text($0).font(VFFont.small) }
                }
            case "step":
                Text(String(localized: "One STEP file per part.")).foregroundStyle(theme.inkSecondary)
                ForEach(make.report?.parts ?? [], id: \.key) { p in LabeledContent(p.key, value: "x\(p.qty)") }
            case "drawings":
                Text(String(localized: "Each drawing as PDF and DXF.")).foregroundStyle(theme.inkSecondary)
            case "bom":
                if let c = make.report?.coverage {
                    LabeledContent(String(localized: "Priced lines"), value: "\(c.priced) / \(c.bought_lines)")
                } else {
                    Text(String(localized: "bom.csv with the priced coverage.")).foregroundStyle(theme.inkSecondary)
                }
            default:
                Text(String(localized: "A PDF with one page per step, in the order the joints give.")).foregroundStyle(theme.inkSecondary)
            }
        }
    }
}

/// Print Settings as parameter cards; numbers through the keypad.
struct TouchMakeSettingsSheet: View {
    @Bindable var make: MakeModel
    let close: () -> Void

    var body: some View {
        Form {
            Section(String(localized: "Printer")) {
                TextField(String(localized: "Printer"), text: $make.settings.printer)
                NumberField(String(localized: "Bed X"), value: $make.settings.bedMM[0], unit: .length, range: 1...2000)
                NumberField(String(localized: "Bed Y"), value: $make.settings.bedMM[1], unit: .length, range: 1...2000)
                NumberField(String(localized: "Bed Z"), value: $make.settings.bedMM[2], unit: .length, range: 1...2000)
            }
            Section(String(localized: "Print")) {
                NumberField(String(localized: "Nozzle"), value: $make.settings.nozzleMM, unit: .length, range: 0.1...2)
                NumberField(String(localized: "Layer"), value: $make.settings.layerMM, unit: .length, range: 0.01...2)
                TextField(String(localized: "Material"), text: $make.settings.material)
                NumberField(String(localized: "Overhang"), value: $make.settings.overhangDeg, unit: .angle, range: 0...90)
                NumberField(String(localized: "Minimum wall"), value: Binding(get: { make.settings.minWallMM ?? 2 * make.settings.nozzleMM },
                                                                              set: { make.settings.minWallMM = $0 }), unit: .length, range: 0.01...20)
            }
            if !(make.report?.parts.isEmpty ?? true) {
                Section(String(localized: "Parts")) {
                    ForEach(make.report?.parts ?? [], id: \.key) { p in
                        Picker(p.key, selection: Binding(get: { make.settings.parts[p.key]?.process ?? p.process },
                                                         set: { var s = make.settings.parts[p.key] ?? MakePartSettings(); s.process = $0; make.settings.parts[p.key] = s })) {
                            Text(String(localized: "Printed")).tag("print")
                            Text(String(localized: "Machined")).tag("machine")
                            Text(String(localized: "Bought")).tag("buy")
                        }
                    }
                }
            }
        }
        .navigationTitle(String(localized: "Print Settings"))
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button(String(localized: "Done"), action: close) } }
    }
}
#endif
