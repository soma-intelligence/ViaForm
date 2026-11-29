import Charts
import SceneKit
import SwiftUI
import UniformTypeIdentifiers

// MARK: Mode switch

/// Flight or Fluid, at the top left of the Simulate stage: the drone flight and the fluid
/// workspace share the stage (Generate and Stress test share theirs the same way).
struct SimulateModeSwitch: View {
    @Bindable var fluid = FluidModel.shared

    var body: some View {
        VFSegmented(String(localized: "Simulation"), selection: $fluid.shown, items: [false, true],
                    title: { $0 ? String(localized: "Fluid") : String(localized: "Flight") },
                    symbol: { $0 ? "wind" : "airplane" })
            .fixedSize()
            .padding(VFSpace.xxs)
            .vfSurface(.control, radius: VFRadius.touchCapsule)
    }
}

// MARK: Workspace

/// The Fluid workspace: the 3D view of the case (bodies spinning slowed, the velocity slice of
/// the result), with the setup, run and results panel beside it on the Mac and a regular-width
/// iPad, or in a sheet over the view on iPhone and in a compact Mac window. On the Mac a
/// Fusion-like ribbon runs across the top (`FluidRibbon`).
struct FluidWorkspaceView: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model = FluidModel.shared
    let design: DesignModel
    var compact = false
    @State private var scene: FluidScene?
    @State private var showPanel = ProcessInfo.processInfo.arguments.contains("--fluid-panel")

    var body: some View {
        Group {
            if let scene {
                if compact { narrow(scene) } else { wide(scene) }
            } else {
                Color.clear.onAppear { scene = FluidScene(theme: theme.viewportTheme) }
            }
        }
        .onChange(of: model.setup) { _, _ in model.refresh() }
        .onAppear { FluidSnapshot.schedule() }
    }

    private func wide(_ scene: FluidScene) -> some View {
        VStack(spacing: 0) {
            #if os(macOS)
            FluidRibbon(model: model, design: design, scene: scene)
            VFHairline()
            #endif
            HStack(spacing: 0) {
                FluidStage(model: model, scene: scene, showPanel: nil)
                Divider()
                FluidPanel(model: model, design: design)
                    .frame(width: VFSize.sidePanel + 40)
                    .background(theme.panel)
            }
        }
    }

    private func narrow(_ scene: FluidScene) -> some View {
        FluidStage(model: model, scene: scene, showPanel: $showPanel)
            .sheet(isPresented: $showPanel) {
                NavigationStack {
                    FluidPanel(model: model, design: design)
                        .navigationTitle(String(localized: "Fluid"))
                        #if os(iOS)
                        .navigationBarTitleDisplayMode(.inline)
                        #endif
                        .toolbar {
                            ToolbarItem(placement: .confirmationAction) { Button("Done") { showPanel = false } }
                        }
                }
                .presentationDetents([.fraction(0.5), .large])
                .presentationBackgroundInteraction(.enabled(upThrough: .fraction(0.5)))
            }
    }
}

// MARK: Stage

/// The 3D view with its floating controls: the mode switch and template, the live or result
/// readout, banners and the run bar.
struct FluidStage: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: FluidModel
    let scene: FluidScene
    var showPanel: Binding<Bool>?

    private var groups: [FluidScene.Group] {
        if !model.runs.isEmpty {
            return model.runs.filter { $0.role == .a || $0.role == .b }.map { FluidScene.Group(caseJSON: $0.caseJSON, result: $0.result) }
        }
        if let r = model.openedResult, let c = model.openedCase { return [FluidScene.Group(caseJSON: c, result: r)] }
        return model.cases.map { FluidScene.Group(caseJSON: $0, result: nil) }
    }

    private var sceneKey: String {
        let runs = model.runs.filter { $0.role == .a || $0.role == .b }.map { "\($0.id)-\($0.result?.caseHash ?? "")-\($0.result?.steps ?? 0)" }
        let cases = model.cases.map { FluidJSON.text($0).hashValue }
        return "\(runs)|\(cases)|\(model.openedResult?.caseHash ?? "")"
    }

    var body: some View {
        ZStack {
            SceneView(scene: scene.base.scene, pointOfView: scene.base.cameraNode, options: [.allowsCameraControl, .rendersContinuously])
                .ignoresSafeArea(edges: showPanel == nil ? [] : .all)
                .accessibilityLabel(Text("Fluid case in 3D"))
            VStack(alignment: .leading, spacing: VFSpace.m) {
                HStack(alignment: .top, spacing: VFSpace.m) {
                    VStack(alignment: .leading, spacing: VFSpace.s) {
                        SimulateModeSwitch()
                        templateChip
                    }
                    Spacer(minLength: 0)
                    VStack(alignment: .trailing, spacing: VFSpace.s) {
                        VFIconButton("scope", label: String(localized: "Frame the case")) { scene.home() }
                            .vfSurface(.control, radius: VFRadius.control)
                        if model.resultA?.slices.isEmpty == false { FluidLegend(model: model) }
                    }
                }
                Spacer(minLength: 0)
                VStack(spacing: VFSpace.m) {
                    if let n = model.notice { ErrorBanner(message: n, severity: .warning) { model.notice = nil } }
                    if let e = model.error, !model.running { ErrorBanner(message: e) { model.clearError() } }
                    FluidRunBar(model: model, showPanel: showPanel)
                }
                .frame(maxWidth: .infinity)
            }
            .padding(VFSpace.panelPadding)
        }
        .onChange(of: sceneKey) { _, _ in scene.update(groups, key: sceneKey) }
        .onAppear { scene.update(groups, key: sceneKey) }
    }

    private var templateChip: some View {
        Label {
            Text(model.setup.compare && model.setup.template == .propellerBench
                 ? String(localized: "\(model.setup.name) vs \(model.setup.propB.name)")
                 : model.setup.template.title)
        } icon: {
            Image(systemName: model.setup.template.symbol)
        }
        .font(VFFont.rowEmphasis)
        .foregroundStyle(theme.ink)
        .padding(.horizontal, VFSpace.l).padding(.vertical, VFSpace.s)
        .vfSurface(.control, radius: VFRadius.touchCapsule)
        .accessibilityElement(children: .combine)
    }
}

