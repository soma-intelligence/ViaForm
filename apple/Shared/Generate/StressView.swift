import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
import SceneKit
#endif

// MARK: Mode switch

extension GenerateModel.Mode {
    var title: String {
        switch self {
        case .generate: String(localized: "Generate")
        case .stress: String(localized: "Stress test")
        }
    }
}

/// Generate or Stress test, at the top left of the Generate stage on its own row, so it never
/// shares a line with the stage's other floating controls.
struct GenerateModeSwitch: View {
    @Bindable var model: GenerateModel

    var body: some View {
        VFSegmented(String(localized: "Study"), selection: $model.mode, items: GenerateModel.Mode.allCases, title: { $0.title })
            .fixedSize()
            .padding(VFSpace.xxs)
            .vfSurface(.control, radius: VFRadius.touchCapsule)
    }
}

// MARK: Stage

/// The Stress test's preview with its floating controls: the mode switch, the field and case
/// shown with their legend, the placing hint, banners and the run bar.
struct StressStage: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var generate: GenerateModel
    @Bindable var model: StressModel
    let scene: StressScene
    let sideBySide: Bool
    var showSetup: Binding<Bool>?

    var body: some View {
        ZStack {
            StressViewport(model: model, scene: scene)
                .ignoresSafeArea(edges: sideBySide ? [] : .all)
                .accessibilityLabel(Text("Stress test preview of \(model.sourceName)"))
            VStack(alignment: .leading, spacing: VFSpace.m) {
                HStack(alignment: .top, spacing: VFSpace.m) {
                    GenerateModeSwitch(model: generate)
                    Spacer(minLength: 0)
                    VFIconButton("scope", label: String(localized: "Frame the part")) { scene.home(model) }
                        .vfSurface(.control, radius: VFRadius.control)
                }
                if Self.showsMetricMenu(model) {
                    resultControls
                    if model.preview != nil { StressFieldLegend(model: model) }
                }
                Spacer(minLength: 0)
                VStack(spacing: VFSpace.m) {
                    if let item = model.placing { placingHint(item) }
                    if let notice = model.notice, model.placing == nil, !model.running {
                        ErrorBanner(message: notice, severity: .warning) { model.clearNotice() }
                    }
                    if let error = model.error, !model.running {
                        ErrorBanner(message: error) { model.clearError() }
                    }
                    // The Stress test's introduction, above the run bar inside the stage column,
                    // only before the first run.
                    if model.showsIntro {
                        StageIntro(workspace: .generate, stress: true)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    StressRunBar(model: model, showSetup: showSetup)
                }
                .frame(maxWidth: .infinity)
            }
            .padding(VFSpace.panelPadding)
        }
        .onChange(of: model.meshVersion) { _, _ in scene.update(model) }
        .onChange(of: model.previewVersion) { _, _ in scene.update(model) }
        .onChange(of: model.fixtures) { _, _ in scene.update(model) }
        .onChange(of: model.cases) { _, _ in scene.update(model) }
        .onChange(of: model.selected) { _, _ in scene.update(model) }
        .onChange(of: model.placing) { _, _ in scene.update(model) }
        .onChange(of: model.activeCase) { _, _ in scene.update(model) }
        .onChange(of: model.showResult) { _, _ in scene.update(model) }
        .onChange(of: model.automatic) { _, _ in scene.update(model) }
        .onAppear { scene.update(model) }
        #if os(macOS)
        .task(id: model.previewVersion) {
            // The result once coloured, or the setup when `--stress-setup` skips the run.
            let setupOnly = ProcessInfo.processInfo.arguments.contains("--stress-setup")
            guard StressSnapshot.path != nil, setupOnly || model.preview != nil else { return }
            try? await Task.sleep(for: .seconds(1.5))
            StressSnapshot.write()
        }
        #endif
    }

    /// The stage carries only the result metric menu, while a result is shown. Setup / Report
    /// lives in the side panel (or the iPhone sheet), never twice.
    static func showsMetricMenu(_ model: StressModel) -> Bool { model.showResult }

    /// Which field and which case colour the part.
    private var resultControls: some View {
        HStack(spacing: VFSpace.m) {
            VFMenuPicker(String(localized: "Field"), selection: $model.field, items: StressModel.Field.allCases, title: { $0.title })
            if (model.report?.cases.count ?? 0) > 1 {
                VFMenuPicker(String(localized: "Case"), selection: $model.shownCase,
                             items: [nil] + (model.report?.cases.indices.map { Optional($0) } ?? []),
                             title: { c in c.flatMap { model.report?.cases[safe: $0]?.name } ?? String(localized: "Worst case") })
            }
        }
        .padding(VFSpace.xs)
        .vfSurface(.control, radius: VFRadius.touchCapsule)
    }

    private func placingHint(_ item: StressModel.Item) -> some View {
        let what: String = switch item {
        case .fixture: String(localized: "Tap the face \(model.name(of: item)) holds")
        case .load: String(localized: "Tap the face \(model.name(of: item)) acts on")
        }
        return HStack(spacing: VFSpace.m) {
            Image(systemName: "hand.tap").foregroundStyle(theme.accentText).accessibilityHidden(true)
            Text(what).font(VFFont.row).foregroundStyle(theme.ink).lineLimit(2)
            Spacer(minLength: VFSpace.s)
            Button("Cancel") { model.placing = nil }.buttonStyle(.vfSecondary)
        }
        .padding(.horizontal, VFSpace.l).padding(.vertical, VFSpace.m)
        .vfSurface(.floating)
        .frame(maxWidth: 520)
        .accessibilityElement(children: .combine)
    }
}

