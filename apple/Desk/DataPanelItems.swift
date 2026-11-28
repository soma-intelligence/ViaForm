#if os(macOS)
import AppKit
import SwiftUI

/// Sizes of the Data Panel items and the item sheet that have no token.
private enum ItemMetrics {
    static let listMaxHeight: CGFloat = 220
    static let kindIconWidth: CGFloat = 28
    static let kindIconHeight: CGFloat = 24
    static let kindIconSize: CGFloat = 14
    static let headerIconSize: CGFloat = 16
    static let tagSheetWidth: CGFloat = 340
    static let sheetWidth: CGFloat = 720
    static let sheetHeight: CGFloat = 520
    static let reasonsWidth: CGFloat = 280
}

/// What the Data Panel's Items section and the item sheet do, without a window: the self test
/// calls these, the views call the same.
@MainActor
enum DataPanelActions {
    struct Row: Identifiable, Equatable {
        let id: String
        let name: String
        let kind: String
        let symbol: String
        let badge: String
        let dirty: Bool
        let status: VFStatus
        let reason: String
    }

    /// One row per item: kind symbol, name, version badge (its label), worst edge state.
    static func rows(_ items: [CompatItem]) -> [Row] {
        items.map { i in
            Row(id: i.id, name: i.name, kind: i.kind, symbol: symbol(for: i.kind), badge: i.label, dirty: i.dirty,
                status: i.worst.vfStatus, reason: i.worst.title)
        }
    }

    static func symbol(for kind: String) -> String {
        switch kind {
        case "board": "cpu"
        case "firmware": "memorychip"
        case "cable": "cable.connector"
        case "assembly": "square.stack.3d.up"
        case "bought": "shippingbox"
        default: "cube"
        }
    }

    /// The project file the window works on, nil for a plain design.
    static func project(for design: DesignModel) -> URL? {
        guard let c = ProjectFiles.context(for: design), c.flow.isProjectFile, let key = c.flow.documentKey else { return nil }
        return URL(fileURLWithPath: key)
    }

    /// Imports a firmware folder into the firmware item `item` (the selected one), else into a new
    /// item named after the folder. Folders only: the picker is `pickFirmwareFolder`.
    static func importFirmware(folder: URL, into item: String?, compat: CompatModel, project: URL) async {
        compat.error = nil
        var id = item
        if id == nil {
            let name = folder.lastPathComponent
            let new = CompatModel.slug("fw-\(name)")
            // A folder imported before goes into its item again (the files are replaced), not into a second one.
            if compat.items.contains(where: { $0.id == new }) { id = new }
        }
        if id == nil {
            let name = folder.lastPathComponent
            let new = CompatModel.slug("fw-\(name)")
            await compat.add(["id": new, "name": name, "kind": "firmware", "sources": [], "uses": []])
            guard compat.error == nil else { return }
            id = new
        }
        if let id { await compat.importFirmware(item: id, folder: folder) }
        if compat.error == nil { await compat.refresh(project: project) }
    }

    static func pickFirmwareFolder() -> URL? {
        let p = NSOpenPanel()
        p.canChooseDirectories = true
        p.canChooseFiles = false
        p.allowsMultipleSelection = false
        p.prompt = String(localized: "Import")
        p.message = String(localized: "Pick the firmware crate folder.")
        return p.runModal() == .OK ? p.url : nil
    }

    /// Connector references (J1, P2, CN3) of the open board.
    static func connectors(of design: DesignModel) -> [String] {
        guard let pcb = ProjectFiles.context(for: design)?.pcb.project else { return [] }
        return sortedConnectors(pcb.components.map(\.reference))
    }

    /// The references that are connectors (`^(J|P|CN)\d+$`), by prefix and then by number: J2 before J10.
    static func sortedConnectors(_ refs: [String]) -> [String] {
        func key(_ r: String) -> (String, Int) {
            let digits = r.drop { !$0.isNumber }
            return (String(r.prefix(r.count - digits.count)), Int(digits) ?? 0)
        }
        return refs.filter { $0.wholeMatch(of: /(J|P|CN)\d+/) != nil }.sorted { key($0) < key($1) }
    }
}

/// What the item sheet shows and does. The sheet and the self test both drive this.
@MainActor @Observable
final class ItemDetailState {
    enum Tab: String, CaseIterable, Identifiable {
        case versions, compatibility
        var id: String { rawValue }
        var title: String { self == .versions ? String(localized: "Versions") : String(localized: "Compatibility") }
    }