/// The slice's speed scale and how much the bodies are slowed.
struct FluidLegend: View {
    @Environment(\.viaFormTheme) private var theme
    let model: FluidModel

    var body: some View {
        let top = Double(([model.resultA, model.resultB].compactMap { $0?.slices.last?.maxSpeed }.max()) ?? 0)
        VStack(alignment: .leading, spacing: VFSpace.xs) {
            Text("Speed in the slice, m/s").font(VFFont.rowEmphasis).foregroundStyle(theme.ink)
            LinearGradient(colors: (0...5).map { Color(scene: FluidColors.map(Double($0) / 5)) }, startPoint: .leading, endPoint: .trailing)
                .frame(width: 180, height: 10)
                .clipShape(RoundedRectangle(cornerRadius: VFRadius.mark))
                .accessibilityHidden(true)
            HStack {
                Text("0")
                Spacer()
                Text(VFFormat.number(top / 2, digits: 1))
                Spacer()
                Text(VFFormat.number(top, digits: 1))
            }
            .font(VFFont.micro).foregroundStyle(theme.inkSecondary).frame(width: 180)
            Text("Bodies turn \(Int(FluidScene.slowdown)) times slower than simulated")
                .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                .frame(width: 180, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
        }
        .monospacedDigit()
        .padding(VFSpace.panelPadding)
        .vfSurface(.floating)
        .accessibilityElement(children: .combine)
    }
}

// MARK: Run bar

/// Run or Cancel, the panel on narrow layouts, and the run's state or the case's readiness.
struct FluidRunBar: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: FluidModel
    var showPanel: Binding<Bool>?

    var body: some View {
        HStack(spacing: VFSpace.l) {
            if model.running {
                let cancelling = model.activeRun?.state == .cancelling
                Button(role: .destructive) { model.cancel() } label: {
                    Label(cancelling ? String(localized: "Cancelling…") : String(localized: "Cancel"), systemImage: "stop.fill")
                }
                .buttonStyle(.vfSecondary(loading: cancelling))
                .fixedSize()
                .help("Stop the run at its next report; what it computed is kept")
            } else {
                Button { model.run() } label: { Label("Run", systemImage: model.resultA == nil ? "play.fill" : "arrow.clockwise") }
                    .buttonStyle(.vfPrimary)
                    .fixedSize()
                    .keyboardShortcut("r", modifiers: .command)
                    .vfDisabled(model.readiness != nil, reason: model.readiness ?? "")
                    .help(model.readiness ?? String(localized: "Run the fluid case"))
            }
            if let showPanel {
                VFIconButton("slider.horizontal.3", label: String(localized: "Fluid setup and results"), size: 15) { showPanel.wrappedValue = true }
            }
            Divider().frame(height: VFSize.chip)
            status.frame(minWidth: 60, maxWidth: 420, alignment: .leading)
        }
        .labelStyle(.titleAndIcon)
        .lineLimit(1)
        .padding(.horizontal, VFSpace.xl).padding(.vertical, VFSpace.m)
        .vfSurface(.control)
    }