// MARK: Run bar

/// Run or Stop, the setup sheet on iPhone, and how far the run is or what it found.
struct StressRunBar: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: StressModel
    var showSetup: Binding<Bool>?

    var body: some View {
        HStack(spacing: VFSpace.l) {
            if model.running {
                Button(role: .destructive) { model.stop() } label: {
                    Label(model.stopping ? "Stopping…" : "Stop", systemImage: "stop.fill")
                }
                .buttonStyle(.vfSecondary(loading: model.stopping))
                .fixedSize()
                .vfDisabled(model.stopping, reason: String(localized: "Stopping after the current solve."))
                .help("Stop the stress test after its current solve")
            } else {
                Button { model.run() } label: { Label("Run", systemImage: model.report == nil ? "play.fill" : "arrow.clockwise") }
                    .buttonStyle(.vfPrimary)
                    .fixedSize()
                    .keyboardShortcut("r", modifiers: .command)
                    .vfDisabled(model.readiness != nil, reason: model.readiness ?? "")
                    .help(model.readiness ?? String(localized: "Run the stress test"))
            }
            if let showSetup {
                VFIconButton("slider.horizontal.3", label: String(localized: "Stress test setup"), size: 15) { showSetup.wrappedValue = true }
            }
            Divider().frame(height: VFSize.chip)
            status.frame(minWidth: 60, maxWidth: 360, alignment: .leading)
        }
        .labelStyle(.titleAndIcon)
        .lineLimit(1)
        .padding(.horizontal, VFSpace.xl).padding(.vertical, VFSpace.m)
        .vfSurface(.control)
    }

    @ViewBuilder private var status: some View {
        Group {
            if model.running {
                VStack(alignment: .leading, spacing: VFSpace.xs) {
                    let p = model.progress ?? StressJob.Progress()
                    Text(StressModel.describe(p)).foregroundStyle(theme.inkSecondary)
                    ProgressView(value: min(max(p.fraction, 0), 1))
                        .frame(minWidth: 100)
                        .accessibilityLabel("Stress test progress")
                }
            } else if let r = model.report {
                Label {
                    Text(r.passed ? "Min safety factor \(formatFactor(r.minSafetyFactor)), passes"
                         : "Min safety factor \(formatFactor(r.minSafetyFactor)), below \(formatFactor(r.safetyTarget))")
                        .foregroundStyle(model.stale ? theme.warning : theme.ink)
                } icon: {
                    Image(systemName: r.passed ? "checkmark.seal.fill" : "exclamationmark.triangle.fill")
                        .foregroundStyle(r.passed ? theme.success : theme.warning)
                }
                .help(model.stale ? String(localized: "The setup changed since this run.") : "")
            } else {
                Label {
                    Text(model.readinessLine).lineLimit(2)
                } icon: {
                    Image(systemName: model.readiness == nil ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                        .foregroundStyle(model.readiness == nil ? theme.success : theme.warning)
                }
                .foregroundStyle(theme.inkSecondary)
            }
        }
        .font(VFFont.row)
        .lineLimit(2)
    }
}

