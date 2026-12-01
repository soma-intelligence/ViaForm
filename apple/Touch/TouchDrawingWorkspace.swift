#if os(iOS)
import SwiftUI

/// The iPad Drawing mode's tool column, in order (Shapr3D grammar: search on top, groups, Done).
@MainActor
enum TouchDrawingColumn {
    struct Entry: Identifiable, Equatable {
        enum Kind: Equatable { case search, header, tool(DrawingTool), export, done }
        var kind: Kind
        var title: String
        var symbol: String
        var enabled = true
        var id: String { title }
    }

    static func entries() -> [Entry] {
        func tool(_ t: DrawingTool) -> Entry { Entry(kind: .tool(t), title: t.title, symbol: t.symbol, enabled: t.available) }
        return [
            Entry(kind: .search, title: String(localized: "Search"), symbol: "magnifyingglass"),
            Entry(kind: .header, title: String(localized: "Views"), symbol: ""),
            tool(.baseView), tool(.projectedView), tool(.sectionView), tool(.detailView), tool(.partialView),
            Entry(kind: .header, title: String(localized: "Annotate"), symbol: ""),
            tool(.dimension(.linear)), tool(.centerMark), tool(.centerline), tool(.holeCallout), tool(.text),
            Entry(kind: .header, title: String(localized: "Tables"), symbol: ""),
            tool(.bomTable), tool(.balloon),
            Entry(kind: .export, title: String(localized: "Export"), symbol: "square.and.arrow.up"),
            Entry(kind: .done, title: String(localized: "Done"), symbol: "checkmark"),
        ]
    }
}

/// Covers the iPad stage with the Drawing mode while a drawing is open, and makes the Create
/// Drawing verb offered with a selected body.
struct TouchDrawingHost: View {
    let design: DesignModel

    var body: some View {
        let m = DrawingModel.of(design)
        Group {
            if m.isOpen { TouchDrawingWorkspace(model: m).transition(.opacity) } else { Color.clear.allowsHitTesting(false) }
        }
        .task {
            DrawingSelfTest.runIfAsked()
            AssembleSelfTest.runIfAsked()
            CompatSelfTest.runIfAsked()
            // Screenshots: `--drawing-demo` opens a drawing of the loaded design.
            await m.demoWhenLoaded()
        }
    }

    /// Create Drawing on the selected bodies (offered with the selection, beside Stress Here).
    @MainActor
    static func createDrawing(_ model: DesignModel) -> ContextAction {
        ContextAction(id: "drawing", title: String(localized: "Create Drawing"), symbol: "doc.richtext") {
            DrawingModel.of(model).open(bodies: model.bodiesInSelection)
        }
    }
}

