#if os(iOS)
import SwiftUI

/// What the iPad panel does, apart from its layout (the self test drives these).
@MainActor
enum TouchRenderActions {
    /// Capture: queues the draft.
    static func capture(_ q: RenderQueueModel) -> String? {
        switch q.enqueue(q.draft) {
        case .success: return nil
        case .failure(let e): return e.localizedDescription
        }
    }

    /// Change: applies the picked material to the selected bodies, or to every shown body with
    /// "Apply to all bodies" (hidden bodies keep their look).
    static func change(_ m: RenderMaterial, library: RenderLibraryModel, design: DesignModel, allBodies: Bool = false) -> Bool {
        library.apply(m, to: RenderLibraryModel.targets(design, allBodies: allBodies))
    }
}

/// Shapr3D's left column in Visualization: Material, Environment, Render (Capture) and Gallery.
struct TouchVisualizationColumn: View {
    let model: DesignModel
    let flow: FlowModel

    var body: some View {
        let q = RenderQueueModel.of(model, flow: flow)
        PadToolGroup(title: String(localized: "Visualization")) {
            ForEach(TouchVisualizationTab.allCases, id: \.self) { tab in
                PadToolButton(label: tab.title, symbol: tab.symbol, active: q.touchTab == tab) { q.touchTab = tab }
            }
            PadToolButton(label: String(localized: "Gallery"), symbol: "photo.on.rectangle", active: q.showGallery) { q.showGallery.toggle() }
        }
    }
}

/// The right panel: Material (search, swatches, Change), Environment (the sky) and Render
/// (settings and Capture), then the pipeline rows.
struct TouchVisualizationPanel: View {
    let model: DesignModel
    let flow: FlowModel
    let open: (Workspace) -> Void
    @State private var library: RenderLibraryModel?
    @State private var picked: RenderMaterial?
    @State private var allBodies = false
    @State private var error: String?
    @Environment(\.viaFormTheme) private var theme

    var body: some View {
        let q = RenderQueueModel.of(model, flow: flow)
        @Bindable var queue = q
        TouchInspectorCard(title: String(localized: "Visualization"), symbol: "camera.aperture",
                           subtitle: flow.revisionName(of: "render") ?? String(localized: "No renders yet")) {
            VFSegmented("Visualization", selection: $queue.touchTab, title: { $0.title })
                .padding(.vertical, VFSpace.s)
            switch q.touchTab {
            case .material:
                if let library {
                    RenderMaterialGrid(library: library) { picked = $0 }
                        .frame(minHeight: 240)
                    Toggle("Apply to all bodies", isOn: $allBodies).toggleStyle(.vfSwitch).frame(minHeight: VFSize.touchTarget)
                    Button("Change") {
                        if let picked, !TouchRenderActions.change(picked, library: library, design: model, allBodies: allBodies) { error = library.error }
                    }
                    .buttonStyle(.vfPrimary).frame(minHeight: VFSize.touchTarget)
                    .disabled(picked == nil)
                    Text(allBodies ? String(localized: "Every shown body takes the material.")
                         : model.selectedBodies.isEmpty ? String(localized: "Tap bodies to select them.")
                         : String(localized: "\(model.selectedBodies.count) selected"))
                        .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                }
            case .environment:
                VFSegmented("Environment", selection: $queue.draft.environment, title: { $0.label })
                    .padding(.vertical, VFSpace.s)
                Text("The GPU renderer lights the model with this sky.").font(VFFont.small).foregroundStyle(theme.inkSecondary)
            case .render:
                RenderSettingsForm(request: $queue.draft, host: q.host) { error = TouchRenderActions.capture(q) }
                    .padding(.vertical, VFSpace.s)
            }
            if let error { InlineError(error, dismiss: { self.error = nil }) }
            TouchFlowRows(flow: flow, stage: .render, open: open)
        }
        .onAppear { if library == nil { library = RenderLibraryModel(design: model) } }
    }
}

/// Over the 3D view in Visualization: the open result, and the gallery strip above the bottom zone.
struct TouchRenderLayer: View {
    let model: DesignModel
    let flow: FlowModel

    var body: some View {
        let q = RenderQueueModel.of(model, flow: flow)
        ZStack {
            if q.viewMode != .model {
                RenderResultCanvas(queue: q)
                    .overlay(alignment: .topTrailing) {
                        HStack(spacing: VFSpace.s) {
                            if q.comparison != nil {
                                Button("End Compare") { try? q.endCompare() }.buttonStyle(.vfSecondary).frame(minHeight: VFSize.touchTarget)
                            }
                            if let id = q.shown, let r = q.entry(id)?.record {
                                ShareLink(item: q.store.url(of: r.png)) { Label("Share", systemImage: "square.and.arrow.up") }
                                    .buttonStyle(.vfSecondary).frame(minHeight: VFSize.touchTarget)
                            }
                            Button("Done") { try? q.closeResult() }.buttonStyle(.vfPrimary).frame(minHeight: VFSize.touchTarget)
                        }
                        .padding(.top, TouchRail.top + TouchRail.titleHeight + VFSpace.m)
                        .padding(.trailing, VFSpace.overlayInset)
                    }
            }
            if q.showGallery || q.isBusy {
                VStack {
                    Spacer()
                    RenderQueueStrip(queue: q, compact: true)
                        .padding(.vertical, VFSpace.s)
                        .frame(height: 92)
                        .vfSurface(.control)
                        .padding(.horizontal, 120)
                        .padding(.bottom, TouchRail.readoutHeight + TouchRail.bottom + VFSpace.m)
                }
            }
        }
    }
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
        d.selectedBodies = []
        let undo2 = d.snapshot.undo
        let all = lib.items.first.map { TouchRenderActions.change($0, library: lib, design: d, allBodies: true) } ?? false
        out.append((all && d.snapshot.undo == undo2 + 1, "A3 iPad: Apply to all bodies changes every shown body with nothing selected"))
        let generic = d.genericCommand
        if let c = d.commands.first(where: { $0.id == "render.start" }) { TouchKeymap.run(c, d) }
        out.append((d.genericCommand == generic && d.genericCommand == nil, "A3 iPad: render.start opens Visualization's Render tab, not the generic form"))
        return out
    }
}
#endif