// MARK: Legend

/// The colours of the shown field with numbers: safety factor from infinity (no stress) down to
/// 1 (failure) with the target marked, or von Mises from 0 to its peak with the yield marked.
struct StressFieldLegend: View {
    @Environment(\.viaFormTheme) private var theme
    let model: StressModel
    private let barWidth: CGFloat = 200

    var body: some View {
        let safety = model.field == .safety
        let top = model.previewRange.upperBound
        let yield = model.materials.first { $0.name == model.material }?.yieldXY ?? .nan
        let mark: Double? = safety ? 1 / max(model.safetyTarget, 1e-9) : (yield.isFinite && yield <= top ? yield / max(top, 1e-9) : nil)
        VStack(alignment: .leading, spacing: VFSpace.xs) {
            Text(safety ? "Safety factor" : "Von Mises stress, MPa").font(VFFont.rowEmphasis).foregroundStyle(theme.ink)
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    RoundedRectangle(cornerRadius: VFRadius.mark)
                        .fill(LinearGradient(gradient: StressColors.gradient(), startPoint: .leading, endPoint: .trailing))
                    if let mark {
                        Rectangle().fill(theme.ink).frame(width: 2, height: g.size.height + 6).offset(x: min(max(mark, 0), 1) * g.size.width - 1)
                    }
                }
            }
            .frame(width: barWidth, height: 10)
            .accessibilityHidden(true)
            HStack {
                if safety {
                    ForEach(Array(["∞", "4", "2", "1.3", "1"].enumerated()), id: \.offset) { i, t in
                        if i > 0 { Spacer(minLength: 0) }
                        Text(t)
                    }
                } else {
                    Text("0")
                    Spacer()
                    Text("\(Int((top / 2).rounded()))")
                    Spacer()
                    Text("\(Int(top.rounded()))")
                }
            }
            .font(VFFont.micro)
            .foregroundStyle(theme.inkSecondary)
            .frame(width: barWidth)
            .accessibilityHidden(true)
            Text(safety ? "Target \(formatFactor(model.safetyTarget)) marked" : (mark != nil ? "Yield \(Int(yield.rounded())) MPa marked" : "Yield \(Int(yield.rounded())) MPa, off the scale"))
                .font(VFFont.small).foregroundStyle(theme.inkSecondary)
            if let r = model.shownResult {
                Label {
                    Text(model.shownCase == nil ? "Worst: \(r.name), SF \(formatFactor(r.safetyFactor)), \(r.modeTitle.lowercased())"
                         : "\(r.name): SF \(formatFactor(r.safetyFactor)), \(r.modeTitle.lowercased())")
                } icon: {
                    Circle().fill(.white).frame(width: 8, height: 8)
                        .overlay(Circle().strokeBorder(Color(scene: SIMD3(0.9, 0.15, 0.2)), lineWidth: 2).frame(width: 14, height: 14))
                }
                .font(VFFont.small)
                .foregroundStyle(theme.ink)
                .frame(width: barWidth, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
            }
        }
        .monospacedDigit()
        .padding(VFSpace.panelPadding)
        .vfSurface(.floating)
        .accessibilityElement(children: .combine)
    }
}

// MARK: Side panel

