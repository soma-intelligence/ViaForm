#if os(iOS)
import SwiftUI
import UniformTypeIdentifiers

/// The board sheet's touch tools, as Shapr3D lays them out: a tool column in groups, an option row
/// at the bottom while a tool is active, and parameter cards for rules, net classes, a part and
/// the autoroute. Every action is one `PCBModel` call, so the Mac ribbon and these tools agree.
enum TouchPCBTools {
    enum Group: String, CaseIterable, Identifiable {
        case board, route, copper, rules, output
        var id: String { rawValue }
        var title: String {
            switch self {
            case .board: String(localized: "Board")
            case .route: String(localized: "Route")
            case .copper: String(localized: "Copper")
            case .rules: String(localized: "Rules")
            case .output: String(localized: "Output")
            }
        }
    }

    enum Card: String, Identifiable {
        case rules, netClasses, part, autoroute
        var id: String { rawValue }
    }

    struct Item: Identifiable {
        let id: String
        let symbol: String
        let title: String
        let on: Bool
        let action: () -> Void
    }

    /// The board column, group by group, in the order the column shows them.
    @MainActor
    static func groups(_ model: PCBModel, open: @escaping (Card) -> Void, export: @escaping () -> Void) -> [(Group, [Item])] {
        Group.allCases.map { g in
            let items: [Item] = switch g {
            case .board: [
                Item(id: "outline", symbol: "skew", title: String(localized: "Outline"), on: model.tool == .outline) { model.tool = .outline },
                Item(id: "cutout", symbol: "circle.dashed", title: String(localized: "Cutout"), on: model.tool == .cutout) { model.tool = .cutout },
                Item(id: "update", symbol: PCBSymbol.update, title: String(localized: "Update Board"), on: false) { model.updateBoard() },
            ]
            case .route: [
                Item(id: "route", symbol: PCBSymbol.route, title: String(localized: "Route"), on: model.tool == .route) { model.tool = .route },
                Item(id: "autoroute", symbol: PCBSymbol.routeAll, title: String(localized: "Autoroute"), on: model.routing != nil) { open(.autoroute) },
            ]
            case .copper: [
                Item(id: "zone", symbol: "square.dashed.inset.filled", title: String(localized: "Zone"), on: model.tool == .zone) {
                    if model.zoneNet == nil { model.zoneNet = model.project?.nets.first?.id }
                    model.tool = .zone
                },
                Item(id: "refill", symbol: "arrow.triangle.2.circlepath", title: String(localized: "Refill Zones"), on: false) { model.fillZones() },
            ]
            case .rules: [
                Item(id: "rules", symbol: "ruler", title: String(localized: "Design Rules"), on: false) { open(.rules) },
                Item(id: "classes", symbol: "point.3.connected.trianglepath.dotted", title: String(localized: "Net Classes"), on: false) { open(.netClasses) },
            ]
            case .output: [
                Item(id: "fabrication", symbol: PCBSymbol.export, title: String(localized: "Fabrication Files"), on: false, action: export),
            ]
            }
            return (g, items)
        }
    }

    /// The value chips the option row shows for `tool`, by engine name.
    static func optionChips(_ tool: PCBModel.Tool) -> [String] {
        switch tool {
        case .zone: ["net", "layer", "clearance", "thermal_gap", "spoke_width"]
        case .cutout: ["radius"]
        case .route: ["layer", "width"]
        case .outline: []
        default: []
        }
    }

    /// Writes every fabrication output into a fresh temporary folder, for the file exporter.
    @MainActor
    static func fabricationFolder(_ model: PCBModel) -> (FileWrapper, String)? {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-fab-\(UUID().uuidString)")
        let written = model.exportFabrication(to: dir)
        guard !written.isEmpty, let w = try? FileWrapper(url: dir) else { return nil }
        let name = (model.project?.name).flatMap { $0.isEmpty ? nil : $0 } ?? "board"
        return (w, "\(name) fabrication")
    }
}

/// A folder of fabrication files for `.fileExporter`.
struct PCBFabricationFolder: FileDocument {
    static let readableContentTypes: [UTType] = [.folder]
    let wrapper: FileWrapper
    init(wrapper: FileWrapper) { self.wrapper = wrapper }
    init(configuration: ReadConfiguration) throws { wrapper = configuration.file }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { wrapper }
}

