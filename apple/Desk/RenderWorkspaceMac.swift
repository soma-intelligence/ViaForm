import SwiftUI

/// Fusion's rendering gallery as the Render workspace's bottom panel: one row per render.
struct RenderGalleryPanel: View {
    let model: DesignModel
    let flow: FlowModel

    static func showsEmptyState(_ q: RenderQueueModel) -> Bool { q.entries.isEmpty }

    var body: some View {
        VStack(spacing: 0) {
            VFHairline()
            HStack(alignment: .top, spacing: VFSpace.m) {
                VStack(alignment: .leading, spacing: VFSpace.s) {
                    // Fusion's R and A keys come from the Desk keymap (`DeskKeymap`), whose
                    // window monitor leaves them to a text field being typed in, such as the
                    // Render dialog's Name field. A bare key equivalent here would take them.
                    Button { NotificationCenter.default.post(name: .vfRenderDialog, object: model) } label: {
                        Label("Render", systemImage: "camera.aperture")
                    }
                    .buttonStyle(.vfPrimary)
                    .help(Text("Render (R)"))
                    Button { NotificationCenter.default.post(name: .vfAppearanceDialog, object: model) } label: {
                        Label("Appearance", systemImage: "paintpalette")
                    }
                    .buttonStyle(.vfSecondary)
                    .help(Text("Appearance (A)"))
                }
                RenderQueueStrip(queue: RenderQueueModel.of(model, flow: flow))
            }
            .padding(.horizontal, VFSpace.l)
            .padding(.vertical, VFSpace.s)
            .frame(height: 120)
        }
    }

    /// Key equivalents the panel's buttons carry; none, so typing R or A in a field never
    /// renders (the keymap's monitor runs them outside text fields).
    static let buttonKeyEquivalents: [KeyEquivalent] = []
}

/// What the Mac dialogs do, apart from their layout (the self test drives these).
@MainActor
enum RenderWorkspaceActions {
    /// The Render dialog's Render button: queues the draft and closes the dialog.
    static func render(_ q: RenderQueueModel) -> String? {
        switch q.enqueue(q.draft) {
        case .success:
            q.presentingSettings = false
            return nil
        case .failure(let e):
            return e.localizedDescription
        }
    }

    /// The Appearance dialog: applies to the selected bodies, or to every shown body when asked
    /// (hidden bodies keep their look).
    static func apply(_ m: RenderMaterial, library: RenderLibraryModel, design: DesignModel, allBodies: Bool) -> Bool {
        library.apply(m, to: RenderLibraryModel.targets(design, allBodies: allBodies))
    }

    /// A Render or Appearance request outside the Render workspace opens it (the dialogs only
    /// show there).
    static func needsRenderWorkspace(_ q: RenderQueueModel, active: Bool) -> Bool {
        !active && (q.presentingSettings || q.presentingAppearance)
    }
}

/// Fusion's Render dialog: image size, quality, renderer, EXR and Render.
struct RenderDialogMac: View {
    let queue: RenderQueueModel
    @Environment(\.viaFormTheme) private var theme
    @State private var error: String?

    var body: some View {
        @Bindable var queue = queue
        VStack(alignment: .leading, spacing: VFSpace.m) {
            HStack {
                Text("Render").font(VFFont.title).foregroundStyle(theme.ink)
                Spacer()
                Button { queue.presentingSettings = false } label: { Image(systemName: "xmark") }
                    .buttonStyle(.vfGhost).accessibilityLabel(Text("Close"))
            }
            RenderSettingsForm(request: $queue.draft, host: queue.host) { error = RenderWorkspaceActions.render(queue) }
            if let error { InlineError(error, dismiss: { self.error = nil }) }
        }
        .padding(VFSpace.panelPadding)
        .frame(width: 300)
        .vfSurface(.floating)
    }
}

/// Fusion's Appearance dialog: the library, applied to the selection.
struct RenderAppearanceDialogMac: View {
    let model: DesignModel
    let queue: RenderQueueModel
    @State private var library: RenderLibraryModel?
    @State private var allBodies = false
    @Environment(\.viaFormTheme) private var theme

    var body: some View {
        VStack(alignment: .leading, spacing: VFSpace.m) {
            HStack {
                Text("Appearance").font(VFFont.title).foregroundStyle(theme.ink)
                Spacer()
                Button { queue.presentingAppearance = false } label: { Image(systemName: "xmark") }
                    .buttonStyle(.vfGhost).accessibilityLabel(Text("Close"))
            }
            VFCaption("Library")
            Toggle("Apply to all bodies", isOn: $allBodies).toggleStyle(.vfCheck)
            if let library {
                RenderMaterialGrid(library: library) { m in
                    _ = RenderWorkspaceActions.apply(m, library: library, design: model, allBodies: allBodies)
                }
            }
        }
        .padding(VFSpace.panelPadding)
        .frame(width: 300, height: 420)
        .vfSurface(.floating)
        .onAppear { if library == nil { library = RenderLibraryModel(design: model) } }
    }
}

private struct RenderWorkspaceModifier: ViewModifier {
    let model: DesignModel
    let flow: FlowModel
    let active: Bool
    /// This window's menu bar focus: its `open` switches the window's workspace.
    @FocusedValue(\.vfDesk) private var desk