    @ViewBuilder private var status: some View {
        Group {
            if let r = model.activeRun {
                VStack(alignment: .leading, spacing: VFSpace.xs) {
                    Text(FluidText.progress(r)).foregroundStyle(theme.inkSecondary)
                    ProgressView(value: min(max(r.progress.fraction, 0), 1))
                        .frame(minWidth: 120)
                        .accessibilityLabel("Fluid run progress")
                }
            } else if let r = model.resultA {
                Label {
                    Text(FluidText.headline(r)).foregroundStyle(theme.ink)
                } icon: {
                    Image(systemName: r.cancelled ? "pause.circle.fill" : "checkmark.seal.fill")
                        .foregroundStyle(r.cancelled ? theme.warning : theme.success)
                }
            } else {
                Label {
                    Text(model.readiness ?? FluidText.estimateLine(model)).lineLimit(2)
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

// MARK: Panel

/// Setup, Run or Results: the side column on the Mac and a regular-width iPad, the sheet on
/// narrow layouts.
struct FluidPanel: View {
    @Bindable var model: FluidModel
    let design: DesignModel

    var body: some View {
        VStack(spacing: 0) {
            VFSegmented(String(localized: "Pane"), selection: $model.pane, items: FluidModel.Pane.allCases, title: { $0.title })
                .fixedSize()
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, VFSpace.xl)
                .padding(.vertical, VFSpace.m)
            Group {
                switch model.pane {
                case .setup: FluidSetupForm(model: model, design: design)
                case .run: FluidRunPane(model: model)
                case .results: FluidResultsPane(model: model)
                }
            }
        }
    }
}

// MARK: Setup

struct FluidSetupForm: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: FluidModel
    let design: DesignModel
    @State private var importing = false
    @State private var importingB = false

    private var bodies: [String] {
        var seen: [String] = []
        for m in design.scene.meshes where !seen.contains(m.body) { seen.append(m.body) }
        return seen
    }

    private static let stl = UTType(filenameExtension: "stl") ?? .data

    var body: some View {
        Form {
            templateSection
            if model.setup.template.takesPart { partSection }
            fluidSection
            motionSection
            gridSection
            if model.setup.template == .propellerBench { acousticsSection }
            runSection
            if model.setup.template == .propellerBench { compareSection }
            issuesSection
        }
        .formStyle(.grouped)
        .vfDisabled(model.running, reason: String(localized: "Locked while the case runs. Cancel to edit."))
        .fileImporter(isPresented: $importing, allowedContentTypes: [Self.stl, .data]) { r in
            if case .success(let url) = r { model.useFile(url) }
        }
        .fileImporter(isPresented: $importingB, allowedContentTypes: [Self.stl, .data]) { r in
            if case .success(let url) = r { model.useFile(url, forB: true) }
        }
    }

    private var templateSection: some View {
        Section {
            LabeledContent("Template") {
                VFMenuPicker(String(localized: "Template"), selection: $model.setup.template, items: FluidSetup.Template.allCases, title: { $0.title })
            }
            if let info = model.templates.first(where: { $0.name == model.setup.template.rawValue }) {
                Text(info.description).font(VFFont.small).foregroundStyle(theme.inkSecondary)
            }
            Button { model.loadProp5Example() } label: { Label("Example: prop5 vs Gemfan 51466", systemImage: "fan.badge.automatic") }
                .buttonStyle(.vfSecondary)
        } header: {
            Text("Case")
        }
    }

    private func partMenu(_ current: FluidSetup.Source, forB: Bool) -> some View {
        Menu {
            Button {
                if forB { model.setup.propB.source = .builtIn } else { model.setup.source = .builtIn }
            } label: { Label(model.setup.template == .externalAero ? "Built-in sphere" : "Built-in test rotor", systemImage: "fan") }
            if !bodies.isEmpty {
                Section("Bodies of the design") {
                    ForEach(bodies, id: \.self) { b in
                        Button { model.useBody(b, scene: design.scene, forB: forB) } label: { Label(b, systemImage: "cube") }
                    }
                }
            }
            Button { if forB { importingB = true } else { importing = true } } label: { Label("Open STL File…", systemImage: "doc") }
        } label: {
            Label(model.sourceName(current), systemImage: "cube.transparent").labelStyle(.titleAndIcon)
        }
        .menuStyle(.vfPill)
        .accessibilityLabel(forB ? "Part of propeller B" : "Part")
        .accessibilityValue(model.sourceName(current))
    }

    private var partSection: some View {
        Section {
            LabeledContent("Part") { partMenu(model.setup.source, forB: false) }
            if model.setup.template == .propellerBench {
                TextField("Name", text: $model.setup.name)
            }
        } header: {
            Text("Part")
        } footer: {
            Text(model.setup.template == .propellerBench
                 ? "Millimetres, hub at the origin, turning about the axis below."
                 : "Millimetres, in the tunnel as placed.")
        }
    }

    private var fluidSection: some View {
        Section {
            LabeledContent("Fluid") {
                VFSegmented(String(localized: "Fluid"), selection: $model.setup.fluid, items: FluidSetup.FluidKind.allCases, title: { $0.title }).fixedSize()
            }
            if model.setup.fluid == .custom {
                NumberRow(String(localized: "Density"), value: $model.setup.customRho, unit: "kg/m³", range: 1e-3...20_000, step: 0.1)
                NumberRow(String(localized: "Kinematic viscosity"), value: $model.setup.customNu, unit: "m²/s", range: 1e-8...1, step: 1e-6)
                NumberRow(String(localized: "Speed of sound"), value: $model.setup.customC, unit: "m/s", range: 1...10_000, step: 10)
            } else {
                NumberRow(String(localized: "Temperature"), value: $model.setup.temperatureC, unit: "°C", range: -40...150, step: 1)
            }
            if let v = model.validations.first, let rho = v.fluidRho, let nu = v.fluidNu {
                Text("ρ \(VFFormat.number(rho, digits: 3)) kg/m³, ν \(VFFormat.significant(nu, digits: 3)) m²/s, c \(VFFormat.number(v.fluidC ?? .nan, digits: 0)) m/s")
                    .font(VFFont.small).foregroundStyle(theme.inkSecondary).monospacedDigit()
            }
        } header: {
            Text("Fluid")
        }
    }

    @ViewBuilder private var motionSection: some View {
        Section {
            switch model.setup.template {
            case .propellerBench:
                NumberRow(String(localized: "Speed"), value: $model.setup.rpm, unit: "rpm", range: -100_000...100_000, step: 100)
                LabeledContent("Axis") {
                    VFSegmented(String(localized: "Axis"), selection: $model.setup.axis, items: FluidSetup.Axis.allCases, title: { $0.title }).fixedSize()
                }
                NumberRow(String(localized: "Diameter"), value: $model.setup.diameter, unit: "mm", range: 1...5_000, step: 1)
                NumberRow(String(localized: "Blades"), value: $model.setup.blades, unit: "", range: 1...12, step: 1)
                if let v = model.validations.first, let m = v.physicalMach {
                    LabeledContent("Tip Mach") {
                        Text(VFFormat.number(m, digits: 2)).foregroundStyle(m > 0.3 ? theme.warning : theme.inkSecondary).monospacedDigit()
                    }
                }
            case .externalAero:
                NumberRow(String(localized: "Free stream"), value: $model.setup.velocity, unit: "m/s", range: 0.001...300, step: 1)
                LabeledContent("Direction") {
                    VFSegmented(String(localized: "Direction"), selection: $model.setup.direction, items: FluidSetup.Axis.allCases, title: { $0.title }).fixedSize()
                }
            case .channel:
                LabeledContent("Kind") {
                    VFSegmented(String(localized: "Kind"), selection: $model.setup.channelKind, items: FluidSetup.ChannelKind.allCases, title: { $0.title }).fixedSize()
                }
                NumberRow(String(localized: "Length"), value: $model.setup.lengthMM, unit: "mm", range: 1...10_000, step: 10)
                NumberRow(String(localized: "Height"), value: $model.setup.heightMM, unit: "mm", range: 0.1...1_000, step: 1)
                NumberRow(String(localized: "Mean velocity"), value: $model.setup.meanVelocity, unit: "m/s", range: 1e-4...50, step: 0.01)
            case .cooling:
                NumberRow(String(localized: "Block"), value: $model.setup.blockC, unit: "°C", range: -40...400, step: 1)
                NumberRow(String(localized: "Inlet"), value: $model.setup.inletC, unit: "°C", range: -40...200, step: 1)
                NumberRow(String(localized: "Air speed"), value: $model.setup.coolingVelocity, unit: "m/s", range: 0.001...20, step: 0.05)
            }
        } header: {
            Text("Motion")
        }
    }

    private var gridSection: some View {
        Section {
            Toggle("Automatic grid", isOn: $model.setup.autoGrid)
            if !model.setup.autoGrid {
                NumberRow(model.setup.template == .propellerBench ? String(localized: "Cells per diameter") : String(localized: "Cells across"),
                          value: $model.setup.cellsPerLength, unit: "", range: 4...512, step: 4)
                if model.setup.template == .propellerBench || model.setup.template == .externalAero {
                    NumberRow(String(localized: "Refinement levels"), value: $model.setup.levels, unit: "", range: 0...4, step: 1)
                }
            }
            FluidEstimateReadout(model: model)
        } header: {
            Text("Domain and refinement")
        } footer: {
            Text("The box, its faces and the refined blocks around the body follow the template. Estimates use 20 MLUPS on the CPU and 150 to 1,250 on the GPU.")
        }
    }

    private var acousticsSection: some View {
        Section {
            Toggle("Far-field noise (FW-H)", isOn: $model.setup.acoustics)
            if model.setup.acoustics {
                NumberRow(String(localized: "Observer distance"), value: $model.setup.observerDistance, unit: "m", range: 0.05...100, step: 0.5)
                ForEach(model.setup.observerAngles.indices, id: \.self) { i in
                    HStack {
                        NumberRow(String(localized: "Observer \(i + 1) angle"), value: Binding(
                            get: { model.setup.observerAngles[safe: i] ?? 0 },
                            set: { if model.setup.observerAngles.indices.contains(i) { model.setup.observerAngles[i] = $0 } }),
                                  unit: "°", range: 0...180, step: 5)
                        VFIconButton("trash", label: String(localized: "Remove observer \(i + 1)"), role: .destructive) {
                            if model.setup.observerAngles.count > 1 { model.setup.observerAngles.remove(at: i) }
                        }
                        .disabled(model.setup.observerAngles.count < 2)
                    }
                }
                Button { model.setup.observerAngles.append(45) } label: { Label("Add Observer", systemImage: "plus") }
                    .buttonStyle(.vfSecondary)
            }
        } header: {
            Text("Acoustics")
        } footer: {
            Text("Angles from the thrust direction, in the plane of the first radial axis.")
        }
    }

    private var runSection: some View {
        Section {
            LabeledContent("Length") {
                VFSegmented(String(localized: "Run length"), selection: $model.setup.length, items: FluidSetup.Length.allCases, title: { l in
                    l == .revolutions && model.setup.template != .propellerBench ? String(localized: "Flow-throughs") : l.title
                }).fixedSize()
            }
            switch model.setup.length {
            case .auto: EmptyView()
            case .revolutions:
                NumberRow(model.setup.template == .propellerBench ? String(localized: "Revolutions") : String(localized: "Flow-throughs"),
                          value: $model.setup.revolutions, unit: "", range: 0.25...100, step: 0.5)
            case .seconds:
                NumberRow(String(localized: "Simulated time"), value: $model.setup.seconds, unit: "s", range: 1e-4...100, step: 0.01)
            }
            LabeledContent("Backend") {
                VFSegmented(String(localized: "Backend"), selection: $model.setup.backend, items: FluidSetup.Backend.allCases, title: { $0.title }).fixedSize()
            }
        } header: {
            Text("Run")
        } footer: {
            Text("Auto takes the GPU when the case has no refinement and no heat; refined and thermal cases run on the CPU.")
        }
    }

    private var compareSection: some View {
        Section {
            Toggle("Compare two propellers", isOn: $model.setup.compare)
            if model.setup.compare {
                LabeledContent("Part B") { partMenu(model.setup.propB.source, forB: true) }
                TextField("Name of B", text: $model.setup.propB.name)
                NumberRow(String(localized: "Speed of B"), value: $model.setup.propB.rpm, unit: "rpm", range: -100_000...100_000, step: 100)
                NumberRow(String(localized: "Blades of B"), value: $model.setup.propB.blades, unit: "", range: 1...12, step: 1)
                Toggle("Thrust sweep", isOn: $model.setup.sweep)
                if model.setup.sweep {
                    Text("Runs each propeller also at \(model.setup.sweepFactors.map { "\(Int(($0 * 100).rounded())) %" }.joined(separator: ", ")) of its speed, one job after another, for the thrust slider.")
                        .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                }
            }
        } header: {
            Text("Comparison")
        } footer: {
            Text("Two separate runs on identical boxes, so neither propeller disturbs the other's inflow or masks its noise.")
        }
    }

    @ViewBuilder private var issuesSection: some View {
        if !model.errors.isEmpty || !model.warnings.isEmpty {
            Section {
                ForEach(model.errors) { e in FluidIssueRow(issue: e, error: true) }
                ForEach(model.warnings) { w in FluidIssueRow(issue: w, error: false) }
            } header: {
                Text("Checks")
            }
        }
    }
}

/// One validation error or warning with its code.
struct FluidIssueRow: View {
    @Environment(\.viaFormTheme) private var theme
    let issue: FluidIssue
    let error: Bool

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: VFSpace.xxs) {
                Text(issue.message).font(VFFont.row).foregroundStyle(theme.ink).fixedSize(horizontal: false, vertical: true)
                Text(issue.path.map { "\(issue.code), \($0)" } ?? issue.code).font(VFFont.micro).foregroundStyle(theme.inkSecondary)
            }
        } icon: {
            Image(systemName: error ? "xmark.octagon.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(error ? theme.danger : theme.warning)
        }
        .accessibilityElement(children: .combine)
    }
}

/// Cells, memory and estimated wall time on CPU and GPU, from `estimate`.
struct FluidEstimateReadout: View {
    @Environment(\.viaFormTheme) private var theme
    let model: FluidModel