    let item: String
    let compat: CompatModel
    let project: URL
    var tab: Tab = .versions
    var verifying = false
    /// Edges accepted in this sheet; they take effect with the next save.
    private(set) var acceptedPending = 0

    init(item: String, compat: CompatModel, project: URL) {
        self.item = item; self.compat = compat; self.project = project
    }

    var current: CompatItem? { compat.items.first { $0.id == item } }

    func load() async { await compat.loadDetail(item: item, project: project) }

    func addTag(_ label: String, to version: CompatVersion?) async {
        await compat.tag(item: item, label: label, vref: version?.vref, project: project)
        guard compat.error == nil else { return }
        await compat.refresh(project: project)
        await load()
    }

    /// What the reasons list offers on an edge: Accept where the requirement is the accepted
    /// contract, else a hint for what to change.
    enum EdgeAction: Equatable {
        case accept
        case hint(String)
        case none
    }

    func action(for edge: CompatEdge) -> EdgeAction {
        guard edge.state == .broken, edge.provider != nil else { return .none }
        if compat.canAccept(requirer: edge.requirer) { return .accept }
        switch compat.items.first(where: { $0.id == edge.requirer })?.kind {
        case "firmware": return .hint(String(localized: "Change the firmware to match"))
        case "cable": return .hint(String(localized: "Edit the cable to match"))
        default: return .none
        }
    }

    /// Accepts what one broken requirement now points at, for its requirer only.
    func accept(_ edge: CompatEdge) async {
        await compat.accept(item: edge.requirer, use: edge.interface)
        guard compat.error == nil else { return }
        acceptedPending += 1
        await compat.loadBroken(project: project)
        await load()
    }

    func verify(design: DesignModel) async {
        verifying = true
        await compat.verify(project: project, design: design)
        verifying = false
        await load()
    }

    /// One row per edge of the graph: the requirer, what it needs and from whom.
    var reasons: [CompatEdge] { compat.edges }

    func label(of id: String?) -> String {
        guard let id else { return String(localized: "nothing") }
        return compat.graph?.nodes.first { $0.item == id }?.label ?? compat.items.first { $0.id == id }?.name ?? id
    }

    var latestGoodLine: String {
        guard let good = compat.latestGood, !good.isEmpty else { return String(localized: "No verified set yet.") }
        let parts = good.sorted { $0.key < $1.key }.map { id, vref -> String in
            let it = compat.items.first { $0.id == id }
            let label = it?.versions.first { $0.vref == vref }?.label ?? vref
            return "\(it?.name ?? id) \(label)"
        }
        return String(localized: "Latest good set: \(parts.joined(separator: ", "))")
    }
}

// MARK: - Items section

/// The Data Panel's Items section for an open project (Fusion's Data Panel lists the files of a
/// project with their version badges): one row per item, a menu per row, the add buttons below.
struct DataPanelItems: View {
    @Environment(\.viaFormTheme) private var theme
    let model: DesignModel

    private struct DetailRequest: Identifiable { let id: String }
    private struct TagRequest: Identifiable { let id = UUID(); let item: String }

    @State private var detail: DetailRequest?
    @State private var tagging: TagRequest?

    private var compat: CompatModel { CompatModel.of(model) }
    private var project: URL? { DataPanelActions.project(for: model) }

    var body: some View {
        if let project {
            VStack(alignment: .leading, spacing: 0) {
                VFCaption(String(localized: "Items")).padding(.horizontal, VFSpace.l).padding(.top, VFSpace.m)
                list
                // One place at a time: the sheet shows the error while it is open.
                if let e = compat.error, detail == nil {
                    Text(e).font(VFFont.small).foregroundStyle(theme.danger)
                        .padding(.horizontal, VFSpace.l).padding(.top, VFSpace.xs)
                }
                footer(project)
            }
            .task(id: project) {
                await compat.refresh(project: project)
                await compat.loadBroken(project: project)
            }
            .sheet(item: $detail) { r in
                ItemDetailSheet(item: r.id, design: model, project: project)
            }
            .sheet(item: $tagging) { r in
                TagSheet(title: String(localized: "Add Tag")) { label in
                    await compat.tag(item: r.item, label: label, vref: nil, project: project)
                    if compat.error == nil { await compat.refresh(project: project) }
                    return compat.error
                }
            }
        }
    }