/// The option row at the bottom while a board tool is active: point count, Done and Cancel for the
/// polygon tools, and the tool's values.
struct TouchPCBOptionRow: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: PCBModel

    var body: some View {
        let chips = TouchPCBTools.optionChips(model.tool)
        let polygon = model.tool == .outline || model.tool == .zone
        if polygon || !chips.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: VFSpace.m) {
                    if polygon {
                        Text("\(model.draft.count) points").font(VFFont.row).foregroundStyle(theme.inkSecondary).monospacedDigit()
                    }
                    ForEach(chips, id: \.self) { chip($0) }
                    if polygon {
                        Button(String(localized: "Cancel")) { model.cancelPolygon() }
                            .buttonStyle(.vfSecondary)
                            .disabled(model.draft.isEmpty)
                        Button(String(localized: "Done")) { model.finishPolygon() }
                            .buttonStyle(.vfPrimary)
                            .disabled(model.draft.count < 3)
                    }
                }
                .padding(.horizontal, VFSpace.l).frame(minHeight: VFSize.touchTarget)
            }
            .fixedSize(horizontal: true, vertical: false)
            .vfSurface(.control, radius: VFRadius.touchCapsule)
            .accessibilityIdentifier("pcb.options")
        }
    }

    @ViewBuilder private func chip(_ name: String) -> some View {
        switch name {
        case "net":
            Picker(String(localized: "Net"), selection: Binding(get: { model.zoneNet ?? model.project?.nets.first?.id ?? -1 }, set: { model.zoneNet = $0 })) {
                ForEach(model.project?.nets ?? []) { n in Text(n.name).tag(n.id) }
            }
        case "layer":
            VFSegmented("Copper layer", selection: $model.layer, items: ["F.Cu", "B.Cu"], title: { $0 }).frame(width: 130)
        case "clearance": NumberField(String(localized: "Clearance"), value: $model.zoneSettings.clearance, unit: .length, step: 0.05, width: 70)
        case "thermal_gap": NumberField(String(localized: "Thermal gap"), value: $model.zoneSettings.thermalGap, unit: .length, step: 0.05, width: 70)
        case "spoke_width": NumberField(String(localized: "Spoke"), value: $model.zoneSettings.spokeWidth, unit: .length, step: 0.05, width: 70)
        case "radius": NumberField(String(localized: "Radius"), value: $model.cutoutRadius, unit: .length, step: 0.1, width: 70)
        case "width": NumberField(String(localized: "Width"), value: $model.trackWidth, unit: .length, step: 0.05, width: 70)
        default: EmptyView()
        }
    }
}