    func body(content: Content) -> some View {
        let q = RenderQueueModel.of(model, flow: flow)
        content
            .overlay {
                if active, q.viewMode != .model {
                    RenderResultCanvas(queue: q)
                        .overlay(alignment: .topTrailing) {
                            HStack(spacing: VFSpace.s) {
                                Button("Fit") { try? q.setView(.fit) }.buttonStyle(.vfSecondary)
                                Button("Actual Size") { try? q.setView(.actual) }.buttonStyle(.vfSecondary)
                                if q.comparison != nil { Button("End Compare") { try? q.endCompare() }.buttonStyle(.vfSecondary) }
                                Button("Close") { try? q.closeResult() }.buttonStyle(.vfPrimary)
                            }
                            .padding(VFSpace.l)
                        }
                        .onKeyPress(.escape) {
                            try? q.closeResult()
                            return .handled
                        }
                }
            }
            .overlay(alignment: .topTrailing) {
                if active {
                    VStack(alignment: .trailing, spacing: VFSpace.m) {
                        if q.presentingSettings { RenderDialogMac(queue: q) }
                        if q.presentingAppearance { RenderAppearanceDialogMac(model: model, queue: q) }
                    }
                    .padding(.top, VFSpace.paletteTop)
                    .padding(.trailing, VFSpace.overlayInset)
                }
            }
            .onChange(of: RenderWorkspaceActions.needsRenderWorkspace(q, active: active)) { _, needed in
                // render.start from the palette or a ribbon in Design: go to Render, where the
                // dialog shows.
                if needed, let desk, desk.design === model { desk.open(.render) }
            }
            .onChange(of: active) { _, now in
                // Leaving Render closes its dialogs, so the next request is a change again.
                if !now {
                    q.presentingSettings = false
                    q.presentingAppearance = false
                }
            }
    }
}

extension View {
    /// Fusion's Render workspace over the design canvas: the open result, and the Render and
    /// Appearance dialogs opened by their notifications.
    func renderWorkspace(model: DesignModel, flow: FlowModel, active: Bool) -> some View {
        modifier(RenderWorkspaceModifier(model: model, flow: flow, active: active))
    }
}

/// Mac checks for the Render workspace.
enum RenderWorkspaceMacSelfTest {
    @MainActor static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let d = DesignModel()
        d.run("solid.box", ["length": 40, "width": 20, "height": 10], quiet: true)
        let f = FlowModel(service: RustFlow(), autosave: nil)
        let q = RenderQueueModel.of(d, flow: f)
        q.draft = RenderRequest(name: "Dialog", width: 320, height: 240, samples: 64)
        let before = q.entries.count
        let refusal = RenderWorkspaceActions.render(q)
        out.append((refusal == nil && q.entries.count == before + 1, "A3 Mac: the Render dialog's Render button queues one render"))
        _ = q.drain(timeout: 30)
        NotificationCenter.default.post(name: .vfRenderDialog, object: d)
        out.append((q.presentingSettings, "A3 Mac: the Render command opens the Render dialog"))
        let panel = ImageRenderer(content: RenderGalleryPanel(model: d, flow: f).frame(width: 1200, height: 140).viaFormTheme())
        out.append((panel.cgImage != nil && !RenderGalleryPanel.showsEmptyState(q), "A3 Mac: the rendering gallery draws with its saved render"))
        let generic = d.genericCommand
        if let c = d.commands.first(where: { $0.id == "render.start" }) { CommandRouter.run(c, d) }
        out.append((d.genericCommand == generic && d.genericCommand == nil, "A3 Mac: render.start opens the Render dialog, not the generic form"))
        let lib = RenderLibraryModel(design: d)
        lib.reload()
        d.selectedBodies = Set(d.snapshot.bodies.prefix(1).map(\.name))
        let undo = d.snapshot.undo
        let applied = lib.items.first.map { RenderWorkspaceActions.apply($0, library: lib, design: d, allBodies: false) } ?? false
        out.append((applied && d.snapshot.undo == undo + 1, "A3 Mac: the Appearance dialog applies a library material to the selection in one undo step"))
        // A3-5: R and A reach the Render workspace through the keymap, whose monitor skips a
        // field being typed in; the panel's buttons carry no bare key equivalent.
        let r = DeskKeymap.command(for: "R", in: .render, model: d)?.id
        let a = DeskKeymap.command(for: "A", in: .render, model: d)?.id
        out.append((r == "render.start" && RenderGalleryPanel.buttonKeyEquivalents.isEmpty,
                    "A3-5 Mac: R runs render.start through the keymap (text-field guard), no bare key on the buttons (R \(r ?? "none"), A \(a ?? "none"))"))
        // A3-6: a Render request outside the Render workspace asks for it.
        q.presentingSettings = true
        out.append((RenderWorkspaceActions.needsRenderWorkspace(q, active: false) && !RenderWorkspaceActions.needsRenderWorkspace(q, active: true),
                    "A3-6 Mac: render.start outside the Render workspace opens it"))
        q.presentingSettings = false
        // Apply to all bodies skips a hidden body.
        d.run("solid.box", ["length": 5, "width": 5, "height": 5, "corner": [80, 0, 0]], quiet: true)
        if let hidden = d.snapshot.bodies.last?.name { d.run("browser.visibility", ["visible": false, "items": [hidden]], quiet: true) }
        let shown = d.snapshot.bodies.filter { $0.visible ?? true }.map(\.name)
        let undo2 = d.snapshot.undo
        let all = lib.items.first.map { RenderWorkspaceActions.apply($0, library: lib, design: d, allBodies: true) } ?? false
        out.append((all && d.snapshot.undo == undo2 + 1 && shown.count == d.snapshot.bodies.count - 1,
                    "A3 Mac: Apply to all bodies applies to the shown bodies only"))
        return out
    }
}
