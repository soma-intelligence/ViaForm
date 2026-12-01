#if os(iOS)
import SwiftUI
import UIKit

/// Sizes of the iPad item library and item sheet that have no token.
private enum LibraryMetrics {
    static let tileMinWidth: CGFloat = 150
    static let tileMinHeight: CGFloat = 112
    static let kindIconSize: CGFloat = 22
    static let graphHeight: CGFloat = 220
    static let latestVersions = 5
}

// MARK: - Library

/// The items of the open project as a grid of tiles, in the look of Shapr3D's project library: a
/// kind symbol, the name, the version badge and the state dot of the worst edge. A tap opens the
/// item sheet; the toolbar adds the suggested items and imports a firmware folder.
struct TouchItemsLibrary: View {
    @Environment(\.viaFormTheme) private var theme
    let model: DesignModel

    private struct SheetRequest: Identifiable { let id: String }
    private struct TagRequest: Identifiable { let id = UUID(); let item: String }

    @State private var sheet: SheetRequest?
    @State private var tagging: TagRequest?
    @State private var importing = false
    @State private var removing: String?

    private var compat: CompatModel { CompatModel.of(model) }
    private var project: URL? { CompatItemActions.project(for: model) }

    /// One tile per item, in the engine's order: the grid and the self test read the same list.
    static func tiles(_ items: [CompatItem]) -> [CompatItemActions.Row] { CompatItemActions.rows(items) }