    var body: some View {
        if let t = model.totals {
            VStack(alignment: .leading, spacing: VFSpace.xs) {
                LabeledContent("Cells") {
                    Text(model.estimates.map { e in
                        e.cellsPerLevel.count > 1 ? "\(e.cells.formatted()) (\(e.cellsPerLevel.map { $0.formatted() }.joined(separator: " + ")))" : e.cells.formatted()
                    }.joined(separator: ", "))
                }
                LabeledContent("Memory") {
                    Text("CPU \(FluidText.gb(t.memCPU)), GPU \(FluidText.gb(t.memGPU))")
                }
                LabeledContent("Estimated time") {
                    Text("CPU \(readableDuration(t.wallCPU)), GPU \(t.wallGPU.map(readableDuration) ?? String(localized: "not available"))")
                }
                if let e = model.estimates.first {
                    LabeledContent("Finest cell") { Text(VFFormat.length(e.cell, digits: 2)) }
                    LabeledContent("Steps") { Text(e.steps.formatted()) }
                }
            }
            .font(VFFont.small)
            .foregroundStyle(theme.inkSecondary)
            .monospacedDigit()
        } else if model.checking {
            HStack(spacing: VFSpace.s) {
                ProgressView().controlSize(.small)
                Text("Sizing the case…").font(VFFont.small).foregroundStyle(theme.inkSecondary)
            }
        }
    }
}

// MARK: Run

/// The running job: step, simulated time, residual and the live loads, then the queue.
struct FluidRunPane: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: FluidModel