/// The Drawing mode: tool column on the left, the sheet, a parameter card for the armed tool on
/// the right, the sheet strip at the bottom. Pencil taps place, a finger pans and pinches, Pencil
/// double tap returns to Select.
struct TouchDrawingWorkspace: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: DrawingModel
    @State private var exportURL: URL?
    @State private var lastTool: DrawingTool = .baseView
    @State private var review = false

    var body: some View {
        HStack(spacing: 0) {
            column
            ZStack(alignment: .topTrailing) {
                SheetCanvas(model: model, accent: theme.accent)
                if model.tool == .baseView {
                    TouchBaseViewCard(model: model).frame(width: 300).padding(VFSpace.overlayInset)
                }
                if model.tool == .sectionView || model.tool == .detailView {
                    TouchSectionDetailCard(model: model).frame(width: 300).padding(VFSpace.overlayInset)
                }
                if TouchAnnotateCard.shows(model) {
                    TouchAnnotateCard(model: model).frame(width: 300).padding(VFSpace.overlayInset)
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) { strip }
        }
        .background(theme.chrome)
        .modifier(DrawingPencilToggle(model: model, last: $lastTool))
        .onAppear { model.syncRevision() }
        .onChange(of: model.design?.snapshot.revision) { _, _ in model.syncRevision() }
        .sheet(isPresented: $review) { TouchReviewSheet(model: model) }
    }

    private var column: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: VFSpace.xs) {
                ForEach(TouchDrawingColumn.entries()) { e in
                    switch e.kind {
                    case .header:
                        Text(e.title.uppercased()).font(VFFont.small.weight(.semibold)).foregroundStyle(theme.inkSecondary)
                            .padding(.top, VFSpace.m).padding(.leading, VFSpace.s)
                    default:
                        row(e)
                    }
                }
            }
            .padding(VFSpace.s)
        }
        .frame(width: 200)
        .background(theme.chrome)
    }

    private func row(_ e: TouchDrawingColumn.Entry) -> some View {
        let active: Bool = { if case .tool(let t) = e.kind { return model.tool == t } else { return false } }()
        let item = TouchColumnItem(kind: .extra("drawing." + e.title), title: e.title, subtitle: e.enabled ? nil : String(localized: "Later update"),
                                   symbol: e.symbol, active: active)
        return TouchColumnRow(item: item) { act(e) }
            .disabled(!e.enabled)
            .opacity(e.enabled ? 1 : 0.45)
    }

    private func act(_ e: TouchDrawingColumn.Entry) {
        switch e.kind {
        case .tool(let t): model.tool = model.tool == t ? .select : t
        case .export:
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(model.name).pdf")
            model.exportPDF(to: url)
            exportURL = url
        case .done: model.close()
        case .search, .header: break
        }
    }

    private var strip: some View {
        HStack(spacing: VFSpace.s) {
            ForEach(model.sheets) { s in
                Button(s.name) { model.show(sheet: s.id) }
                    .buttonStyle(.bordered)
                    .tint(model.sheetID == s.id ? theme.accent : .secondary)
            }
            Button { model.run("sheet.add", [:]) } label: { Image(systemName: "plus") }
                .buttonStyle(.bordered)
                .accessibilityLabel(Text("Add Sheet"))
            Menu {
                Button { model.renumberBalloons() } label: { Label("Renumber Balloons", systemImage: "arrow.clockwise.circle") }
                Button { review = true } label: { Label("Review", systemImage: "exclamationmark.triangle") }
            } label: { Image(systemName: "ellipsis.circle") }
                .accessibilityLabel(Text("More"))
            if !model.orphans.isEmpty {
                Button { review = true } label: { Label(String(localized: "Review \(model.orphans.count)"), systemImage: "exclamationmark.triangle.fill") }
                    .buttonStyle(.borderedProminent)
                    .tint(theme.danger)
            }
            Spacer()
            if model.isUpdating {
                ProgressView()
                Text(model.updateLabel).font(VFFont.small).foregroundStyle(theme.inkSecondary).lineLimit(1)
                Button { model.stopUpdate() } label: { Label("Stop", systemImage: "stop.fill") }
                    .buttonStyle(.bordered)
                    .accessibilityLabel(Text("Stop updating the views"))
            } else if let msg = model.message {
                Text(msg).font(VFFont.small).foregroundStyle(model.messageIsError ? theme.danger : theme.inkSecondary).lineLimit(1)
            }
            if let exportURL { ShareLink(item: exportURL) { Label("PDF", systemImage: "square.and.arrow.up") } }
        }
        .padding(.horizontal, VFSpace.l)
        .frame(height: 52)
        .background(.bar)
    }
}

/// The annotate card: the Dimension tool's inferred kind with chips to change it, the tolerance
/// section (also for a selected dimension), the Text note and the other tools' hints.
struct TouchAnnotateCard: View {
    @Bindable var model: DrawingModel
    @State private var tol = "none"
    @State private var plus = 0.1
    @State private var fit = "H7"

    static func shows(_ m: DrawingModel) -> Bool {
        switch m.tool {
        case .dimension, .text, .centerMark, .centerline, .holeCallout, .bomTable, .balloon: true
        default: m.selectedItem?.hasPrefix("dim:") ?? false || m.reattaching != nil
        }
    }