    var body: some View {
        Group {
            if let project {
                content(project)
            } else {
                Text("Save the design as a project to see its items.")
                    .font(VFFont.row).foregroundStyle(theme.inkSecondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .padding(VFSpace.xl)
            }
        }
        .background(theme.panel)
        .navigationTitle(Text("Items"))
        .navigationBarTitleDisplayMode(.inline)
    }

    private func content(_ project: URL) -> some View {
        let tiles = Self.tiles(compat.items)
        return ScrollView {
            VStack(alignment: .leading, spacing: VFSpace.l) {
                if tiles.isEmpty {
                    Text("No items yet. Add the suggested ones from the toolbar.")
                        .font(VFFont.row).foregroundStyle(theme.inkSecondary)
                }
                LazyVGrid(columns: [GridItem(.adaptive(minimum: LibraryMetrics.tileMinWidth), spacing: VFSpace.l)], spacing: VFSpace.l) {
                    ForEach(tiles) { t in tile(t, project: project) }
                }
                if let e = compat.error {
                    Text(e).font(VFFont.small).foregroundStyle(theme.danger)
                }
            }
            .padding(VFSpace.xl)
        }
        .task(id: project) { await compat.refresh(project: project) }
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button("Add Suggested Items", systemImage: "wand.and.stars") {
                    Task { await compat.addSuggested(project: project) }
                }
                Button("Import Firmware", systemImage: "square.and.arrow.down") { importing = true }
            }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.folder]) { r in
            switch r {
            case .failure(let e): compat.error = e.localizedDescription
            case .success(let folder):
                Task { await CompatItemActions.importFirmware(folder: folder, into: nil, compat: compat, project: project) }
            }
        }
        .sheet(item: $sheet) { r in
            TouchItemSheet(item: r.id, model: model)
        }
        .confirmationDialog(Text("Remove this item?"), isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible) {
            Button("Remove Item", role: .destructive) {
                if let id = removing { Task { await compat.remove(id) } }
                removing = nil
            }
            Button("Cancel", role: .cancel) { removing = nil }
        }
        .sheet(item: $tagging) { r in
            TouchTagSheet(title: String(localized: "Add Tag")) { label in
                await compat.tag(item: r.item, label: label, vref: nil, project: project)
                if compat.error == nil { await compat.refresh(project: project) }
                return compat.error
            }
        }
    }

    private func tile(_ t: CompatItemActions.Row, project: URL) -> some View {
        Button { sheet = SheetRequest(id: t.id) } label: {
            VStack(alignment: .leading, spacing: VFSpace.m) {
                HStack(alignment: .top) {
                    Image(systemName: t.symbol)
                        .font(VFFont.glyph(LibraryMetrics.kindIconSize)).foregroundStyle(theme.inkSecondary)
                        .accessibilityHidden(true)
                    Spacer(minLength: VFSpace.s)
                    CompatStateMark(state: t.state, reason: t.reason)
                        .accessibilityHidden(true)
                }
                Spacer(minLength: 0)
                Text(t.name).font(VFFont.rowEmphasis).foregroundStyle(theme.ink).lineLimit(2)
                    .multilineTextAlignment(.leading)
                HStack(spacing: VFSpace.s) {
                    HStack(spacing: VFSpace.xs) {
                        if t.dirty { Circle().fill(theme.accent).frame(width: VFSize.dot, height: VFSize.dot).accessibilityHidden(true) }
                        Text(t.badge).font(VFFont.micro).foregroundStyle(theme.ink)
                    }
                    .padding(.horizontal, VFSpace.s).padding(.vertical, VFSpace.xxs)
                    .background(theme.well, in: RoundedRectangle(cornerRadius: VFRadius.mark, style: .continuous))
                    // A broken item says so in words as well as in its dot.
                    if t.state == .broken {
                        Text(t.reason).font(VFFont.small).foregroundStyle(theme.danger).lineLimit(1)
                    }
                }
            }
            .padding(VFSpace.l)
            .frame(maxWidth: .infinity, minHeight: max(LibraryMetrics.tileMinHeight, VFSize.touchTarget), alignment: .topLeading)
            .background(theme.well, in: RoundedRectangle(cornerRadius: VFRadius.control, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: VFRadius.control, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(t.name), version \(t.badge), \(t.reason)"))
        .accessibilityAddTraits(.isButton)
        .contextMenu {
            Button("Add Tag", systemImage: "tag") { tagging = TagRequest(item: t.id) }
            Button("Remove Item", systemImage: "trash", role: .destructive) { removing = t.id }
        }
    }
}

// MARK: - Item sheet

/// One item: its versions, then what it needs and what needs it. The graph above the list is for
/// the iPad only; an iPhone shows the list.
struct TouchItemSheet: View {
    @Environment(\.viaFormTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    @State private var state: ItemDetailState?
    @State private var tagging: CompatVersion?
    @State private var showAll = false
    @State private var missingProject = false
    let item: String
    let model: DesignModel

    /// The graph needs the room an iPad has.
    static func showsGraph(idiom: UIUserInterfaceIdiom) -> Bool { idiom == .pad }

    var body: some View {
        NavigationStack {
            Group {
                if let state { content(state) }
                else if missingProject {
                    Text("Save the design as a project to see this item.")
                        .font(VFFont.row).foregroundStyle(theme.inkSecondary).padding(VFSpace.xl)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else { Color.clear }
            }
            .background(theme.panel)
            .navigationTitle(Text(state?.current?.name ?? item))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Close", systemImage: "xmark") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .task {
            guard let project = CompatItemActions.project(for: model) else { missingProject = true; return }
            let s = ItemDetailState(item: item, compat: CompatModel.of(model), project: project)
            state = s
            await s.load()
        }
        .sheet(item: $tagging) { v in
            TouchTagSheet(title: String(localized: "Add Tag to \(v.label)")) { label in
                guard let state else { return nil }
                await state.addTag(label, to: v)
                return state.compat.error
            }
        }
    }

    private func content(_ state: ItemDetailState) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: VFSpace.l) {
                if let cur = state.current {
                    HStack(spacing: VFSpace.m) {
                        Image(systemName: CompatItemActions.symbol(for: cur.kind)).foregroundStyle(theme.inkSecondary)
                        Text(cur.kind).font(VFFont.small).foregroundStyle(theme.inkSecondary)
                        Text(cur.label).font(VFFont.micro).foregroundStyle(theme.ink)
                            .padding(.horizontal, VFSpace.s).padding(.vertical, VFSpace.xxs)
                            .background(theme.well, in: RoundedRectangle(cornerRadius: VFRadius.mark, style: .continuous))
                    }
                    .padding(.horizontal, VFSpace.xl)
                }
                section(String(localized: "Versions"))
                let all = ItemTimeline.ordered(state.compat.timeline)
                ItemTimeline(versions: showAll ? all : Array(all.prefix(LibraryMetrics.latestVersions)), onTag: { tagging = $0 }, scrolls: false)
                if all.count > LibraryMetrics.latestVersions {
                    Button(showAll ? "Show fewer" : "Show all \(all.count)") { showAll.toggle() }
                        .frame(minHeight: VFSize.touchTarget).padding(.horizontal, VFSpace.xl)
                }
                if state.isFirmware { uses(state) }
                section(String(localized: "Compatibility"))
                if Self.showsGraph(idiom: UIDevice.current.userInterfaceIdiom), let g = state.compat.graph, !g.edges.isEmpty {
                    CompatGraphView(graph: g, root: item)
                        .frame(height: LibraryMetrics.graphHeight)
                        .padding(.horizontal, VFSpace.xl)
                }
                edgeList(state)
                if let e = state.compat.error {
                    Text(e).font(VFFont.small).foregroundStyle(theme.danger).padding(.horizontal, VFSpace.xl)
                }
            }
            .padding(.vertical, VFSpace.l)
        }
    }

    /// The board pinouts the firmware drives: each one on makes the firmware require it.
    private func uses(_ state: ItemDetailState) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            section(String(localized: "Uses"))
            if state.useChoices.isEmpty {
                Text("No board pinout to use. Add the board as an item first.")
                    .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                    .padding(.horizontal, VFSpace.xl).padding(.vertical, VFSpace.m)
            }
            ForEach(state.useChoices) { u in
                Toggle(isOn: Binding(get: { state.uses(u) }, set: { on in Task { await state.setUse(u, on: on) } })) {
                    Text(state.title(of: u)).font(VFFont.row).foregroundStyle(theme.ink)
                }
                .padding(.horizontal, VFSpace.xl)
                .frame(minHeight: VFSize.touchTarget)
                VFHairline()
            }
        }
    }

    private func section(_ title: String) -> some View {
        VFCaption(title).padding(.horizontal, VFSpace.xl)
    }

    /// One row per edge: state dot, interface, who provides it and why it is not compatible.
    private func edgeList(_ state: ItemDetailState) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if state.reasons.isEmpty {
                Text("Nothing is linked to this item yet.")
                    .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                    .padding(.horizontal, VFSpace.xl)
            }
            ForEach(state.reasons) { e in
                HStack(alignment: .top, spacing: VFSpace.m) {
                    CompatStateMark(state: e.state, size: VFSize.dot + 2, reason: e.state.title)
                    VStack(alignment: .leading, spacing: VFSpace.xxs) {
                        Text(e.interface).font(VFFont.rowEmphasis).foregroundStyle(theme.ink)
                        Text("\(state.label(of: e.requirer)) needs \(state.label(of: e.provider))")
                            .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                        if let r = e.reason, !r.isEmpty {
                            Text(r).font(VFFont.small).foregroundStyle(e.state == .broken ? theme.danger : theme.inkSecondary)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, VFSpace.xl).padding(.vertical, VFSpace.m)
                .frame(minHeight: VFSize.touchTarget)
                .accessibilityElement(children: .combine)
                VFHairline()
            }
        }
    }
}

// MARK: - Tag sheet

/// A version name: lowercase text without spaces. The engine refuses anything else with its
/// reason, shown under the field.
struct TouchTagSheet: View {
    @Environment(\.viaFormTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    let title: String
    /// Adds the tag; returns the engine's refusal, nil when it worked.
    let add: (String) async -> String?
    @State private var label = ""
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: VFSpace.l) {
                TextField("Label, for example rev-a", text: $label)
                    .textFieldStyle(.roundedBorder)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .frame(minHeight: VFSize.touchTarget)
                    .onSubmit(submit)
                if let problem { Text(problem).font(VFFont.small).foregroundStyle(theme.danger) }
                Spacer(minLength: 0)
            }
            .padding(VFSpace.xl)
            .background(theme.panel)
            .navigationTitle(Text(title))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", role: .cancel) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add Tag", action: submit).disabled(label.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        .presentationDetents([.medium])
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
#endif