    var body: some View {
        Form {
            if let r = model.activeRun ?? model.runs.last {
                Section {
                    LabeledContent("Case") { Text(r.label) }
                    LabeledContent("State") { Text(FluidText.state(r.state)) }
                    LabeledContent("Step") { Text("\(r.progress.step.formatted()) of \(r.progress.steps.formatted())") }
                    LabeledContent("Simulated time") { Text(FluidText.seconds(r.progress.timeS)) }
                    LabeledContent("Residual") { Text(r.progress.residual.isFinite ? VFFormat.significant(r.progress.residual, digits: 3) : "–") }
                    LabeledContent("Phase") { Text(r.progress.phase.isEmpty ? "–" : r.progress.phase) }
                    LabeledContent("Elapsed") { Text("\(readableDuration(r.progress.wallS)), \(readableDuration(r.progress.etaS)) left") }
                    ProgressView(value: min(max(r.progress.fraction, 0), 1)).accessibilityLabel("Run progress")
                    if let e = r.error { FluidIssueRow(issue: FluidIssue(code: "run", message: e), error: true) }
                } header: {
                    Text("Progress")
                }
                .monospacedDigit()
                Section {
                    FluidLiveChart(series: model.liveSeries)
                        .frame(height: 160)
                } header: {
                    Text("Live loads")
                } footer: {
                    Text("Thrust of the first body at each report; the result averages over the last part of the run.")
                }
            } else {
                Section {
                    Text("No run yet. Set up the case, then Run.").foregroundStyle(theme.inkSecondary)
                }
            }
            if model.runs.count > 1 {
                Section {
                    ForEach(model.runs) { r in
                        HStack {
                            Text(r.label)
                            Spacer()
                            Text(FluidText.state(r.state)).foregroundStyle(r.state == .failed ? theme.danger : theme.inkSecondary)
                        }
                    }
                } header: {
                    Text("Jobs")
                }
            }
            if model.running {
                Section {
                    Button(role: .destructive) { model.cancel() } label: { Label("Cancel Run", systemImage: "stop.fill") }
                        .buttonStyle(.vfSecondary)
                }
            }
        }
        .formStyle(.grouped)
    }
}

/// Thrust against simulated time while the run goes.
struct FluidLiveChart: View {
    @Environment(\.viaFormTheme) private var theme
    let series: [(t: Double, thrust: Double, power: Double)]