    var body: some View {
        TouchInspectorCard(title: model.tool == .select ? String(localized: "Dimension") : model.tool.title, symbol: model.tool.symbol,
                           subtitle: model.reattaching != nil ? String(localized: "Tap the new edges, then Done") : model.machine.hint) {
            VStack(alignment: .leading, spacing: VFSpace.m) {
                if model.reattaching != nil {
                    Button(String(localized: "Done")) { model.finishTool() }.buttonStyle(.borderedProminent)
                }
                if model.tool == .text {
                    TextField(String(localized: "Note"), text: $model.machine.text).textFieldStyle(.roundedBorder)
                }
                if case .dimension(let k) = model.tool {
                    if k == .ordinate || k == .chain {
                        Button(String(localized: "Done picking")) { model.finishTool() }.buttonStyle(.bordered)
                    } else {
                        let inferred = ToolMachine.inferKind(model.machine.picks)
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: VFSpace.xs) {
                                ForEach([DimKind.linear, .aligned, .angular, .radius, .diameter], id: \.self) { kind in
                                    Button(kind.rawValue.capitalized) { model.machine.dimOverride = model.machine.dimOverride == kind ? nil : kind }
                                        .buttonStyle(.bordered)
                                        .tint((model.machine.dimOverride ?? inferred) == kind ? .accentColor : .secondary)
                                        .controlSize(.small)
                                }
                            }
                        }
                    }
                }
                if isDimension {
                    Picker(String(localized: "Tolerance"), selection: $tol) {
                        Text(String(localized: "None")).tag("none")
                        Text(String(localized: "Symmetric")).tag("symmetric")
                        Text(String(localized: "Fit")).tag("fit")
                    }
                    .pickerStyle(.segmented)
                    if tol == "symmetric" {
                        Stepper(String(localized: "Plus or minus \(plus.formatted(.number.precision(.fractionLength(2))))"), value: $plus, in: 0.01...5, step: 0.01)
                    }
                    if tol == "fit" {
                        Picker(String(localized: "Class"), selection: $fit) { ForEach(DrawingFits.classes, id: \.self) { Text($0).tag($0) } }
                    }
                }
            }
        }
        .onChange(of: tol) { _, _ in push() }
        .onChange(of: plus) { _, _ in push() }
        .onChange(of: fit) { _, _ in push() }
    }

    private var isDimension: Bool {
        if case .dimension = model.tool { return true }
        return model.tool == .select && (model.selectedItem?.hasPrefix("dim:") ?? false)
    }

    private func push() {
        model.setTolerance(DrawingFits.tolerance(kind: tol, plus: plus, upper: 0, lower: 0, fit: fit, show: "both"))
    }
}

/// Review: the dimensions, annotations and balloons whose edges are gone, with Reattach and
/// Delete, and the views whose body is gone (a tap selects one, Delete removes it).
struct TouchReviewSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Bindable var model: DrawingModel

    var body: some View {
        NavigationStack {
            List {
                if model.orphans.isEmpty {
                    Text("Nothing to review: every dimension finds its edges and every view its body.")
                }
                ForEach(model.orphans) { o in
                    Label {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("\(o.title)\(o.lastValue.map { "  " + $0 } ?? "")").foregroundStyle(.red)
                            Text(o.why).font(.footnote).foregroundStyle(.secondary)
                            if o.isView {
                                Text("Its last lines stay until the body is back or the view is deleted.")
                                    .font(.footnote).foregroundStyle(.tertiary)
                            }
                        }
                    } icon: {
                        Image(systemName: o.symbol).foregroundStyle(.red)
                    }
                    .contentShape(Rectangle())
                    .onTapGesture { if o.isView { model.reveal(o); dismiss() } }
                    .swipeActions {
                        Button(role: .destructive) { model.delete(o) } label: { Label(o.deleteTitle, systemImage: "trash") }
                        if o.canReattach {
                            Button { model.reattach(o); dismiss() } label: { Label("Reattach", systemImage: "link") }
                        }
                    }
                }
            }
            .navigationTitle(Text("Review"))
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }
}

