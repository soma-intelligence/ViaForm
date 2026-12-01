#if os(macOS)
import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// The Drawing workspace's ribbon (Fusion's Drawing toolbar): panels in order, each item a tool
/// or an action. Items whose engine commands come with a later milestone stay visible, disabled.
@MainActor
enum DeskDrawingRibbon {
    enum Action: Equatable { case tool(DrawingTool), move, delete, renumber, exportPDF, exportDXF }

    struct Item: Identifiable, Equatable {
        var title: String
        var symbol: String
        var action: Action
        var enabled: Bool
        var id: String { title }
    }

    struct Panel: Identifiable, Equatable {
        var name: String
        var items: [Item]
        var id: String { name }
    }

    static let tabs = ["DRAWING", "MANAGE"]

    /// Every item runs since milestone M5.
    nonisolated static func shipped(_ a: Action) -> Bool {
        switch a {
        case .tool(let t): t.available
        default: true
        }
    }

    static func panels(enabled: (Action) -> Bool = shipped) -> [Panel] {
        func tool(_ t: DrawingTool) -> Item { Item(title: t.title, symbol: t.symbol, action: .tool(t), enabled: enabled(.tool(t))) }
        func act(_ title: String, _ symbol: String, _ a: Action) -> Item { Item(title: title, symbol: symbol, action: a, enabled: enabled(a)) }
        return [
            Panel(name: "CREATE", items: [tool(.baseView), tool(.projectedView), tool(.sectionView), tool(.detailView), tool(.partialView)]),
            Panel(name: "MODIFY", items: [act(String(localized: "Move"), "arrow.up.and.down.and.arrow.left.and.right", .move),
                                          act(String(localized: "Delete"), "trash", .delete)]),
            Panel(name: "GEOMETRY", items: [tool(.centerMark), tool(.centerline)]),
            Panel(name: "DIMENSIONS", items: [tool(.dimension(.linear)), tool(.dimension(.ordinate)), tool(.dimension(.chain)), tool(.holeCallout)]),
            Panel(name: "TEXT", items: [tool(.text)]),
            Panel(name: "TABLES", items: [tool(.bomTable), tool(.balloon), act(String(localized: "Renumber"), "arrow.clockwise.circle", .renumber)]),
            Panel(name: "EXPORT", items: [act("PDF", "doc.richtext", .exportPDF), act("DXF", "square.and.arrow.up", .exportDXF)]),
        ]
    }
}

/// Covers the project window's detail column with the Drawing workspace while a drawing is open.
struct DeskDrawingHost: View {
    let design: DesignModel

    var body: some View {
        let m = DrawingModel.of(design)
        Group {
            if m.isOpen {
                DeskDrawingWorkspace(model: m).transition(.opacity)
            } else {
                Color.clear.allowsHitTesting(false)
            }
        }
        .task {
            DrawingSelfTest.runIfAsked()
            AssembleSelfTest.runIfAsked()
            CompatSelfTest.runIfAsked()
            // Screenshots: `--drawing-demo` opens a drawing of the loaded design.
            await m.demoWhenLoaded()
        }
    }
}