    var body: some View {
        if series.count < 2 {
            Text("Waiting for reports…").font(VFFont.small).foregroundStyle(theme.inkSecondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            Chart(Array(series.enumerated()), id: \.offset) { _, p in
                LineMark(x: .value("Time (ms)", p.t * 1000), y: .value("Thrust (N)", p.thrust))
                    .foregroundStyle(theme.accent)
            }
            .chartXAxisLabel("ms")
            .chartYAxisLabel("N")
            .accessibilityLabel("Live thrust chart")
        }
    }
}

// MARK: Results

struct FluidResultsPane: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: FluidModel
    @State private var listening: FluidAudio.Source?
    @State private var listeningKey: String?
    @State private var opening = false

    var body: some View {
        Form {
            if let a = model.resultA {
                if let note = model.openedNote {
                    Section { Label(note, systemImage: "doc.text").font(VFFont.small).foregroundStyle(theme.inkSecondary) }
                }
                if let b = model.resultB { compareSection(a, b) } else { loadsSection(a, title: a.name) }
                if model.resultB != nil {
                    loadsSection(a, title: a.name)
                    loadsSection(model.resultB!, title: model.resultB!.name)
                }
                if !a.observers.isEmpty { acousticsSection(a, tag: "A") }
                if let b = model.resultB, !b.observers.isEmpty { acousticsSection(b, tag: "B") }
                if !a.warnings.isEmpty {
                    Section {
                        ForEach(a.warnings) { w in FluidIssueRow(issue: w, error: false) }
                    } header: { Text("Warnings") }
                }
                Section {
                    LabeledContent("Backend") { Text(a.backend) }
                    LabeledContent("Steps") { Text(a.steps.formatted()) }
                    LabeledContent("Simulated time") { Text(FluidText.seconds(a.timeS)) }
                    if let w = a.wallS { LabeledContent("Wall time") { Text(readableDuration(w)) } }
                    LabeledContent("Case hash") { Text(a.caseHash).font(VFFont.mono) }
                } header: { Text("Provenance") }
            } else {
                Section {
                    Text("No result yet.").foregroundStyle(theme.inkSecondary)
                    Button { opening = true } label: { Label("Open Result…", systemImage: "folder") }.buttonStyle(.vfSecondary)
                }
            }
        }
        .formStyle(.grouped)
        .monospacedDigit()
        .fileImporter(isPresented: $opening, allowedContentTypes: [.json]) { r in
            if case .success(let url) = r { model.openResult(url) }
        }
        .onDisappear { FluidAudio.shared.stop() }
    }

    private func loadsSection(_ r: FluidResult, title: String) -> some View {
        Section {
            ForEach(r.bodies) { b in
                if r.bodies.count > 1 { Text(b.name).font(VFFont.rowEmphasis) }
                if let t = b.thrust { kv("Thrust", FluidText.value(t, "N", std: b.thrustStd)) }
                if let q = b.axisTorque { kv("Shaft torque", FluidText.value(-q, "N m")) }
                if let p = b.power { kv("Shaft power", FluidText.value(p, "W", std: b.powerStd)) }
                if let v = b.ct { kv("CT", VFFormat.significant(v, digits: 3)) }
                if let v = b.cp { kv("CP", VFFormat.significant(v, digits: 3)) }
                if let v = b.fm { kv("Figure of merit", VFFormat.number(v, digits: 3)) }
                if let v = b.tipMach { kv("Tip Mach", VFFormat.number(v, digits: 3), warn: v > 0.3) }
                if let v = b.drag { kv("Drag", FluidText.value(v, "N")) }
                if let v = b.lift { kv("Lift", FluidText.value(v, "N")) }
                if let v = b.cd { kv("cD", VFFormat.number(v, digits: 3)) }
                if let v = b.cl { kv("cL", VFFormat.number(v, digits: 3)) }
                if let v = b.reynolds { kv("Reynolds", VFFormat.significant(v, digits: 3)) }
            }
            if let dp = r.pressureDrop { kv("Pressure drop", FluidText.value(dp, "Pa")) }
            if let h = r.heatW { kv("Heat to the fluid", FluidText.value(h, "W")) }
            if let c = r.outletC { kv("Outlet temperature", "\(VFFormat.number(c, digits: 1)) °C") }
            if r.cancelled {
                Label("Cancelled: means since the last check", systemImage: "pause.circle").font(VFFont.small).foregroundStyle(theme.warning)
            }
        } header: {
            Text(title.isEmpty ? String(localized: "Loads") : String(localized: "Loads, \(title)"))
        }
    }

    private func kv(_ k: LocalizedStringKey, _ v: String, warn: Bool = false) -> some View {
        LabeledContent(k) { Text(v).foregroundStyle(warn ? theme.warning : theme.ink) }
    }

    private func compareSection(_ a: FluidResult, _ b: FluidResult) -> some View {
        Section {
            Grid(alignment: .trailing, horizontalSpacing: VFSpace.l, verticalSpacing: VFSpace.s) {
                GridRow {
                    Text("").gridColumnAlignment(.leading)
                    Text(a.name).font(VFFont.rowEmphasis)
                    Text(b.name).font(VFFont.rowEmphasis)
                    Text("B − A").font(VFFont.rowEmphasis)
                }
                ForEach(FluidCompare.rows(a, b)) { row in
                    GridRow {
                        Text(row.unit.isEmpty ? row.label : "\(row.label), \(row.unit)").gridColumnAlignment(.leading)
                        Text(row.a.map { VFFormat.significant($0, digits: 3) } ?? "–")
                        Text(row.b.map { VFFormat.significant($0, digits: 3) } ?? "–")
                        Text(row.percent.map { String(format: "%+.1f %%", $0) } ?? row.delta.map { String(format: "%+.2f", $0) } ?? "–")
                    }
                }
            }
            .font(VFFont.small)
            sweepSlider
        } header: {
            Text("Comparison")
        }
    }