/// The Base View card: orientation chips, scale chips, hidden and tangent switches.
/// The Section View and Detail View card: label chips, scale chips (detail), flip and hatch
/// pitch (section). Draw the section line or circle the detail with the Pencil.
struct TouchSectionDetailCard: View {
    @Bindable var model: DrawingModel
    @State private var scale = "2:1"
    @State private var flip = false
    @State private var pitch = 2.5

    var body: some View {
        let section = model.tool == .sectionView
        TouchInspectorCard(title: section ? String(localized: "Section View") : String(localized: "Detail View"),
                           symbol: model.tool.symbol, subtitle: model.machine.hint) {
            VStack(alignment: .leading, spacing: VFSpace.m) {
                if section {
                    Toggle(String(localized: "Flip direction"), isOn: $flip)
                    Stepper(String(localized: "Hatch pitch \(pitch.formatted(.number.precision(.fractionLength(1)))) mm"), value: $pitch, in: 0.5...10, step: 0.5)
                } else {
                    HStack(spacing: VFSpace.xs) {
                        ForEach(["2:1", "4:1", "5:1", "10:1"], id: \.self) { v in
                            Button(v) { scale = v }
                                .buttonStyle(.bordered)
                                .tint(scale == v ? .accentColor : .secondary)
                                .controlSize(.small)
                        }
                    }
                }
            }
        }
        .onAppear(perform: push)
        .onChange(of: scale) { _, _ in push() }
        .onChange(of: flip) { _, _ in push() }
        .onChange(of: pitch) { _, _ in push() }
    }

    private func push() {
        model.machine.viewParams = ["scale": scale, "flip": flip, "pitch_mm": pitch]
    }
}

struct TouchBaseViewCard: View {
    @Bindable var model: DrawingModel
    @State private var orientation = "front"
    @State private var scale = ""
    @State private var hidden = true
    @State private var tangent = false

    private let orientations = ["front", "top", "right", "left", "back", "bottom", "iso_front_right"]
    private let scales = ["", "1:1", "1:2", "2:1", "1:5", "5:1"]

    var body: some View {
        TouchInspectorCard(title: String(localized: "Base View"), symbol: "square.dashed", subtitle: String(localized: "Tap the sheet to place it")) {
            VStack(alignment: .leading, spacing: VFSpace.m) {
                chips(orientations, $orientation) { $0 == "iso_front_right" ? String(localized: "Iso") : $0.capitalized }
                chips(scales, $scale) { $0.isEmpty ? String(localized: "Fit") : $0 }
                Toggle(String(localized: "Hidden lines"), isOn: $hidden)
                Toggle(String(localized: "Tangent edges"), isOn: $tangent)
            }
        }
        .onAppear(perform: push)
        .onChange(of: orientation) { _, _ in push() }
        .onChange(of: scale) { _, _ in push() }
        .onChange(of: hidden) { _, _ in push() }
        .onChange(of: tangent) { _, _ in push() }
    }

    private func chips(_ values: [String], _ sel: Binding<String>, label: @escaping (String) -> String) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: VFSpace.xs) {
                ForEach(values, id: \.self) { v in
                    Button(label(v)) { sel.wrappedValue = v }
                        .buttonStyle(.bordered)
                        .tint(sel.wrappedValue == v ? .accentColor : .secondary)
                        .controlSize(.small)
                }
            }
        }
    }

    private func push() {
        var p: [String: Any] = ["orientation": orientation, "style": ["hidden": hidden, "tangent": tangent]]
        if !scale.isEmpty { p["scale"] = scale }
        if !model.bodies.isEmpty { p["bodies"] = model.bodies }
        model.machine.baseParams = p
    }
}

/// Pencil double tap: back to Select, or to the last tool from Select.
private struct DrawingPencilToggle: ViewModifier {
    let model: DrawingModel
    @Binding var last: DrawingTool

    func body(content: Content) -> some View {
        if #available(iOS 17.5, *) {
            content.onPencilDoubleTap { _ in
                if model.tool != .select { last = model.tool; model.tool = .select } else { model.tool = last }
            }
        } else {
            content
        }
    }
}
#endif