/// Setup or Report: the side column on the Mac and a regular-width iPad, the sheet on iPhone.
struct StressPanel: View {
    @Bindable var model: StressModel
    let design: DesignModel

    var body: some View {
        VStack(spacing: 0) {
            VFSegmented(String(localized: "Pane"), selection: $model.pane, items: StressModel.Pane.allCases, title: { $0.title })
                .fixedSize()
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, VFSpace.xl)
                .padding(.vertical, VFSpace.m)
            Group {
                switch model.pane {
                case .setup: StressSetupForm(model: model, design: design)
                case .report: StressReportView(model: model)
                }
            }
        }
    }
}

/// The part, its material and build direction, and the fixtures and load cases placed on it.
struct StressSetupForm: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: StressModel
    let design: DesignModel
    @State private var importing = false

    private var bodies: [String] {
        var seen: [String] = []
        for m in design.scene.meshes where !seen.contains(m.body) { seen.append(m.body) }
        return seen
    }

    private static let stl = UTType(filenameExtension: "stl") ?? .data

    var body: some View {
        Form {
            Section {
                Menu {
                    Button { model.useSample() } label: { Label("Sample bracket", systemImage: "l.square") }
                    if !bodies.isEmpty {
                        Section("Bodies of the design") {
                            ForEach(bodies, id: \.self) { b in
                                Button { model.useBody(b, scene: design.scene) } label: { Label(b, systemImage: "cube") }
                            }
                        }
                    }
                    Button { importing = true } label: { Label("Open STL File…", systemImage: "doc") }
                } label: {
                    Label(model.sourceName, systemImage: "cube.transparent").labelStyle(.titleAndIcon)
                }
                .menuStyle(.vfPill)
                .accessibilityLabel("Part")
                .accessibilityValue(model.sourceName)
                if let m = model.mesh {
                    let (lo, hi) = model.bounds
                    let d = hi - lo
                    LabeledContent("Size") {
                        Text("\(stressNumber(d.x)) × \(stressNumber(d.y)) × \(stressNumber(d.z)) mm, \(m.triangleCount.formatted()) triangles")
                            .foregroundStyle(theme.inkSecondary)
                            .monospacedDigit()
                    }
                }
            } header: {
                Text("Part")
            }
            Section {
                LabeledContent("Material") {
                    VFMenuPicker(String(localized: "Material"), selection: $model.material, items: model.materials.map(\.name), title: { $0 })
                }
                LabeledContent("Build direction") {
                    VFSegmented(String(localized: "Build direction"), selection: $model.build, title: { $0.rawValue }).fixedSize()
                }
                NumberRow(String(localized: "Safety target"), value: $model.safetyTarget, unit: "", range: 1...20, step: 0.5)
                LabeledContent("Detail") {
                    VFSegmented(String(localized: "Detail"), selection: $model.detail, title: { $0.title }).fixedSize()
                }
            } header: {
                Text("Material")
            } footer: {
                Text("Layers lie normal to the build direction; interlayer strength is lower. Finer detail takes longer.")
            }
            Section {
                Toggle("Automatic", isOn: $model.automatic)
                if model.automatic {
                    NumberRow(String(localized: "Actuator force"), value: $model.actuatorForce, unit: "N", range: 0...100_000)
                    NumberRow(String(localized: "Press force"), value: $model.pressForce, unit: "N", range: 0...100_000)
                }
            } header: {
                Text("Setup")
            } footer: {
                Text(model.automatic ? "Fixtures and loads are inferred from the part's bores and faces; the report lists them."
                     : "Add fixtures and loads, then tap the face each acts on.")
            }
            if !model.automatic {
                fixtures
                cases
            }
        }
        .formStyle(.grouped)
        .vfDisabled(model.running, reason: String(localized: "Locked while the test runs. Stop to edit."))
        .fileImporter(isPresented: $importing, allowedContentTypes: [Self.stl, .data]) { result in
            if case .success(let url) = result { model.useFile(url) }
        }
    }

    private var fixtures: some View {
        Section {
            ForEach(model.fixtures) { f in
                ItemRow(model: model, item: .fixture(f.id), name: f.name, placed: f.face != nil, tint: Color(scene: GenerateScene.supportColor))
            }
            Button { model.addFixture() } label: { Label("Add Fixture", systemImage: "plus") }
                .buttonStyle(.vfSecondary)
        } header: {
            Text("Fixtures")
        }
    }

    private var cases: some View {
        Section {
            HStack(spacing: VFSpace.s) {
                VFMenuPicker(String(localized: "Load case"), selection: $model.activeCase, items: Array(model.cases.indices),
                             title: { model.cases[safe: $0]?.name ?? "" })
                Spacer(minLength: 0)
                VFIconButton("plus", label: String(localized: "Add a load case")) { model.addCase() }
                VFIconButton("trash", label: String(localized: "Delete this load case"), role: .destructive) { model.removeCase(model.activeCase) }
                    .disabled(model.cases.count < 2)
            }
            if model.cases.indices.contains(model.activeCase) {
                ForEach($model.cases[model.activeCase].loads) { $l in
                    LoadEditor(model: model, load: $l)
                }
            }
            Menu {
                ForEach(StressModel.LoadKind.allCases) { k in
                    Button { model.addLoad(k) } label: { Label(k.title, systemImage: k.symbol) }
                }
            } label: {
                Label("Add Load", systemImage: "plus").labelStyle(.titleAndIcon)
            }
            .menuStyle(.vfPill)
        } header: {
            Text("Load cases")
        } footer: {
            Text("Each case is solved on its own; the worst sets the safety factor.")
        }
    }
}