/// The Drawing workspace: ribbon, browser, sheet, sheet strip and status.
struct DeskDrawingWorkspace: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: DrawingModel
    @State private var tab = "DRAWING"

    var body: some View {
        let f = theme.fusion
        VStack(spacing: 0) {
            ribbon
            HStack(spacing: 0) {
                DeskDrawingBrowser(model: model)
                    .frame(width: FusionTokens.browserWidth)
                Rectangle().fill(f.lineSoft).frame(width: 1)
                SheetCanvas(model: model, accent: f.blue)
                    .overlay(alignment: .topTrailing) {
                        if model.tool == .baseView { DeskBaseViewDialog(model: model).padding(VFSpace.overlayInset) }
                        if model.tool == .sectionView || model.tool == .detailView { DeskSectionDetailDialog(model: model).padding(VFSpace.overlayInset) }
                        if DeskDimensionDialog.shows(model) { DeskDimensionDialog(model: model).padding(VFSpace.overlayInset) }
                    }
            }
            sheetStrip
        }
        .background(f.canvas)
        .onAppear { model.syncRevision() }
        .onChange(of: model.design?.snapshot.revision) { _, _ in model.syncRevision() }
        .onKeyPress(.escape) { model.tool = .select; return .handled }
        .onKeyPress(.return) {
            let ordinal: Bool = { if case .dimension(let k) = model.tool { return k == .ordinate || k == .chain } else { return false } }()
            guard model.tool.takesStroke || ordinal || model.reattaching != nil else { return .ignored }
            model.finishTool()
            return .handled
        }
        .onDeleteCommand { model.deleteSelected() }
    }

    private var ribbon: some View {
        let f = theme.fusion
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                FusionTabs(tabs: DeskDrawingRibbon.tabs, tab: $tab)
                Spacer(minLength: 0)
                if !model.orphans.isEmpty {
                    Text(String(localized: "\(model.orphans.count) to review"))
                        .font(FusionTokens.caption.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, VFSpace.s).padding(.vertical, 2)
                        .background(Color.red, in: Capsule())
                        .help(String(localized: "Dimensions and annotations whose edges are gone: see Review in the browser"))
                }
                Button(String(localized: "CLOSE DRAWING")) { model.close() }
                    .buttonStyle(.plain)
                    .font(FusionTokens.tab)
                    .foregroundStyle(f.blue)
                    .padding(.horizontal, VFSpace.l)
                    .keyboardShortcut("w", modifiers: [.command, .shift])
            }
            HStack(alignment: .top, spacing: 0) {
                if tab == "DRAWING" {
                    ForEach(DeskDrawingRibbon.panels()) { panel in
                        VStack(spacing: 2) {
                            HStack(spacing: 2) {
                                ForEach(panel.items) { item in itemButton(item) }
                            }
                            Text(panel.name).font(FusionTokens.caption).foregroundStyle(f.inkSoft)
                        }
                        .padding(.horizontal, VFSpace.s)
                        Rectangle().fill(f.lineSoft).frame(width: 1, height: FusionTokens.panelRow - 10)
                    }
                } else {
                    Text(String(localized: "Drawing standard, projection and units live in the browser's Document Settings."))
                        .font(FusionTokens.row).foregroundStyle(f.inkSoft).padding(VFSpace.l)
                }
                Spacer(minLength: 0)
            }
            .frame(height: FusionTokens.panelRow)
        }
        .background(f.surface)
        .overlay(alignment: .bottom) { Rectangle().fill(f.lineSoft).frame(height: 1) }
    }

    private func itemButton(_ item: DeskDrawingRibbon.Item) -> some View {
        let f = theme.fusion
        let on: Bool = { if case .tool(let t) = item.action { return model.tool == t } else { return false } }()
        return Button { perform(item.action) } label: {
            Image(systemName: item.symbol)
                .font(.system(size: FusionTokens.icon - 4))
                .foregroundStyle(item.enabled ? f.iconTint : f.inkFaint)
                .frame(width: FusionTokens.iconCell.width + 4, height: FusionTokens.iconCell.height)
                .background(on ? f.sketchWash : .clear, in: RoundedRectangle(cornerRadius: 3))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!item.enabled)
        .help(item.enabled ? item.title : String(localized: "\(item.title) (coming in a later update)"))
        .accessibilityLabel(item.title)
    }

    private func perform(_ a: DeskDrawingRibbon.Action) {
        switch a {
        case .tool(let t): model.tool = model.tool == t ? .select : t
        case .move: model.tool = .select; model.say(String(localized: "Drag a selected view to move it"))
        case .delete: model.deleteSelected()
        case .renumber: model.renumberBalloons()
        case .exportPDF: save(type: .pdf, name: model.name + ".pdf") { model.exportPDF(to: $0) }
        case .exportDXF: save(type: UTType(filenameExtension: "dxf") ?? .data, name: model.name + ".dxf") { model.exportDXF(to: $0) }
        }
    }

    private func save(type: UTType, name: String, write: @escaping (URL) -> Void) {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [type]
        panel.nameFieldStringValue = name
        panel.begin { r in if r == .OK, let url = panel.url { write(url) } }
    }

    private var sheetStrip: some View {
        let f = theme.fusion
        return HStack(spacing: VFSpace.xs) {
            ForEach(model.sheets) { s in
                Button { model.show(sheet: s.id) } label: {
                    Text(s.name).font(FusionTokens.row)
                        .padding(.horizontal, VFSpace.m).frame(height: 20)
                        .foregroundStyle(f.ink)
                        .background(model.sheetID == s.id ? f.card : .clear)
                        .overlay(alignment: .bottom) { if model.sheetID == s.id { Rectangle().fill(f.blue).frame(height: 2) } }
                }
                .buttonStyle(.plain)
            }
            Button { model.run("sheet.add", [:]) } label: { Image(systemName: "plus").frame(width: 20, height: 20) }
                .buttonStyle(.plain).foregroundStyle(f.ink).help(String(localized: "Add a sheet"))
            Spacer()
            if model.isUpdating {
                ProgressView().controlSize(.mini)
                Text(model.updateLabel).font(FusionTokens.row).foregroundStyle(f.inkSoft).lineLimit(1)
                Button(String(localized: "Stop")) { model.stopUpdate() }
                    .font(FusionTokens.row)
                    .keyboardShortcut(".", modifiers: .command)
                    .help(String(localized: "Stop updating the views (Command-Period); they keep the last update"))
            } else if let msg = model.message {
                Text(msg).font(FusionTokens.row).foregroundStyle(model.messageIsError ? Color.red : f.inkSoft).lineLimit(1)
            }
        }
        .padding(.horizontal, VFSpace.m)
        .frame(height: 26)
        .background(f.surface)
        .overlay(alignment: .top) { Rectangle().fill(f.lineSoft).frame(height: 1) }
    }
}

