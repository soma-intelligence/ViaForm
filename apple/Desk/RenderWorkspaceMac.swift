import SwiftUI

// Stub: declarations only, so the window edits compile before the workspace is built.

struct RenderGalleryPanel: View {
    let model: DesignModel
    let flow: FlowModel

    static func showsEmptyState(_ q: RenderQueueModel) -> Bool { true }

    var body: some View { EmptyView() }
}

@MainActor
enum RenderWorkspaceActions {
    static func render(_ q: RenderQueueModel) -> String? { "Not built yet." }

    static func apply(_ m: RenderMaterial, library: RenderLibraryModel, design: DesignModel, allBodies: Bool) -> Bool { false }
}

extension View {
    func renderWorkspace(model: DesignModel, flow: FlowModel, active: Bool) -> some View { self }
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