/// A fixture or load's name, whether it is placed, and its place and delete buttons.
private struct ItemRow: View {
    @Environment(\.viaFormTheme) private var theme
    let model: StressModel
    let item: StressModel.Item
    let name: String
    let placed: Bool
    let tint: Color

    var body: some View {
        HStack(spacing: VFSpace.s) {
            RoundedRectangle(cornerRadius: VFRadius.mark).fill(tint).frame(width: 10, height: 10).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: VFSpace.xxs) {
                Text(name).font(VFFont.rowEmphasis).foregroundStyle(theme.ink)
                Text(model.placing == item ? String(localized: "Tap a face of the part") : (placed ? String(localized: "On a face") : String(localized: "Not placed")))
                    .font(VFFont.small)
                    .foregroundStyle(placed || model.placing == item ? theme.inkSecondary : theme.warning)
            }
            Spacer(minLength: VFSpace.s)
            VFIconButton("hand.tap", label: String(localized: "Place \(name) on a face"), isOn: model.placing == item) { model.place(item) }
            VFIconButton("trash", label: String(localized: "Delete \(name)"), role: .destructive) { model.remove(item) }
        }
        .contentShape(Rectangle())
        .onTapGesture { model.selected = item }
        .listRowBackground(model.selected == item ? theme.selection : nil)
        .accessibilityElement(children: .contain)
    }
}

/// One load: kind, value and, for a force, its direction.
private struct LoadEditor: View {
    @Bindable var model: StressModel
    @Binding var load: StressModel.Load

    var body: some View {
        VStack(alignment: .leading, spacing: VFSpace.s) {
            ItemRow(model: model, item: .load(load.id), name: load.name, placed: load.face != nil, tint: Color(scene: GenerateScene.loadColor))
            LabeledContent("Kind") {
                VFMenuPicker(String(localized: "Load kind"), selection: $load.kind, items: StressModel.LoadKind.allCases, title: { $0.title })
            }
            if load.kind == .force {
                LabeledContent("Direction") {
                    VFSegmented(String(localized: "Direction"), selection: $load.direction, title: { $0.title }).fixedSize()
                }
                if load.direction == .typed {
                    Vec3Row("Force", value: $load.typed, unit: "N")
                } else {
                    NumberRow(String(localized: "Force"), value: $load.value, unit: "N", range: -1_000_000...1_000_000)
                }
            } else {
                NumberRow(load.kind.title, value: $load.value, unit: load.kind.unit, range: -1_000_000...1_000_000)
            }
        }
        .padding(.vertical, VFSpace.xs)
    }
}

