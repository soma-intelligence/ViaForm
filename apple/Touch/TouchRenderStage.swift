#if os(iOS)
import SwiftUI

// Stub: declarations only, so the root view edits compile before Visualization is built.

@MainActor
enum TouchRenderActions {
    static func capture(_ q: RenderQueueModel) -> String? { "Not built yet." }

    static func change(_ m: RenderMaterial, library: RenderLibraryModel, design: DesignModel) -> Bool { false }
}

struct TouchVisualizationColumn: View {
    let model: DesignModel
    let flow: FlowModel

    var body: some View { EmptyView() }
}

struct TouchVisualizationPanel: View {
    let model: DesignModel
    let flow: FlowModel
    let open: (Workspace) -> Void

    var body: some View { EmptyView() }
}

struct TouchRenderLayer: View {
    let model: DesignModel
    let flow: FlowModel

    var body: some View { EmptyView() }
}

/// iPad checks for Visualization.
enum TouchRenderStageSelfTest {
    @MainActor static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let d = DesignModel()
        d.run("solid.box", ["length": 40, "width": 20, "height": 10], quiet: true)
        let f = FlowModel(service: RustFlow(), autosave: nil)
        let q = RenderQueueModel.of(d, flow: f)
        let panel = ImageRenderer(content: TouchVisualizationPanel(model: d, flow: f, open: { _ in }).frame(width: 360, height: 700).viaFormTheme())
        out.append((panel.cgImage != nil && TouchVisualizationTab.allCases.map(\.title) == ["Material", "Environment", "Render"],
                    "A3 iPad: Visualization draws with Material, Environment and Render tabs"))
        q.draft = RenderRequest(name: "Capture", width: 320, height: 240, samples: 64)
        let before = q.entries.count
        let refusal = TouchRenderActions.capture(q)
        let drained = q.drain(timeout: 30)
        out.append((refusal == nil && q.entries.count == before + 1 && drained && q.entries.last?.state == .completed,
                    "A3 iPad: Capture queues a render that completes"))
        out.append((q.retainLimit == 3, "A3 iPad: three engine results are kept alive on the iPad"))
        let lib = RenderLibraryModel(design: d)
        lib.reload()
        d.selectedBodies = Set(d.snapshot.bodies.prefix(1).map(\.name))
        let undo = d.snapshot.undo
        let changed = lib.items.first.map { TouchRenderActions.change($0, library: lib, design: d) } ?? false
        out.append((changed && d.snapshot.undo == undo + 1, "A3 iPad: Change applies a library material to the selected body in one undo step"))
        let generic = d.genericCommand
        if let c = d.commands.first(where: { $0.id == "render.start" }) { TouchKeymap.run(c, d) }
        out.append((d.genericCommand == generic && d.genericCommand == nil, "A3 iPad: render.start opens Visualization's Render tab, not the generic form"))
        return out
    }
}
#endif
