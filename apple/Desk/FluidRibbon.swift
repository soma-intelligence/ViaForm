#if os(macOS)
import SwiftUI
import UniformTypeIdentifiers

/// The Fluid workspace's toolbar on the Mac, in the Fusion layout of the design window
/// (docs/research/cad-ui/fusion-desktop.md): SETUP / RUN / RESULTS tabs over panels of big icons
/// with a legend under each (CASE, PART, SOLVE, VIEW). The tabs follow the side panel's pane.
struct FluidRibbon: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: FluidModel
    let design: DesignModel
    let scene: FluidScene
    @State private var importing = false

    private static let tabs = ["SETUP", "RUN", "RESULTS"]
    private static let stl = UTType(filenameExtension: "stl") ?? .data

    private var tab: Binding<String> {
        Binding(get: { Self.tabs[FluidModel.Pane.allCases.firstIndex(of: model.pane) ?? 0] },
                set: { t in model.pane = FluidModel.Pane.allCases[Self.tabs.firstIndex(of: t) ?? 0] })
    }

    var body: some View {
        let f = theme.fusion
        VStack(alignment: .leading, spacing: 0) {
            FusionTabs(tabs: Self.tabs, tab: tab)
            HStack(spacing: 0) {
                panel("Case") {
                    ForEach(FluidSetup.Template.allCases) { t in
                        icon(t.symbol, t.title, on: model.setup.template == t) { model.setup.template = t }
                    }
                }
                rule
                panel("Part") {
                    icon("fan.badge.automatic", String(localized: "Example: prop5 vs Gemfan 51466")) { model.loadProp5Example() }
                    icon("doc.badge.plus", String(localized: "Open STL File…")) { importing = true }
                    icon("square.split.2x1", String(localized: "Compare two propellers"), on: model.setup.compare) {
                        model.setup.template = .propellerBench
                        model.setup.compare.toggle()
                    }
                }
                rule
                panel("Solve") {
                    if model.running {
                        icon("stop.circle", String(localized: "Cancel Run")) { model.cancel() }
                    } else {
                        icon("play.circle", String(localized: "Run the fluid case"), disabled: model.readiness != nil) { model.run() }
                    }
                    icon("waveform.path.ecg", String(localized: "Show the run"), on: model.pane == .run) { model.pane = .run }
                }
                rule
                panel("View") {
                    icon("scope", String(localized: "Frame the case")) { scene.home() }
                    icon("chart.bar.xaxis", String(localized: "Show the results"), on: model.pane == .results, disabled: model.resultA == nil) { model.pane = .results }
                }
                Spacer(minLength: 0)
                Text(FluidText.estimateLine(model))
                    .font(VFFont.small).foregroundStyle(f.inkSoft).lineLimit(1)
                    .padding(.trailing, VFSpace.l)
            }
            .frame(height: FusionTokens.panelRow, alignment: .leading)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(f.surface)
        .fileImporter(isPresented: $importing, allowedContentTypes: [Self.stl, .data]) { r in
            if case .success(let url) = r {
                model.setup.template = model.setup.template.takesPart ? model.setup.template : .propellerBench
                model.useFile(url)
            }
        }
    }

    private var rule: some View {
        Rectangle().fill(theme.fusion.line).frame(width: 1, height: FusionTokens.panelRow - 10)
    }

    private func panel<C: View>(_ legend: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(spacing: 2) {
            HStack(spacing: 1) { content() }
            FusionLegend(text: String(localized: String.LocalizationValue(legend)))
        }
        .padding(.horizontal, 5)
        .frame(height: FusionTokens.panelRow)
    }

    private func icon(_ symbol: String, _ label: String, on: Bool = false, disabled: Bool = false, _ action: @escaping () -> Void) -> some View {
        let f = theme.fusion
        return Button(action: action) {
            Image(systemName: symbol)
                .symbolRenderingMode(.palette)
                .foregroundStyle(on ? f.onBlue : f.iconTint, on ? f.onBlue.opacity(0.7) : f.inkSoft)
                .font(VFFont.glyph(FusionTokens.icon))
                .frame(width: FusionTokens.iconCell.width, height: FusionTokens.iconCell.height)
                .background(RoundedRectangle(cornerRadius: 2).fill(on ? f.blue : .clear))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .opacity(disabled ? 0.4 : 1)
        .help(label)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}
#endif