    @ViewBuilder private var sweepSlider: some View {
        if let range = model.commonThrust, let sa = model.sweepA, let sb = model.sweepB {
            VStack(alignment: .leading, spacing: VFSpace.s) {
                Slider(value: $model.thrustPick, in: range) { Text("Thrust") }
                    .accessibilityValue(FluidText.value(model.thrustPick, "N"))
                Text("At \(FluidText.value(model.thrustPick, "N")) thrust").font(VFFont.rowEmphasis)
                ForEach([(sa, model.resultA?.name ?? "A"), (sb, model.resultB?.name ?? "B")], id: \.1) { s, name in
                    if let p = s.at(thrust: model.thrustPick) {
                        Text("\(name): \(Int(p.rpm.rounded())) rpm, \(FluidText.value(p.power, "W"))\(p.dba.map { ", \(VFFormat.number($0, digits: 1)) dBA" } ?? "")")
                            .font(VFFont.small)
                    }
                }
                Text("Read between the swept runs by linear interpolation.").font(VFFont.micro).foregroundStyle(theme.inkSecondary)
            }
        } else {
            Text(model.setup.sweep ? "The thrust slider appears once both sweeps have two finished runs with overlapping thrust."
                 : "Turn on Thrust sweep in Setup to compare at equal thrust.")
                .font(VFFont.small).foregroundStyle(theme.inkSecondary)
        }
    }

    private func acousticsSection(_ r: FluidResult, tag: String) -> some View {
        let i = min(model.observer, max(r.observers.count - 1, 0))
        let o = r.observers[i]
        let key = "\(tag)|\(r.caseHash)|\(o.name)"
        return Section {
            if r.observers.count > 1 {
                LabeledContent("Observer") {
                    VFMenuPicker(String(localized: "Observer"), selection: $model.observer, items: Array(r.observers.indices), title: { r.observers[$0].name })
                }
            } else {
                LabeledContent("Observer") { Text(o.name) }
            }
            if let e = o.error {
                FluidIssueRow(issue: FluidIssue(code: "acoustics", message: e), error: false)
            } else {
                HStack(alignment: .firstTextBaseline, spacing: VFSpace.m) {
                    Text(o.dba.map { VFFormat.number($0, digits: 1) } ?? "–").font(VFFont.hud).foregroundStyle(theme.ink)
                    VStack(alignment: .leading, spacing: VFSpace.xxs) {
                        Text("dBA").font(VFFont.rowEmphasis)
                        Text("OASPL \(o.oaspl.map { VFFormat.number($0, digits: 1) } ?? "–") dB").font(VFFont.small).foregroundStyle(theme.inkSecondary)
                    }
                }
                .accessibilityElement(children: .combine)
                FluidSpectrumChart(observer: o, bpf: r.bladePassingHz).frame(height: 150)
                if !o.tones.isEmpty {
                    ForEach(o.tones.prefix(5)) { t in
                        LabeledContent("Tone \(t.harmonic) × BPF") { Text("\(VFFormat.number(t.fHz, digits: 0)) Hz, \(VFFormat.number(t.splDb, digits: 1)) dB") }
                    }
                }
                if let v = o.loudnessSone { kv("Loudness", "\(VFFormat.number(v, digits: 1)) sone (\(VFFormat.number(o.loudnessPhon ?? .nan, digits: 0)) phon)") }
                if let v = o.sharpness { kv("Sharpness", "\(VFFormat.number(v, digits: 2)) acum") }
                if let v = o.tonality { kv("Tonality", "\(VFFormat.number(v, digits: 2)) tu") }
                if let v = o.annoyance { kv("Annoyance", VFFormat.number(v, digits: 1)) }
                Button {
                    listening = FluidAudio.shared.toggle(o, key: key)
                    listeningKey = listening == nil ? nil : key
                } label: {
                    Label(listeningKey == key ? "Stop" : "Listen", systemImage: listeningKey == key ? "stop.fill" : "speaker.wave.2.fill")
                }
                .buttonStyle(.vfSecondary)
                Text(FluidText.listenNote(o, playing: listeningKey == key ? listening : nil))
                    .font(VFFont.micro).foregroundStyle(theme.inkSecondary)
            }
        } header: {
            Text(model.resultB == nil ? String(localized: "Acoustics") : String(localized: "Acoustics, \(r.name)"))
        }
    }
}

/// The narrowband spectrum (Welch) on a log frequency axis, the tones marked.
struct FluidSpectrumChart: View {
    @Environment(\.viaFormTheme) private var theme
    let observer: FluidResult.Observer
    let bpf: Double?

    var body: some View {
        let pts = zip(observer.spectrumHz, observer.spectrumDb).filter { $0.0 > 10 && $0.1.isFinite }
        if pts.count < 2 {
            Text("No spectrum").font(VFFont.small).foregroundStyle(theme.inkSecondary)
        } else {
            Chart {
                ForEach(Array(pts.enumerated()), id: \.offset) { _, p in
                    LineMark(x: .value("Frequency (Hz)", p.0), y: .value("Level (dB)", p.1))
                        .foregroundStyle(theme.accent)
                }
                ForEach(observer.tones.filter { $0.fHz > 10 }) { t in
                    PointMark(x: .value("Frequency (Hz)", t.fHz), y: .value("Level (dB)", t.splDb))
                        .foregroundStyle(theme.warning)
                        .symbolSize(30)
                }
            }
            .chartXScale(type: .log)
            .chartXAxisLabel("Hz")
            .chartYAxisLabel("dB")
            .accessibilityLabel("Noise spectrum at \(observer.name)")
        }
    }
}

