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
                    // Fusion's R and A keys in the Render workspace.
                    Button { NotificationCenter.default.post(name: .vfRenderDialog, object: model) } label: {
                        Label("Render", systemImage: "camera.aperture")
                    }
                    .buttonStyle(.vfPrimary)
                    .keyboardShortcut("r", modifiers: [])
                    Button { NotificationCenter.default.post(name: .vfAppearanceDialog, object: model) } label: {
                        Label("Appearance", systemImage: "paintpalette")
                    }
                    .buttonStyle(.vfSecondary)
                    .keyboardShortcut("a", modifiers: [])
                }
                RenderQueueStrip(queue: RenderQueueModel.of(model, flow: flow))
            }
            .padding(.horizontal, VFSpace.l)
            .padding(.vertical, VFSpace.s)
            .frame(height: 120)
        }
        .onChange(of: flow.documentKey) { _, key in
            if flow.isProjectFile { RenderQueueModel.of(model, flow: flow).projectPathChanged(key) }
        }
    }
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

    /// The Appearance dialog: applies to the selected bodies, or to every body when asked.
    static func apply(_ m: RenderMaterial, library: RenderLibraryModel, design: DesignModel, allBodies: Bool) -> Bool {
        let bodies = allBodies ? design.snapshot.bodies.map(\.name) : Array(design.selectedBodies)
        return library.apply(m, to: bodies)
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
            .onChange(of: flow.documentKey) { _, key in
                if flow.isProjectFile { q.projectPathChanged(key) }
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
        return out
    }
}
