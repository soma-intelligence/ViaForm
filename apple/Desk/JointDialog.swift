#if os(macOS)
import SwiftUI

extension Notification.Name {
    /// The ASSEMBLE menu's Motion Study: the window opens the Assemble stage and its study panel.
    static let vfOpenMotionStudy = Notification.Name("viaform.openMotionStudy")
}

/// Fusion's Joint dialog and the other assemble dialogs (As-built Joint, Joint Origin, Rigid
/// Group, Drive Joints, Motion Link, Edit Joint Limits, Enable Contact Sets, New Component), drawn
/// inside `CommandDialog` in place of the generic form. The state and the engine commands live in
/// `JointSession`; this view only lays them out the way Fusion does (fusion-desktop.md section 4).
struct JointDialog: View {
    @Environment(\.viaFormTheme) private var theme
    @Bindable var model: DesignModel

    private static let labelWidth: CGFloat = 86
    private static let rowGap: CGFloat = VFSpace.m + VFSpace.xxs

    var body: some View {
        let s = JointSession.of(model)
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: Self.rowGap) {
                switch s.kind {
                case .joint: jointRows(s)
                case .asBuilt: asBuiltRows(s)
                case .origin: originRows(s)
                case .rigidGroup: componentsRow(s)
                case .drive: driveRows(s)
                case .motionLink: linkRows(s)
                case .limits: limitRows(s)
                case .contactSets: Toggle("Enable contact sets", isOn: Bindable(s).contactsOn)
                case .newComponent: componentRows(s)
                case nil: EmptyView()
                }
                if let e = s.error { InlineError(e) }
            }
            .font(FusionTokens.header)
            .controlSize(.small)
            .padding(.horizontal, VFSpace.m)
            .padding(.vertical, VFSpace.s)
            footer(s)
        }
        .modifier(JointPickSync(model: model))
    }

    // MARK: Joint (Position and Motion tabs)

    @ViewBuilder private func jointRows(_ s: JointSession) -> some View {
        VFSegmented(selection: Bindable(s).tab, items: [JointSession.Tab.position, .motion],
                    title: { $0 == .position ? String(localized: "Position") : String(localized: "Motion") })
        if s.tab == .position {
            nameRow(s)
            sideRow(s, 0, String(localized: "Component 1"))
            sideRow(s, 1, String(localized: "Component 2"))
            numberRow(String(localized: "Offset Z"), Bindable(s).offset, unit: "mm", step: 1)
            numberRow(String(localized: "Angle"), Bindable(s).angle, unit: "deg", step: 15)
            Toggle("Flip", isOn: Bindable(s).flip)
        } else {
            typeRow(s)
            if s.type.moves { limitsRows(s) }
            Toggle("Animate", isOn: Bindable(s).animate)
        }
    }

    private func nameRow(_ s: JointSession) -> some View {
        HStack {
            label(String(localized: "Name"))
            TextField("Name", text: Binding(get: { s.name }, set: { s.setName($0) }))
                .textFieldStyle(.roundedBorder)
                .labelsHidden()
        }
    }

    private func sideRow(_ s: JointSession, _ i: Int, _ title: String) -> some View {
        let side = s.sides[i]
        let text = side.occurrence ?? String(localized: "Select")
        return HStack(spacing: VFSpace.xs) {
            SelectionButtonRow(label: title, text: text, count: side.pick == nil ? 0 : 1, active: s.activeSide == i && side.pick == nil,
                               labelWidth: Self.labelWidth, activate: { s.activeSide = i }, clear: { s.clear(side: i) })
            Menu {
                ForEach(JointSession.Snap.allCases) { snap in
                    Button { var all = s.sides; all[i].snap = snap; s.sides = all } label: {
                        if side.snap == snap { Label(snap.title, systemImage: "checkmark") } else { Text(snap.title) }
                    }
                }
            } label: {
                Image(systemName: "scope").accessibilityLabel(Text("Snap"))
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .help(String(localized: "Snap: \(side.snap.title)"))
        }
    }

    private func typeRow(_ s: JointSession) -> some View {
        HStack(spacing: VFSpace.xxs) {
            label(String(localized: "Type"))
            ForEach(JointSession.JointType.allCases) { t in
                Button { s.type = t } label: {
                    Image(systemName: t.symbol)
                        .frame(width: 24, height: 22)
                        .background(RoundedRectangle(cornerRadius: VFRadius.control, style: .continuous)
                            .fill(s.type == t ? theme.accent.opacity(0.18) : .clear))
                }
                .buttonStyle(.plain)
                .help(t.title)
                .accessibilityLabel(Text(t.title))
                .accessibilityAddTraits(s.type == t ? .isSelected : [])
            }
        }
    }

    @ViewBuilder private func limitsRows(_ s: JointSession) -> some View {
        let unit = s.type.angular ? "deg" : "mm"
        optionalNumberRow(String(localized: "Minimum"), Binding(get: { s.minLimit }, set: { s.minLimit = $0 }), unit: unit, fallback: s.type.angular ? -90 : -10)
        optionalNumberRow(String(localized: "Maximum"), Binding(get: { s.maxLimit }, set: { s.maxLimit = $0 }), unit: unit, fallback: s.type.angular ? 90 : 10)
    }

    // MARK: Other kinds

    @ViewBuilder private func asBuiltRows(_ s: JointSession) -> some View {
        nameRow(s)
        componentsRow(s)
        typeRow(s)
        if s.type.moves { limitsRows(s) }
    }

    @ViewBuilder private func originRows(_ s: JointSession) -> some View {
        nameRow(s)
        sideRow(s, 0, String(localized: "Origin"))
    }

    private func componentsRow(_ s: JointSession) -> some View {
        let n = s.occurrences.count
        return SelectionButtonRow(label: String(localized: "Components"), text: n == 0 ? String(localized: "Select") : s.occurrences.joined(separator: ", "),
                                  count: n, active: n < 2, labelWidth: Self.labelWidth, activate: {}, clear: { s.occurrences = []; s.clear(side: 0); s.clear(side: 1) })
    }

    @ViewBuilder private func driveRows(_ s: JointSession) -> some View {
        jointMenu(String(localized: "Joint"), Bindable(s).driveJoint)
        numberRow(String(localized: "Value"), Bindable(s).driveValue, unit: "", step: 5)
    }

    @ViewBuilder private func linkRows(_ s: JointSession) -> some View {
        jointMenu(String(localized: "Joint 1"), Bindable(s).linkA)
        jointMenu(String(localized: "Joint 2"), Bindable(s).linkB)
        HStack {
            label(String(localized: "Ratio"))
            NumberField("Joint 1", value: .constant(1), width: 50).labelHiddenVisually().disabled(true)
            Text(":")
            NumberField("Joint 2", value: Bindable(s).ratio, step: 0.1, width: 60).labelHiddenVisually()
        }
        Toggle("Reverse", isOn: Bindable(s).reverse)
    }

    @ViewBuilder private func limitRows(_ s: JointSession) -> some View {
        jointMenu(String(localized: "Joint"), Bindable(s).driveJoint)
        optionalNumberRow(String(localized: "Minimum"), Binding(get: { s.minLimit }, set: { s.minLimit = $0 }), unit: "", fallback: -90)
        optionalNumberRow(String(localized: "Maximum"), Binding(get: { s.maxLimit }, set: { s.maxLimit = $0 }), unit: "", fallback: 90)
    }

    @ViewBuilder private func componentRows(_ s: JointSession) -> some View {
        HStack {
            label(String(localized: "Name"))
            TextField("Name", text: Bindable(s).componentName).textFieldStyle(.roundedBorder).labelsHidden()
        }
        Toggle("Activate", isOn: Bindable(s).activate)
    }

    // MARK: Pieces

    private func label(_ text: String) -> some View {
        Text(text).font(.callout).foregroundStyle(theme.inkSecondary).frame(width: Self.labelWidth, alignment: .leading)
    }

    private func numberRow(_ title: String, _ value: Binding<Double>, unit: String, step: Double) -> some View {
        HStack {
            label(title)
            Spacer(minLength: 0)
            NumberField(title, value: value, unit: VFUnit(symbol: unit), step: step, width: 82).labelHiddenVisually()
        }
    }

    private func optionalNumberRow(_ title: String, _ value: Binding<Double?>, unit: String, fallback: Double) -> some View {
        HStack {
            Toggle(title, isOn: Binding(get: { value.wrappedValue != nil }, set: { value.wrappedValue = $0 ? fallback : nil }))
                .frame(width: Self.labelWidth, alignment: .leading)
            Spacer(minLength: 0)
            NumberField(title, value: Binding(get: { value.wrappedValue ?? fallback }, set: { value.wrappedValue = $0 }),
                        unit: VFUnit(symbol: unit), step: 5, width: 82)
                .labelHiddenVisually()
                .disabled(value.wrappedValue == nil)
        }
    }

    private func jointMenu(_ title: String, _ selection: Binding<String>) -> some View {
        let names = DesignJointList.load(model).map(\.name)
        return HStack {
            label(title)
            Picker(title, selection: selection) {
                Text("Select").tag("")
                ForEach(names, id: \.self) { Text($0).tag($0) }
            }
            .labelsHidden()
        }
    }

    /// Fusion's footer: (i), OK (greyed until the inputs are set), Cancel.
    private func footer(_ s: JointSession) -> some View {
        let missing = s.missingInput()
        return HStack(spacing: VFSpace.s) {
            Image(systemName: "info.circle.fill").font(VFFont.glyph(11)).foregroundStyle(theme.fusion.ink)
                .help(missing ?? String(localized: "Return accepts, Escape cancels."))
                .accessibilityLabel("Help")
            Spacer(minLength: 0)
            Button { s.commit() } label: { Text("OK").frame(minWidth: 44) }
                .buttonStyle(.vfPrimary)
                .keyboardShortcut(.defaultAction)
                .disabled(missing != nil)
                .help(missing ?? String(localized: "Accept (Return)"))
            Button { s.cancel() } label: { Text("Cancel").frame(minWidth: 44) }
                .buttonStyle(.vfSecondary)
                .keyboardShortcut(.cancelAction)
        }
        .padding(.horizontal, VFSpace.m)
        .padding(.vertical, VFSpace.s)
    }
}
#endif