// MARK: Words

enum FluidText {
    static func gb(_ v: Double) -> String { v < 1 ? "\(Int((v * 1024).rounded())) MB" : "\(VFFormat.number(v, digits: 2)) GB" }

    static func seconds(_ s: Double) -> String {
        s < 0.1 ? "\(VFFormat.number(s * 1000, digits: 2)) ms" : "\(VFFormat.number(s, digits: 3)) s"
    }

    static func value(_ v: Double, _ unit: String, std: Double? = nil) -> String {
        let base = "\(VFFormat.significant(v, digits: 4)) \(unit)"
        guard let std, std.isFinite, std > 0 else { return base }
        return "\(base) ± \(VFFormat.significant(std, digits: 2))"
    }

    static func state(_ s: FluidRun.State) -> String {
        switch s {
        case .queued: String(localized: "Queued")
        case .running: String(localized: "Running")
        case .cancelling: String(localized: "Cancelling")
        case .done: String(localized: "Done")
        case .cancelled: String(localized: "Cancelled")
        case .failed: String(localized: "Failed")
        }
    }

    @MainActor
    static func progress(_ r: FluidRun) -> String {
        let p = r.progress
        let pct = Int((p.fraction * 100).rounded())
        let res = p.residual.isFinite ? VFFormat.significant(p.residual, digits: 2) : "–"
        return String(localized: "\(r.label): step \(p.step) of \(p.steps), \(seconds(p.timeS)), residual \(res), \(pct) %")
    }

    static func headline(_ r: FluidResult) -> String {
        if let m = r.main, let t = m.thrust, let p = m.power {
            let noise = r.loudest?.dba.map { ", \(VFFormat.number($0, digits: 1)) dBA" } ?? ""
            return String(localized: "Thrust \(value(t, "N")), power \(value(p, "W"))\(noise)")
        }
        if let m = r.main, let cd = m.cd { return String(localized: "cD \(VFFormat.number(cd, digits: 3))") }
        if let dp = r.pressureDrop { return String(localized: "Pressure drop \(value(dp, "Pa"))") }
        if let h = r.heatW { return String(localized: "Heat \(value(h, "W"))") }
        return String(localized: "Finished in \(r.steps) steps")
    }

    @MainActor
    static func estimateLine(_ m: FluidModel) -> String {
        guard let t = m.totals else { return String(localized: "Checking the case…") }
        let gpu = t.wallGPU.map { String(localized: ", GPU \(readableDuration($0))") } ?? ""
        return String(localized: "\(t.cells.formatted()) cells, about \(readableDuration(t.wallCPU)) on the CPU\(gpu)")
    }

    static func listenNote(_ o: FluidResult.Observer, playing: FluidAudio.Source?) -> String {
        let source: FluidAudio.Source = playing ?? ((o.signalDt != nil && o.signal.count >= 32) ? .signal(seconds: Double(o.signal.count) * (o.signalDt ?? 0)) : .synthesis)
        switch source {
        case .signal(let s):
            return String(localized: "Plays the computed FW-H pressure at this observer (\(seconds(s)) recorded, looped), level normalised.")
        case .synthesis:
            return String(localized: "The result has spectra only: synthesised from the blade tones plus noise shaped to the third-octave levels, level normalised.")
        }
    }
}

// MARK: Snapshot

/// `--fluid-snapshot=<path>`: the Mac window with the Fluid workspace as a PNG, once it has
/// settled (the docs' screenshots, docs/fluid/screens).
enum FluidSnapshot {
    static var path: String? {
        ProcessInfo.processInfo.arguments.first { $0.hasPrefix("--fluid-snapshot=") }.map { String($0.dropFirst(17)) }
    }

    @MainActor
    static func schedule() {
        #if os(macOS)
        guard path != nil else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(4))
            write()
        }
        #endif
    }

    /// `--fluid-render=<png>`: the Fluid workspace drawn into an off-screen window of 1600 by
    /// 1000 points and written as a PNG, then the app quits. For screenshots from a session with
    /// no visible desktop (a locked screen opens no windows).
    @MainActor
    static func renderIfAsked() {
        #if os(macOS)
        guard let out = ProcessInfo.processInfo.arguments.first(where: { $0.hasPrefix("--fluid-render=") }).map({ String($0.dropFirst(15)) }) else { return }
        let size = NSSize(width: 1600, height: 1000)
        let design = DesignModel()
        let root = FluidWorkspaceView(design: design, compact: false)
            .viaFormTheme()
            .frame(width: size.width, height: size.height)
        let host = NSHostingView(rootView: root)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: NSRect(x: -4000, y: -4000, width: size.width, height: size.height),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        window.orderBack(nil)
        let until = Date().addingTimeInterval(5)
        while Date() < until { RunLoop.main.run(until: Date().addingTimeInterval(0.05)); host.layoutSubtreeIfNeeded() }
        compose(host, to: out)
        exit(0)
        #endif
    }

    #if os(macOS)
    @MainActor
    static func write() {
        guard let path, let view = NSApp.windows.first(where: { $0.isVisible && $0.contentView != nil })?.contentView else { return }
        compose(view, to: path)
    }

    /// The view as a PNG, with the Metal-drawn 3D views' own stills under the rest.
    @MainActor
    static func compose(_ view: NSView, to path: String) {
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        // The 3D view draws through Metal: its own still goes under the rest of the window.
        func scenes(_ v: NSView) -> [SCNView] { (v as? SCNView).map { [$0] } ?? v.subviews.flatMap(scenes) }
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
    }
    #endif
}