    @ViewBuilder private var list: some View {
        let rows = DataPanelActions.rows(compat.items)
        if rows.isEmpty {
            Text("No items yet. Add the suggested ones below.")
                .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                .padding(.horizontal, VFSpace.l).padding(.top, VFSpace.xs)
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(rows) { r in row(r) }
                }
            }
            .frame(maxHeight: ItemMetrics.listMaxHeight)
        }
    }

    private func row(_ r: DataPanelActions.Row) -> some View {
        Button { detail = DetailRequest(id: r.id) } label: {
            HStack(spacing: VFSpace.m) {
                Image(systemName: r.symbol)
                    .font(VFFont.glyph(ItemMetrics.kindIconSize)).foregroundStyle(theme.inkSecondary)
                    .frame(width: ItemMetrics.kindIconWidth, height: ItemMetrics.kindIconHeight)
                    .background(theme.well, in: RoundedRectangle(cornerRadius: VFRadius.control, style: .continuous))
                Text(r.name).font(VFFont.row).foregroundStyle(theme.ink).lineLimit(1)
                Spacer(minLength: VFSpace.s)
                HStack(spacing: VFSpace.xs) {
                    if r.dirty { Circle().fill(theme.accent).frame(width: VFSize.dot, height: VFSize.dot).help(Text("Changed since the last save")) }
                    Text(r.badge).font(VFFont.micro).foregroundStyle(theme.ink)
                }
                .padding(.horizontal, VFSpace.s).padding(.vertical, VFSpace.xxs)
                .background(theme.well, in: RoundedRectangle(cornerRadius: VFRadius.mark, style: .continuous))
                VFStatusDot(status: r.status, reason: r.reason)
            }
            .padding(.horizontal, VFSpace.l).padding(.vertical, VFSpace.xs).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(r.name), version \(r.badge), \(r.reason)"))
        .accessibilityAddTraits(.isButton)
        .contextMenu {
            Button("Add Tag") { tagging = TagRequest(item: r.id) }
            if r.kind == "firmware", let project {
                Button("Import Firmware…") {
                    guard let folder = DataPanelActions.pickFirmwareFolder() else { return }
                    Task { await DataPanelActions.importFirmware(folder: folder, into: r.id, compat: compat, project: project) }
                }
            }
            let broken = compat.brokenRequirements[r.id]?.count ?? 0
            if broken > 0, let project {
                Button(broken == 1 ? String(localized: "Accept 1 Change") : String(localized: "Accept \(broken) Changes")) {
                    Task { await compat.acceptBroken(item: r.id, project: project) }
                }
            }
            Divider()
            Button("Remove Item", role: .destructive) { Task { await compat.remove(r.id) } }
        }
    }

    private func footer(_ project: URL) -> some View {
        VStack(alignment: .leading, spacing: VFSpace.s) {
            Button("Add Suggested Items") { Task { await compat.addSuggested(project: project) } }
            Button("Import Firmware…") {
                guard let folder = DataPanelActions.pickFirmwareFolder() else { return }
                Task { await DataPanelActions.importFirmware(folder: folder, into: nil, compat: compat, project: project) }
            }
            let connectors = DataPanelActions.connectors(of: model)
            let board = compat.firstItem(kind: "board")
            Menu("New Cable from Connector…") {
                ForEach(connectors, id: \.self) { c in
                    Button(c) { if let board { Task { await compat.cableFrom(connector: c, board: board, project: project) } } }
                }
            }
            .disabled(board == nil || connectors.isEmpty)
        }
        .buttonStyle(.vfSecondary)
        .padding(VFSpace.l)
    }
}

// MARK: - Tag sheet

/// A version name: lowercase text without spaces. The engine refuses anything else with its
/// reason, shown under the field.
struct TagSheet: View {
    @Environment(\.viaFormTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    let title: String
    /// Adds the tag; returns the engine's refusal, nil when it worked.
    let add: (String) async -> String?
    @State private var label = ""
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: VFSpace.m) {
            Text(title).font(VFFont.title).foregroundStyle(theme.ink)
            TextField("Label, for example rev-a", text: $label)
                .textFieldStyle(.roundedBorder)
                .onSubmit(submit)
            if let problem { Text(problem).font(VFFont.small).foregroundStyle(theme.danger) }
            HStack {
                Button("Cancel", role: .cancel) { dismiss() }.buttonStyle(.vfSecondary)
                Spacer()
                Button("Add Tag", action: submit)
                    .buttonStyle(.vfPrimary)
                    .disabled(label.trimmingCharacters(in: .whitespaces).isEmpty)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(VFSpace.xl)
        .frame(width: ItemMetrics.tagSheetWidth)
        .background(theme.panel)
    }

    private func submit() {
        let text = label.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return }
        Task {
            problem = await add(text)
            if problem == nil { dismiss() }
        }
    }
}

// MARK: - Item sheet

