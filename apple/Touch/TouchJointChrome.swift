#if os(iOS)
import SwiftUI

/// The iPad's assemble tools in Shapr3D's grammar (Shapr3D has no joints, so Fusion's commands
/// take its tool column and option rows): a prompt pill on the canvas, the option rows of the
/// running `JointSession` in one tile with the blue Done on top and the red Cancel at the foot,
/// and the engine's refusal under them. Offset, Angle and the limits open the touch keypad.
struct TouchJointChrome: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: DesignModel

    /// What sits under the tool column (the rail footer): the joint tile while a joint dialog
    /// runs (before any other tool's footer), Done and Cancel while a tool runs, Delete in a
    /// sketch, else nothing.
    enum RailFooter: Equatable { case joint, tool, sketchDelete }

    static func railFooter(_ model: DesignModel, runningTool: Bool) -> RailFooter? {
        if JointSession.handles(model.genericCommand?.id ?? "") { return .joint }
        if runningTool { return .tool }
        if model.sketchOpen { return .sketchDelete }
        return nil
    }

    /// The option rows of the running joint dialog, in column order. Numeric rows (offset,
    /// angle, minimum, maximum, value, ratio) carry no choices: the view draws a number field.
    static func rows(_ model: DesignModel) -> [ToolOptionRow] {
        let s = JointSession.of(model)
        func typeRow() -> ToolOptionRow {
            ToolOptionRow(id: "type", title: String(localized: "Type"), symbol: s.type.symbol,
                          choices: JointSession.JointType.allCases.map { t in ToolMode(id: t.rawValue, title: t.title, on: s.type == t) { s.type = t } })
        }
        func snapRow() -> ToolOptionRow {
            let side = s.sides[min(max(s.activeSide, 0), 1)]
            return ToolOptionRow(id: "snap", title: String(localized: "Snap"), symbol: "scope",
                                 choices: JointSession.Snap.allCases.map { snap in
                                     ToolMode(id: snap.rawValue, title: snap.title, on: side.snap == snap) {
                                         var all = s.sides
                                         all[min(max(s.activeSide, 0), 1)].snap = snap
                                         s.sides = all
                                     }
                                 })
        }
        func toggle(_ id: String, _ title: String, _ symbol: String, _ on: Bool, _ flip: @escaping () -> Void) -> ToolOptionRow {
            ToolOptionRow(id: id, title: title, symbol: symbol, isOn: on, toggle: flip)
        }
        func number(_ id: String, _ title: String, _ symbol: String) -> ToolOptionRow {
            ToolOptionRow(id: id, title: title, symbol: symbol)
        }
        switch s.kind {
        case .joint:
            var out = [typeRow(), snapRow(),
                       toggle("flip", String(localized: "Flip"), "arrow.up.arrow.down", s.flip) { s.flip.toggle() },
                       number("offset", String(localized: "Offset"), "arrow.up.to.line"),
                       number("angle", String(localized: "Angle"), "angle")]
            if s.type.moves {
                out += [number("minimum", String(localized: "Minimum"), "arrow.down.to.line"),
                        number("maximum", String(localized: "Maximum"), "arrow.up.to.line")]
            }
            out.append(toggle("animate", String(localized: "Animate"), "play.circle", s.animate) { s.animate.toggle() })
            return out
        case .asBuilt:
            var out = [typeRow()]
            if s.type.moves {
                out += [number("minimum", String(localized: "Minimum"), "arrow.down.to.line"),
                        number("maximum", String(localized: "Maximum"), "arrow.up.to.line")]
            }
            return out
        case .origin: return [snapRow()]
        case .rigidGroup: return []
        case .drive: return [jointChoice(model, "joint", s.driveJoint) { s.driveJoint = $0 }, number("value", String(localized: "Value"), "dial.medium")]
        case .motionLink:
            return [jointChoice(model, "jointA", s.linkA, title: String(localized: "Joint 1")) { s.linkA = $0 },
                    jointChoice(model, "jointB", s.linkB, title: String(localized: "Joint 2")) { s.linkB = $0 },
                    number("ratio", String(localized: "Ratio"), "divide"),
                    toggle("reverse", String(localized: "Reverse"), "arrow.uturn.backward", s.reverse) { s.reverse.toggle() }]
        case .limits:
            return [jointChoice(model, "joint", s.driveJoint) { s.driveJoint = $0 },
                    number("minimum", String(localized: "Minimum"), "arrow.down.to.line"),
                    number("maximum", String(localized: "Maximum"), "arrow.up.to.line")]
        case .contactSets: return [toggle("contacts", String(localized: "Contact Sets"), "hand.point.up.left", s.contactsOn) { s.contactsOn.toggle() }]
        case .newComponent: return [toggle("activate", String(localized: "Activate"), "checkmark.circle", s.activate) { s.activate.toggle() }]
        case nil: return []
        }
    }

    private static func jointChoice(_ model: DesignModel, _ id: String, _ current: String, title: String = String(localized: "Joint"),
                                    _ pick: @escaping (String) -> Void) -> ToolOptionRow {
        ToolOptionRow(id: id, title: title, symbol: "link",
                      choices: DesignJointList.load(model).map { j in ToolMode(id: j.name, title: j.name, on: j.name == current) { pick(j.name) } })
    }

    /// The pill's words: what the tool waits for.
    static func prompt(_ model: DesignModel) -> String? {
        let s = JointSession.of(model)
        switch s.kind {
        case .joint where s.editing == nil:
            if s.sides[0].pick == nil { return String(localized: "Tap a face on the first part") }
            if s.sides[1].pick == nil { return String(localized: "Tap a face on the second part") }
            return nil
        case .origin where s.sides[0].pick == nil: return String(localized: "Tap a face for the joint origin")
        case .asBuilt, .rigidGroup: return s.occurrences.count < 2 ? String(localized: "Tap two components") : nil
        default: return s.missingInput()
        }
    }

    var body: some View {
        let s = JointSession.of(model)
        let missing = s.missingInput()
        VStack(alignment: .leading, spacing: TouchRail.gap) {
            TouchRailGroup {
                Button { s.commit() } label: {
                    TouchRailRow(symbol: "checkmark", title: String(localized: "Done"), subtitle: missing,
                                 active: missing == nil, enabled: missing == nil, tint: theme.accentText)
                }
                .buttonStyle(.touchRail)
                .vfDisabled(missing != nil, reason: missing ?? "")
                .accessibilityLabel(Text("Done"))
                if s.kind == .newComponent {
                    TextField("Name", text: Bindable(s).componentName)
                        .textFieldStyle(.roundedBorder)
                        .padding(.horizontal, VFSpace.s)
                }
                ForEach(Self.rows(model)) { row in optionRow(row, s) }
                Button { s.cancel() } label: {
                    TouchRailRow(symbol: "xmark", title: String(localized: "Cancel"), tint: theme.danger)
                }
                .buttonStyle(.touchRail)
                .accessibilityLabel(Text("Cancel"))
            }
            if let e = s.error { InlineError(e).frame(maxWidth: 260) }
        }
        .modifier(JointPickSync(model: model))
    }

    @ViewBuilder private func optionRow(_ row: ToolOptionRow, _ s: JointSession) -> some View {
        if let value = numberBinding(row.id, s) {
            HStack(spacing: VFSpace.s) {
                Image(systemName: row.symbol).foregroundStyle(theme.inkSecondary).accessibilityHidden(true)
                Text(row.title).font(VFFont.row).foregroundStyle(theme.ink)
                Spacer(minLength: 0)
                NumberField(row.title, value: value.binding, unit: VFUnit(symbol: value.unit), step: value.step, width: 76)
                    .labelHiddenVisually()
            }
            .padding(.horizontal, VFSpace.s)
            .frame(minHeight: VFSize.touchTarget)
        } else if row.choices.isEmpty {
            Button { row.toggle?() } label: {
                TouchRailRow(symbol: row.symbol, title: row.title, subtitle: row.value, active: row.isOn)
            }
            .buttonStyle(.touchRail)
            .accessibilityLabel(Text(row.title))
            .accessibilityValue(Text(row.value))
            .accessibilityAddTraits(row.isOn ? .isSelected : [])
        } else {
            Menu {
                ForEach(row.choices) { c in
                    Toggle(c.title, isOn: Binding(get: { c.on }, set: { if $0 { c.pick() } }))
                }
            } label: {
                TouchRailRow(symbol: row.symbol, title: row.title, subtitle: row.value)
            }
            .menuStyle(.button)
            .modifier(TouchRailPress(rail: true))
            .accessibilityLabel(Text(row.title))
            .accessibilityValue(Text(row.value))
        }
    }

    private func numberBinding(_ id: String, _ s: JointSession) -> (binding: Binding<Double>, unit: String, step: Double)? {
        let lengthOrAngle = s.type.angular ? "deg" : "mm"
        func optional(_ get: @escaping () -> Double?, _ set: @escaping (Double?) -> Void, _ fallback: Double) -> Binding<Double> {
            Binding(get: { get() ?? fallback }, set: { set($0) })
        }
        switch id {
        case "offset": return (Bindable(s).offset, "mm", 1)
        case "angle": return (Bindable(s).angle, "deg", 15)
        case "minimum": return (optional({ s.minLimit }, { s.minLimit = $0 }, s.type.angular ? -90 : -10), s.kind == .limits ? "" : lengthOrAngle, 5)
        case "maximum": return (optional({ s.maxLimit }, { s.maxLimit = $0 }, s.type.angular ? 90 : 10), s.kind == .limits ? "" : lengthOrAngle, 5)
        case "value": return (Bindable(s).driveValue, "", 5)
        case "ratio": return (Bindable(s).ratio, "", 0.1)
        default: return nil
        }
    }
}

extension TouchRootView {
    /// The command the generic sheet shows: none for a command with its own option rows.
    @MainActor static func genericSheetCommand(_ model: DesignModel) -> CommandInfo? {
        guard let c = model.genericCommand, !JointSession.handles(c.id) else { return nil }
        return c
    }
}

/// The canvas pill of a running joint tool: what it waits for.
struct TouchJointPromptPill: View {
    let model: DesignModel

    var body: some View {
        if let p = TouchJointChrome.prompt(model) {
            Text(p)
                .font(VFFont.row)
                .padding(.horizontal, VFSpace.m)
                .frame(minHeight: 36)
                .vfSurface(.control, radius: 18)
                .accessibilityAddTraits(.updatesFrequently)
        }
    }
}
#endif