/// The parameter cards (sheets) of the board tools.
struct TouchPCBCard: View {
    @Environment(\.viaFormTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Bindable var model: PCBModel
    let card: TouchPCBTools.Card
    var flow: OpaquePointer?
    @State private var rules: [String: Double] = [:]
    @State private var className = ""
    @State private var classClearance = 0.2
    @State private var classWidth = 0.4
    @State private var value: String?
    @State private var error: String?
    @State private var front = true
    @State private var back = true
    @State private var width = 0.25
    @State private var vias = true
    @State private var ripup = true

    var body: some View {
        NavigationStack {
            Form {
                switch card {
                case .rules: rulesForm
                case .netClasses: classesForm
                case .part: partForm
                case .autoroute: autorouteForm
                }
                if let error { Section { InlineError(error) } }
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(String(localized: "Cancel")) { dismiss() } }
                if card != .autoroute {
                    ToolbarItem(placement: .confirmationAction) { Button(String(localized: "Done")) { apply() } }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private var title: String {
        switch card {
        case .rules: String(localized: "Design Rules")
        case .netClasses: String(localized: "Net Classes")
        case .part: selected?.reference ?? String(localized: "Part")
        case .autoroute: String(localized: "Autoroute")
        }
    }

    private var selected: PCBComponent? {
        guard let id = model.selection else { return nil }
        if let c = model.component(id) { return c }
        if let f = model.footprint(id) { return model.component(f.component) }
        return nil
    }

    private func row(_ label: String, _ v: Binding<Double>) -> some View {
        HStack { Text(label); Spacer(); NumberField("", value: v, unit: .length, step: 0.05, width: 84) }
    }

    @ViewBuilder private var rulesForm: some View {
        let r = model.project?.rules ?? PCBRules()
        let rows: [(String, String, Double)] = [
            ("clearance", String(localized: "Clearance"), r.clearance ?? 0.2),
            ("track_width", String(localized: "Track width"), r.track_width ?? 0.25),
            ("min_track_width", String(localized: "Minimum track width"), r.min_track_width ?? 0.15),
            ("via_diameter", String(localized: "Via diameter"), r.via_diameter ?? 0.6),
            ("via_drill", String(localized: "Via drill"), r.via_drill ?? 0.3),
            ("edge_clearance", String(localized: "Edge clearance"), r.edge_clearance ?? 0.3),
            ("route_grid", String(localized: "Routing grid"), r.route_grid ?? 0.25),
        ]
        Section {
            ForEach(rows, id: \.0) { key, label, now in row(label, Binding(get: { rules[key] ?? now }, set: { rules[key] = $0 })) }
        }
    }

    @ViewBuilder private var classesForm: some View {
        Section(String(localized: "Classes")) {
            let classes = model.project?.net_classes ?? []
            if classes.isEmpty { Text("No net classes yet: every net uses the design rules.").foregroundStyle(theme.inkSecondary) }
            ForEach(classes, id: \.name) { c in
                Button { className = c.name; classClearance = c.clearance; classWidth = c.track_width } label: {
                    HStack { Text(c.name); Spacer(); Text(VFFormat.lengths([c.track_width])).foregroundStyle(theme.inkSecondary) }
                }
            }
        }
        Section(String(localized: "Define")) {
            TextField(String(localized: "Name"), text: $className)
            row(String(localized: "Clearance"), $classClearance)
            row(String(localized: "Track width"), $classWidth)
        }
    }

    @ViewBuilder private var partForm: some View {
        if let c = selected {
            Section {
                HStack {
                    Text("Value")
                    Spacer()
                    TextField("10k", text: Binding(get: { value ?? c.value }, set: { value = $0 })).multilineTextAlignment(.trailing)
                }
            }
            let classes = (model.project?.net_classes ?? []).map(\.name)
            Section(String(localized: "Net classes")) {
                ForEach(Array(Set(c.pins.compactMap(\.net))).sorted(), id: \.self) { id in
                    if let net = model.project?.nets.first(where: { $0.id == id }) {
                        Picker(net.name, selection: Binding(get: { net.class ?? "" }, set: { model.setNetClass(net: id, className: $0.isEmpty ? nil : $0) })) {
                            Text("Default").tag("")
                            ForEach(classes, id: \.self) { Text($0).tag($0) }
                        }
                    }
                }
            }
        } else {
            Text("Tap a part with Select first.").foregroundStyle(theme.inkSecondary)
        }
    }

    @ViewBuilder private var autorouteForm: some View {
        if let st = model.routing {
            Section {
                ProgressView(value: Double(st.done), total: Double(max(st.total, 1)))
                Text(st.total > 0 ? String(localized: "Routing \(st.done) of \(st.total)") : String(localized: "Planning the routes"))
                    .foregroundStyle(theme.inkSecondary)
                Button(String(localized: "Cancel"), role: .destructive) { model.cancelRoute() }
                    .keyboardShortcut(".", modifiers: .command)
            }
        } else {
            Section {
                Toggle(String(localized: "Front copper (F.Cu)"), isOn: $front)
                Toggle(String(localized: "Back copper (B.Cu)"), isOn: $back)
                row(String(localized: "Track width"), $width)
                Toggle(String(localized: "Use vias"), isOn: $vias)
                Toggle(String(localized: "Rip up and retry"), isOn: $ripup)
            }
            Section {
                Button(String(localized: "Run")) {
                    let layers = [front ? "F.Cu" : nil, back ? "B.Cu" : nil].compactMap { $0 }
                    model.autoroute(flow: flow, params: ["layers": layers, "width": width, "vias": vias, "ripup": ripup])
                    dismiss()
                }
                .disabled(!front && !back)
            }
        }
    }

    private func apply() {
        model.message = nil
        switch card {
        case .rules: if !rules.isEmpty { model.setRules(rules) }
        case .netClasses:
            let n = className.trimmingCharacters(in: .whitespaces)
            if !n.isEmpty { model.defineNetClass(name: n, clearance: classClearance, trackWidth: classWidth) }
        case .part:
            if let c = selected, let v = value, v != c.value { model.setValue(component: c.id, value: v) }
        case .autoroute: break
        }
        if model.messageIsError, let m = model.message { error = m; model.message = nil } else { dismiss() }
    }
}

/// The progress card while an autoroute runs: "Routing 12 of 23" and Cancel (also Command-. from a
/// hardware keyboard).
struct TouchPCBRouteProgress: View {
    @Environment(\.viaFormTheme) private var theme
    let model: PCBModel

    var body: some View {
        if let st = model.routing {
            HStack(spacing: VFSpace.m) {
                ProgressView(value: Double(st.done), total: Double(max(st.total, 1))).frame(width: 120)
                Text(st.total > 0 ? String(localized: "Routing \(st.done) of \(st.total)") : String(localized: "Planning the routes"))
                    .font(VFFont.row).foregroundStyle(theme.ink).monospacedDigit()
                Button(String(localized: "Cancel")) { model.cancelRoute() }
                    .buttonStyle(.vfSecondary)
                    .keyboardShortcut(".", modifiers: .command)
            }
            .padding(.horizontal, VFSpace.l).frame(minHeight: VFSize.touchTarget)
            .vfSurface(.floating, radius: VFRadius.touchCapsule)
        }
    }
}
#endif