/// One item: its versions (the timeline) and its compatibility (the graph and the reasons).
struct ItemDetailSheet: View {
    @Environment(\.viaFormTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    let design: DesignModel
    @State private var state: ItemDetailState
    @State private var tagging: CompatVersion?

    init(item: String, design: DesignModel, project: URL) {
        self.design = design
        _state = State(initialValue: ItemDetailState(item: item, compat: CompatModel.of(design), project: project))
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            VFHairline()
            switch state.tab {
            case .versions:
                ItemTimeline(versions: state.compat.timeline) { tagging = $0 }
            case .compatibility:
                compatibility
            }
            if let e = state.compat.error {
                Text(e).font(VFFont.small).foregroundStyle(theme.danger)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(VFSpace.l)
            }
        }
        .frame(width: ItemMetrics.sheetWidth, height: ItemMetrics.sheetHeight)
        .background(theme.panel)
        .task { await state.load() }
        .sheet(item: $tagging) { v in
            TagSheet(title: String(localized: "Add Tag to \(v.label)")) { label in
                await state.addTag(label, to: v)
                return state.compat.error
            }
        }
        .onExitCommand { dismiss() }
    }

    private var header: some View {
        HStack(spacing: VFSpace.m) {
            if let cur = state.current {
                Image(systemName: DataPanelActions.symbol(for: cur.kind)).font(VFFont.glyph(ItemMetrics.headerIconSize)).foregroundStyle(theme.inkSecondary)
                Text(cur.name).font(VFFont.title).foregroundStyle(theme.ink)
                Text(cur.kind).font(VFFont.small).foregroundStyle(theme.inkSecondary)
                Text(cur.label).font(VFFont.micro).foregroundStyle(theme.ink)
                    .padding(.horizontal, VFSpace.s).padding(.vertical, VFSpace.xxs)
                    .background(theme.well, in: RoundedRectangle(cornerRadius: VFRadius.mark, style: .continuous))
            } else {
                Text(state.item).font(VFFont.title).foregroundStyle(theme.ink)
            }
            Spacer()
            VFSegmented(String(localized: "Item view"), selection: $state.tab, title: { $0.title })
                .fixedSize()
            VFIconButton("xmark", label: String(localized: "Close")) { dismiss() }
        }
        .padding(VFSpace.l)
    }

    private var compatibility: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Group {
                    if let g = state.compat.graph, !g.nodes.isEmpty {
                        CompatGraphView(graph: g, root: state.item)
                    } else {
                        Text("Nothing is linked to this item yet.")
                            .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                VFHairline(vertical: true)
                reasons.frame(width: ItemMetrics.reasonsWidth)
            }
            VFHairline()
            HStack(spacing: VFSpace.m) {
                Text(state.latestGoodLine).font(VFFont.small).foregroundStyle(theme.inkSecondary).lineLimit(2)
                Spacer()
                Button("Verify") { Task { await state.verify(design: design) } }
                    .buttonStyle(.vfSecondary)
                    .disabled(state.verifying)
            }
            .padding(VFSpace.l)
        }
    }

    private var reasons: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: VFSpace.m) {
                ForEach(state.reasons) { e in
                    HStack(alignment: .top, spacing: VFSpace.s) {
                        VFStatusDot(status: e.state.vfStatus, reason: e.state.title)
                        VStack(alignment: .leading, spacing: VFSpace.xxs) {
                            Text(e.interface).font(VFFont.rowEmphasis).foregroundStyle(theme.ink)
                            Text("\(state.label(of: e.requirer)) needs \(state.label(of: e.provider))")
                                .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                            if let r = e.reason, !r.isEmpty {
                                Text(r).font(VFFont.small).foregroundStyle(e.state == .broken ? theme.danger : theme.inkSecondary)
                            }
                        }
                    }
                    .accessibilityElement(children: .combine)
                    switch state.action(for: e) {
                    case .accept:
                        Button("Accept") { Task { await state.accept(e) } }
                            .buttonStyle(.vfSecondary)
                            .accessibilityLabel(Text("Accept the change to \(e.interface)"))
                    case .hint(let text):
                        Text(text).font(VFFont.small).foregroundStyle(theme.inkSecondary)
                    case .none:
                        EmptyView()
                    }
                }
                if state.acceptedPending > 0 {
                    Text("Accepted. Save the project to apply it.").font(VFFont.small).foregroundStyle(theme.inkSecondary)
                }
                if state.reasons.isEmpty {
                    Text("No requirements to check.").font(VFFont.small).foregroundStyle(theme.inkSecondary)
                }
            }
            .padding(VFSpace.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}
#endif