/// The browser: Document Settings, then the sheets with their views.
struct DeskDrawingBrowser: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: DrawingModel

    var body: some View {
        let f = theme.fusion
        ScrollView {
            VStack(alignment: .leading, spacing: VFSpace.s) {
                header(String(localized: "DOCUMENT SETTINGS"))
                picker(String(localized: "Standard"), "standard", model.standard, [("iso", "ISO"), ("ansi", "ANSI")])
                picker(String(localized: "Projection"), "projection", model.projection, [("first", String(localized: "First angle")), ("third", String(localized: "Third angle"))])
                picker(String(localized: "Units"), "units", model.units, [("mm", "mm"), ("in", "in")])
                if !model.orphans.isEmpty {
                    header(String(localized: "REVIEW (\(model.orphans.count))"))
                    ForEach(model.orphans) { o in
                        VStack(alignment: .leading, spacing: 2) {
                            Label("\(o.title)\(o.lastValue.map { "  " + $0 } ?? "")", systemImage: o.symbol)
                                .font(FusionTokens.row).foregroundStyle(.red)
                            Text(o.why).font(FusionTokens.caption).foregroundStyle(f.inkSoft).lineLimit(2)
                            if o.isView {
                                Text(String(localized: "Its last lines stay until the body is back or the view is deleted"))
                                    .font(FusionTokens.caption).foregroundStyle(f.inkFaint).lineLimit(2)
                            }
                            HStack(spacing: VFSpace.s) {
                                if o.canReattach { Button(String(localized: "Reattach")) { model.reattach(o) } }
                                if o.isView { Button(String(localized: "Select")) { model.reveal(o) } }
                                Button(o.deleteTitle, role: .destructive) { model.delete(o) }
                            }
                            .controlSize(.small)
                        }
                    }
                }
                header(String(localized: "SHEETS"))
                ForEach(model.sheets) { s in
                    Button { model.show(sheet: s.id) } label: {
                        Label("\(s.name)  \(s.size)", systemImage: "doc").font(FusionTokens.row).foregroundStyle(f.ink)
                    }.buttonStyle(.plain)
                    ForEach(s.views, id: \.self) { v in
                        Button { model.show(sheet: s.id); model.selection = [v] } label: {
                            Label(v, systemImage: "square.dashed").font(FusionTokens.row)
                                .foregroundStyle(model.selection.contains(v) ? f.blue : f.inkSoft)
                        }
                        .buttonStyle(.plain).padding(.leading, VFSpace.l)
                    }
                }
            }
            .padding(VFSpace.m)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(f.surface)
    }

    private func header(_ t: String) -> some View {
        Text(t).font(FusionTokens.header).foregroundStyle(theme.fusion.inkSoft).padding(.top, VFSpace.s)
    }

    private func picker(_ label: String, _ key: String, _ value: String, _ options: [(String, String)]) -> some View {
        Picker(label, selection: Binding(get: { value }, set: { model.run("drawing.settings", [key: $0]) })) {
            ForEach(options, id: \.0) { Text($0.1).tag($0.0) }
        }
        .font(FusionTokens.row)
        .controlSize(.small)
    }
}