// MARK: Report

/// The run's figures: the verdict against the target, one row per case, what the automatic
/// setup inferred, warnings, and on the Mac the export.
struct StressReportView: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: StressModel

    var body: some View {
        Form {
            if let r = model.report {
                Section {
                    HStack(alignment: .firstTextBaseline, spacing: VFSpace.m) {
                        Text(formatFactor(r.minSafetyFactor)).font(VFFont.hud).foregroundStyle(theme.ink)
                        VStack(alignment: .leading, spacing: VFSpace.xxs) {
                            Text("Min safety factor").font(VFFont.small).foregroundStyle(theme.inkSecondary)
                            Label(r.passed ? "Passes the target of \(formatFactor(r.safetyTarget))" : "Below the target of \(formatFactor(r.safetyTarget))",
                                  systemImage: r.passed ? "checkmark.seal.fill" : "exclamationmark.triangle.fill")
                                .font(VFFont.rowEmphasis)
                                .foregroundStyle(r.passed ? theme.success : theme.warning)
                        }
                    }
                    .accessibilityElement(children: .combine)
                    LabeledContent("Governing case") { Text(r.governingCase.isEmpty ? "None" : r.governingCase) }
                    LabeledContent("Material") { Text(r.material) }
                    LabeledContent("Model") {
                        Text("\(r.elements.formatted()) voxels of \(stressNumber(r.voxel)) mm, \(readableDuration(r.seconds))")
                            .monospacedDigit()
                    }
                    if model.stale {
                        Label("The setup changed since this run. Run again to update.", systemImage: "exclamationmark.circle")
                            .font(VFFont.small).foregroundStyle(theme.warning)
                    }
                    #if os(macOS)
                    Button { exportReport() } label: { Label("Export Report…", systemImage: "square.and.arrow.up") }
                        .buttonStyle(.vfSecondary)
                    #endif
                }
                Section {
                    caseTable(r)
                } header: {
                    Text("Load cases")
                } footer: {
                    Text("Tap a case to colour the part for it. Mode says whether the layers or the layer bonds govern.")
                }
                if !r.inferred.isEmpty {
                    Section("Inferred") {
                        ForEach(Array(r.inferred.enumerated()), id: \.offset) { _, i in
                            VStack(alignment: .leading, spacing: VFSpace.xxs) {
                                Text("\(i.caseName): \(i.kind), \(i.what)").font(VFFont.row).foregroundStyle(theme.ink)
                                Text(i.rule).font(VFFont.small).foregroundStyle(theme.inkSecondary)
                            }
                            .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                let warnings = r.warnings + r.cases.flatMap { c in c.warnings.map { "\(c.name): \($0)" } }
                if !warnings.isEmpty {
                    Section("Warnings") {
                        ForEach(Array(warnings.enumerated()), id: \.offset) { _, w in
                            Label(w, systemImage: "exclamationmark.triangle")
                                .font(VFFont.small)
                                .foregroundStyle(theme.warning)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            } else {
                Section {
                    Text(model.running ? "Solving. The report shows here when the run finishes." : "Run the test to see its report.")
                        .font(VFFont.row)
                        .foregroundStyle(theme.inkSecondary)
                }
            }
        }
        .formStyle(.grouped)
        .monospacedDigit()
    }

    private func caseTable(_ r: StressReport) -> some View {
        Grid(alignment: .leading, horizontalSpacing: VFSpace.m, verticalSpacing: VFSpace.s) {
            GridRow {
                Text("Case")
                Text("Von Mises, MPa").gridColumnAlignment(.trailing)
                Text("SF").gridColumnAlignment(.trailing)
                Text("Mode")
                Text("Disp., mm").gridColumnAlignment(.trailing)
            }
            .font(VFFont.micro)
            .foregroundStyle(theme.inkSecondary)
            ForEach(Array(r.cases.enumerated()), id: \.offset) { i, c in
                GridRow {
                    Text(c.name).lineLimit(1).fontWeight(c.name == r.governingCase ? .semibold : .regular)
                    Text(stressNumber(c.maxVonMises))
                    Text(formatFactor(c.safetyFactor)).foregroundStyle(c.safetyFactor < r.safetyTarget ? theme.warning : theme.ink)
                    Text(c.modeTitle)
                    Text(String(format: "%.3f", c.maxDisplacement))
                }
                .font(VFFont.small)
                .foregroundStyle(theme.ink)
                .contentShape(Rectangle())
                .onTapGesture { model.shownCase = i; model.showResult = true }
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isButton)
                .accessibilityAddTraits(model.shownCase == i ? .isSelected : [])
            }
        }
    }

    #if os(macOS)
    private func exportReport() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.prompt = String(localized: "Export")
        panel.message = String(localized: "Choose a folder for the report, its JSON and its two map images.")
        guard panel.runModal() == .OK, let dir = panel.url else { return }
        _ = model.export(to: dir)
    }
    #endif
}

/// A figure as the report reads it: three significant digits, whole numbers from 100 on.
func stressNumber(_ v: Double) -> String {
    guard v.isFinite else { return "∞" }
    return abs(v) >= 100 ? String(format: "%.0f", v) : String(format: "%.3g", v)
}

#if os(macOS)
/// `--stress-snapshot=<file.png>`: once the Stress test shows a report, the window as drawn is
/// written to the file (layout checks when the window is on another Space).
enum StressSnapshot {
    static var path: String? {
        ProcessInfo.processInfo.arguments.first { $0.hasPrefix("--stress-snapshot=") }.map { String($0.dropFirst(18)) }
    }

    @MainActor
    static func write() {
        guard let path, let view = NSApp.windows.first(where: { $0.isVisible && $0.contentView != nil })?.contentView,
              let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        // The 3D view draws through Metal: its own still goes under the rest of the window.
        func scenes(_ v: NSView) -> [StressSCNView] { (v as? StressSCNView).map { [$0] } ?? v.subviews.flatMap(scenes) }
        let found = scenes(view)
        let stills = found.map { ($0.snapshot(), $0.convert($0.bounds, to: view)) }
        found.forEach { $0.isHidden = true }
        view.cacheDisplay(in: view.bounds, to: rep)
        found.forEach { $0.isHidden = false }
        let ui = NSImage(size: view.bounds.size)
        ui.addRepresentation(rep)
        guard let out = view.bitmapImageRepForCachingDisplay(in: view.bounds), let ctx = NSGraphicsContext(bitmapImageRep: out) else { return }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = ctx
        for (image, r) in stills {
            let flipped = view.isFlipped ? NSRect(x: r.minX, y: view.bounds.height - r.maxY, width: r.width, height: r.height) : r
            image.draw(in: flipped)
        }
        ui.draw(in: view.bounds, from: .zero, operation: .sourceOver, fraction: 1)
        NSGraphicsContext.restoreGraphicsState()
        try? out.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
        // The 3D view alone, drawn off screen from the same camera (a hidden window gives no
        // Metal frames to cache).
        for (i, v) in found.enumerated() {
            guard let scene = v.scene else { continue }
            let r = SCNRenderer(device: MTLCreateSystemDefaultDevice(), options: nil)
            r.scene = scene
            r.pointOfView = v.pointOfView
            let img = r.snapshot(atTime: 0, with: v.bounds.size, antialiasingMode: .multisampling4X)
            if let t = img.tiffRepresentation, let b = NSBitmapImageRep(data: t), let png = b.representation(using: .png, properties: [:]) {
                try? png.write(to: URL(fileURLWithPath: path.replacingOccurrences(of: ".png", with: "-3d\(i).png")))
            }
        }
    }
}
#endif
