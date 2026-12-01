#if os(macOS)
import SwiftUI

/// The electronics dialogs of the Mac ribbon: design rules, net classes, zone settings and the
/// autoroute. Each OK runs one engine command; when the engine refuses it the dialog stays open
/// with the engine's message, so nothing is half applied.
enum DeskPCBDialog: String, Identifiable {
    case rules, netClasses, zone, autoroute
    var id: String { rawValue }
}

/// The frame every PCB dialog shares: title, content, the engine's refusal, Cancel and OK.
private struct PCBDialogFrame<Content: View>: View {
    @Environment(\.viaFormTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    let title: LocalizedStringKey
    var okTitle: String = String(localized: "OK")
    var error: String?
    var okDisabled = false
    let ok: () -> Void
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: VFSpace.l) {
            Text(title).font(VFFont.title).foregroundStyle(theme.ink)
            content()
            if let error { InlineError(error) }
            HStack {
                Spacer()
                Button(String(localized: "Cancel")) { dismiss() }
                    .buttonStyle(.vfSecondary)
                    .keyboardShortcut(.cancelAction)
                Button(okTitle, action: ok)
                    .buttonStyle(.vfPrimary)
                    .keyboardShortcut(.defaultAction)
                    .disabled(okDisabled)
            }
        }
        .padding(VFSpace.xl)
        .frame(minWidth: 380)
        .background(theme.panel)
    }
}

/// Runs `action` and answers the engine's refusal, if any (taken off the canvas banner, the
/// dialog shows it instead).
@MainActor
private func refusal(_ model: PCBModel, _ action: () -> Void) -> String? {
    model.message = nil
    action()
    guard model.messageIsError, let m = model.message else { return nil }
    model.message = nil
    return m
}

private func lengthRow(_ label: String, _ value: Binding<Double>) -> some View {
    HStack {
        Text(label).font(VFFont.row)
        Spacer()
        NumberField("", value: value, unit: .length, step: 0.05, width: 84)
    }
}

// MARK: Design rules

struct DeskRulesDialog: View {
    @Environment(\.dismiss) private var dismiss
    let model: PCBModel
    @State private var values: [String: Double] = [:]
    @State private var error: String?

    /// Engine key, label, value from the project.
    private var rows: [(String, String, Double)] {
        let r = model.project?.rules ?? PCBRules()
        return [
            ("clearance", String(localized: "Clearance"), r.clearance ?? 0.2),
            ("track_width", String(localized: "Track width"), r.track_width ?? 0.25),
            ("min_track_width", String(localized: "Minimum track width"), r.min_track_width ?? 0.15),
            ("via_diameter", String(localized: "Via diameter"), r.via_diameter ?? 0.6),
            ("via_drill", String(localized: "Via drill"), r.via_drill ?? 0.3),
            ("min_annular_ring", String(localized: "Minimum annular ring"), r.min_annular_ring ?? 0.13),
            ("min_drill", String(localized: "Minimum drill"), r.min_drill ?? 0.2),
            ("hole_to_hole", String(localized: "Hole to hole"), r.hole_to_hole ?? 0.25),
            ("edge_clearance", String(localized: "Edge clearance"), r.edge_clearance ?? 0.3),
            ("route_grid", String(localized: "Routing grid"), r.route_grid ?? 0.25),
        ]
    }

    var body: some View {
        PCBDialogFrame(title: "Design Rules", error: error, ok: apply) {
            VStack(spacing: VFSpace.s) {
                ForEach(rows, id: \.0) { key, label, now in
                    lengthRow(label, Binding(get: { values[key] ?? now }, set: { values[key] = $0 }))
                }
            }
        }
    }

    private func apply() {
        guard !values.isEmpty else { dismiss(); return }
        error = refusal(model) { model.setRules(values) }
        if error == nil { dismiss() }
    }
}

// MARK: Net classes