/// The Dimension dialog (the inferred kind, tolerance and fit), the Text note and the hints of
/// the annotation and table tools.
struct DeskDimensionDialog: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: DrawingModel
    @State private var tol = "none"
    @State private var plus = 0.1
    @State private var upper = 0.0
    @State private var lower = -0.1
    @State private var fit = "H7"
    @State private var show = "both"

    static func shows(_ m: DrawingModel) -> Bool {
        switch m.tool {
        case .dimension, .text, .centerMark, .centerline, .holeCallout, .bomTable, .balloon: true
        default: m.selectedItem?.hasPrefix("dim:") ?? false
        }
    }

    var body: some View {
        let f = theme.fusion
        VStack(alignment: .leading, spacing: VFSpace.s) {
            Text(model.tool == .select ? String(localized: "DIMENSION") : model.tool.title.uppercased()).font(FusionTokens.header).foregroundStyle(f.inkSoft)
            if model.tool == .text {
                TextField(String(localized: "Note"), text: $model.machine.text).textFieldStyle(.roundedBorder)
            }
            if case .dimension = model.tool, let k = model.machine.dimOverride ?? ToolMachine.inferKind(model.machine.picks) {
                Text(String(localized: "Kind: \(k.rawValue)")).foregroundStyle(f.ink)
            }
            if isDimension {
                Picker(String(localized: "Tolerance"), selection: $tol) {
                    Text(String(localized: "None")).tag("none")
                    Text(String(localized: "Symmetric")).tag("symmetric")
                    Text(String(localized: "Deviation")).tag("deviation")
                    Text(String(localized: "Fit")).tag("fit")
                }
                switch tol {
                case "symmetric":
                    TextField(String(localized: "Plus or minus"), value: $plus, format: .number).textFieldStyle(.roundedBorder)
                case "deviation":
                    TextField(String(localized: "Upper"), value: $upper, format: .number).textFieldStyle(.roundedBorder)
                    TextField(String(localized: "Lower"), value: $lower, format: .number).textFieldStyle(.roundedBorder)
                case "fit":
                    Picker(String(localized: "Class"), selection: $fit) { ForEach(DrawingFits.classes, id: \.self) { Text($0).tag($0) } }
                    Picker(String(localized: "Show"), selection: $show) {
                        Text(String(localized: "Class")).tag("class")
                        Text(String(localized: "Deviations")).tag("deviations")
                        Text(String(localized: "Both")).tag("both")
                    }
                default: EmptyView()
                }
            }
            if model.messageIsError, let m = model.message { InlineError(m) }
            Text(model.tool == .select ? String(localized: "Tolerance applies to the selected dimension") : model.machine.hint)
                .font(FusionTokens.caption).foregroundStyle(f.inkFaint)
        }
        .font(FusionTokens.row)
        .controlSize(.small)
        .padding(VFSpace.l)
        .frame(width: FusionTokens.dialogWidth)
        .background(f.card, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(f.line))
        .onChange(of: tol) { _, _ in push() }
        .onChange(of: plus) { _, _ in push() }
        .onChange(of: upper) { _, _ in push() }
        .onChange(of: lower) { _, _ in push() }
        .onChange(of: fit) { _, _ in push() }
        .onChange(of: show) { _, _ in push() }
    }

    private var isDimension: Bool {
        if case .dimension = model.tool { return true }
        return model.tool == .select && (model.selectedItem?.hasPrefix("dim:") ?? false)
    }

    private func push() {
        model.setTolerance(DrawingFits.tolerance(kind: tol, plus: plus, upper: upper, lower: lower, fit: fit, show: show))
    }
}