struct DeskNetClassesDialog: View {
    @Environment(\.viaFormTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    let model: PCBModel
    @State private var name = ""
    @State private var clearance = 0.2
    @State private var trackWidth = 0.4
    @State private var error: String?

    var body: some View {
        PCBDialogFrame(title: "Net Classes", okTitle: String(localized: "Define Class"), error: error,
                       okDisabled: name.trimmingCharacters(in: .whitespaces).isEmpty, ok: apply) {
            VStack(alignment: .leading, spacing: VFSpace.s) {
                let classes = model.project?.net_classes ?? []
                if classes.isEmpty {
                    Text("No net classes yet: every net uses the design rules.").font(VFFont.small).foregroundStyle(theme.inkSecondary)
                } else {
                    ForEach(classes, id: \.name) { c in
                        Button {
                            name = c.name; clearance = c.clearance; trackWidth = c.track_width
                        } label: {
                            HStack {
                                Text(c.name).font(VFFont.rowEmphasis)
                                Spacer()
                                Text("\(VFFormat.lengths([c.track_width])) track, \(VFFormat.lengths([c.clearance])) clearance")
                                    .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                Divider().padding(.vertical, VFSpace.xxs)
                HStack {
                    Text("Name").font(VFFont.row)
                    Spacer()
                    TextField("Power", text: $name).frame(width: 140)
                }
                lengthRow(String(localized: "Clearance"), $clearance)
                lengthRow(String(localized: "Track width"), $trackWidth)
                Text("Assign a class to a net from the inspector, with a part selected.").font(VFFont.micro).foregroundStyle(theme.inkTertiary)
            }
        }
    }

    private func apply() {
        let n = name.trimmingCharacters(in: .whitespaces)
        error = refusal(model) { model.defineNetClass(name: n, clearance: clearance, trackWidth: trackWidth) }
        if error == nil { dismiss() }
    }
}

// MARK: Zone

/// The settings the next drawn zone gets: net, layer, clearance, thermal gap and spokes. OK picks
/// the Zone tool so the next clicks draw it.
struct DeskZoneDialog: View {
    @Environment(\.dismiss) private var dismiss
    @Bindable var model: PCBModel

    var body: some View {
        PCBDialogFrame(title: "Zone", okTitle: String(localized: "Draw Zone"), okDisabled: (model.project?.nets ?? []).isEmpty, ok: {
            if model.zoneNet == nil { model.zoneNet = model.project?.nets.first?.id }
            model.tool = .zone
            dismiss()
        }) {
            VStack(spacing: VFSpace.s) {
                HStack {
                    Text("Net").font(VFFont.row)
                    Spacer()
                    Picker("", selection: Binding(get: { model.zoneNet ?? model.project?.nets.first?.id ?? -1 }, set: { model.zoneNet = $0 })) {
                        ForEach(model.project?.nets ?? []) { n in Text(n.name).tag(n.id) }
                    }
                    .labelsHidden().frame(width: 160)
                }
                HStack {
                    Text("Layer").font(VFFont.row)
                    Spacer()
                    VFSegmented("Copper layer", selection: $model.layer, items: ["F.Cu", "B.Cu"], title: { $0 }).frame(width: 140)
                }
                lengthRow(String(localized: "Clearance"), $model.zoneSettings.clearance)
                lengthRow(String(localized: "Thermal gap"), $model.zoneSettings.thermalGap)
                lengthRow(String(localized: "Spoke width"), $model.zoneSettings.spokeWidth)
                lengthRow(String(localized: "Minimum width"), $model.zoneSettings.minWidth)
            }
        }
    }
}

// MARK: Autoroute

struct DeskAutorouteDialog: View {
    @Environment(\.viaFormTheme) private var theme
    @Environment(\.dismiss) private var dismiss
    let model: PCBModel
    /// The project's pipeline, so the run shows in the jobs list; nil when standalone.
    var flow: OpaquePointer?
    @State private var front = true
    @State private var back = true
    @State private var width = 0.25
    @State private var vias = true
    @State private var ripup = true

    var body: some View {
        VStack(alignment: .leading, spacing: VFSpace.l) {
            Text("Autoroute").font(VFFont.title).foregroundStyle(theme.ink)
            if let st = model.routing {
                VStack(alignment: .leading, spacing: VFSpace.s) {
                    ProgressView(value: Double(st.done), total: Double(max(st.total, 1)))
                    Text(st.total > 0 ? String(localized: "Routing \(st.done) of \(st.total)") : String(localized: "Planning the routes"))
                        .font(VFFont.small).foregroundStyle(theme.inkSecondary)
                }
                HStack {
                    Spacer()
                    Button(String(localized: "Stop")) { model.cancelRoute() }
                        .buttonStyle(.vfSecondary)
                        .keyboardShortcut(".", modifiers: .command)
                }
            } else {
                VStack(spacing: VFSpace.s) {
                    Toggle(String(localized: "Front copper (F.Cu)"), isOn: $front)
                    Toggle(String(localized: "Back copper (B.Cu)"), isOn: $back)
                    lengthRow(String(localized: "Track width"), $width)
                    Toggle(String(localized: "Use vias"), isOn: $vias)
                    Toggle(String(localized: "Rip up and retry"), isOn: $ripup)
                }
                if model.messageIsError, let m = model.message { InlineError(m) }
                HStack {
                    Spacer()
                    Button(String(localized: "Close")) { dismiss() }
                        .buttonStyle(.vfSecondary)
                        .keyboardShortcut(.cancelAction)
                    Button(String(localized: "Run")) { run() }
                        .buttonStyle(.vfPrimary)
                        .keyboardShortcut(.defaultAction)
                        .vfDisabled(!front && !back, reason: String(localized: "Pick at least one copper layer"))
                }
            }
        }
        .padding(VFSpace.xl)
        .frame(minWidth: 380)
        .background(theme.panel)
        // The run ends (done, stopped or failed): the result shows on the canvas.
        .onChange(of: model.routing == nil) { _, ended in if ended && !model.messageIsError { dismiss() } }
    }

    private func run() {
        let layers = [front ? "F.Cu" : nil, back ? "B.Cu" : nil].compactMap { $0 }
        model.autoroute(flow: flow, params: ["layers": layers, "width": width, "vias": vias, "ripup": ripup])
    }
}
#endif