/// The Base View dialog: orientation, style and scale, then a click on the sheet places it.
/// The Section View and Detail View dialog: label, scale (detail), flip and hatch pitch
/// (section). Settings apply to the next view placed.
struct DeskSectionDetailDialog: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: DrawingModel
    @State private var label = ""
    @State private var scale = "2:1"
    @State private var flip = false
    @State private var pitch = 2.5

    var body: some View {
        let f = theme.fusion
        let section = model.tool == .sectionView
        VStack(alignment: .leading, spacing: VFSpace.s) {
            Text(section ? String(localized: "SECTION VIEW") : String(localized: "DETAIL VIEW")).font(FusionTokens.header).foregroundStyle(f.inkSoft)
            TextField(String(localized: "Label (next letter when empty)"), text: $label).textFieldStyle(.roundedBorder)
            if section {
                Toggle(String(localized: "Flip direction"), isOn: $flip)
                Stepper(String(localized: "Hatch pitch \(pitch.formatted(.number.precision(.fractionLength(1)))) mm"), value: $pitch, in: 0.5...10, step: 0.5)
            } else {
                Picker(String(localized: "Scale"), selection: $scale) {
                    ForEach(["2:1", "4:1", "5:1", "10:1", "1:1"], id: \.self) { Text($0).tag($0) }
                }
            }
            if model.messageIsError, let m = model.message { InlineError(m) }
            Text(model.machine.hint).font(FusionTokens.caption).foregroundStyle(f.inkFaint)
        }
        .font(FusionTokens.row)
        .controlSize(.small)
        .padding(VFSpace.l)
        .frame(width: FusionTokens.dialogWidth)
        .background(f.card, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(f.line))
        .onAppear(perform: push)
        .onChange(of: label) { _, _ in push() }
        .onChange(of: scale) { _, _ in push() }
        .onChange(of: flip) { _, _ in push() }
        .onChange(of: pitch) { _, _ in push() }
    }

    private func push() {
        var p: [String: Any] = ["scale": scale, "flip": flip, "pitch_mm": pitch]
        let l = label.trimmingCharacters(in: .whitespaces)
        if !l.isEmpty { p["label"] = l }
        model.machine.viewParams = p
    }
}

struct DeskBaseViewDialog: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: DrawingModel
    @State private var orientation = "front"
    @State private var scale = ""
    @State private var hidden = true
    @State private var tangent = false

    static let orientations = ["front", "back", "top", "bottom", "left", "right", "iso_front_right", "iso_front_left", "iso_back_right", "iso_back_left"]

    var body: some View {
        let f = theme.fusion
        VStack(alignment: .leading, spacing: VFSpace.s) {
            Text(String(localized: "BASE VIEW")).font(FusionTokens.header).foregroundStyle(f.inkSoft)
            Picker(String(localized: "Orientation"), selection: $orientation) {
                ForEach(Self.orientations, id: \.self) { Text($0.replacingOccurrences(of: "_", with: " ").capitalized).tag($0) }
            }
            TextField(String(localized: "Scale (fit when empty)"), text: $scale)
                .textFieldStyle(.roundedBorder)
            Toggle(String(localized: "Hidden lines"), isOn: $hidden)
            Toggle(String(localized: "Tangent edges"), isOn: $tangent)
            if !model.bodies.isEmpty {
                Text(String(localized: "Bodies: \(model.bodies.joined(separator: ", "))")).font(FusionTokens.row).foregroundStyle(f.inkSoft)
            }
            if model.messageIsError, let m = model.message { InlineError(m) }
            Text(String(localized: "Click on the sheet to place it")).font(FusionTokens.caption).foregroundStyle(f.inkFaint)
        }
        .font(FusionTokens.row)
        .controlSize(.small)
        .padding(VFSpace.l)
        .frame(width: FusionTokens.dialogWidth)
        .background(f.card, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(f.line))
        .onAppear(perform: push)
        .onChange(of: orientation) { _, _ in push() }
        .onChange(of: scale) { _, _ in push() }
        .onChange(of: hidden) { _, _ in push() }
        .onChange(of: tangent) { _, _ in push() }
    }

    private func push() {
        var p: [String: Any] = ["orientation": orientation, "style": ["hidden": hidden, "tangent": tangent]]
        let s = scale.trimmingCharacters(in: .whitespaces)
        if !s.isEmpty { p["scale"] = s }
        if !model.bodies.isEmpty { p["bodies"] = model.bodies }
        model.machine.baseParams = p
    }
}
#endif
