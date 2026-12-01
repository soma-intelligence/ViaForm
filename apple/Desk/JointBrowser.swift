#if os(macOS)
import SwiftUI

/// The design's joints read once per revision: the browser folder and the timeline tiles share
/// one `joint.inspect` per change, like `DesignOutlineCache`.
@MainActor
enum DesignJointsCache {
    private static var rows: [ObjectIdentifier: (revision: Int, rows: [DesignJointRow])] = [:]

    static func rows(_ model: DesignModel) -> [DesignJointRow] {
        let key = ObjectIdentifier(model), rev = model.snapshot.revision
        if let hit = rows[key], hit.revision == rev { return hit.rows }
        let fresh = DesignJointList.load(model)
        rows[key] = (rev, fresh)
        return fresh
    }
}

/// Fusion's Joints folder in the browser (fusion-desktop.md 1.5), after Origin and before
/// Components: one row per joint with its type icon and the name the engine keeps ("Rev1").
/// Double click opens Edit Joint; the context menu edits limits, drives, suppresses or deletes.
struct JointsBrowserFolder: View {
    @Environment(\.viaFormTheme) private var theme
    let model: DesignModel
    @State private var open = true

    static func rows(_ model: DesignModel) -> [DesignJointRow] { DesignJointsCache.rows(model) }

    var body: some View {
        let rows = Self.rows(model)
        if !rows.isEmpty {
            DisclosureGroup(isExpanded: $open) {
                ForEach(rows) { j in row(j) }
            } label: {
                Label("Joints", systemImage: "link").foregroundStyle(theme.ink)
            }
        }
    }

    private func row(_ j: DesignJointRow) -> some View {
        HStack(spacing: VFSpace.xs) {
            Image(systemName: j.symbol).foregroundStyle(theme.inkSecondary).frame(width: 16).accessibilityHidden(true)
            Text(j.name).lineLimit(1)
            Spacer(minLength: 0)
        }
        .opacity(j.suppressed ? 0.45 : 1)
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { JointSession.of(model).beginEdit(joint: j.name) }
        .help(String(localized: "\(j.typeTitle) joint: double-click to edit"))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("\(j.name), \(j.typeTitle)\(j.suppressed ? String(localized: ", suppressed") : "")"))
        .accessibilityAction(named: Text("Edit Joint")) { JointSession.of(model).beginEdit(joint: j.name) }
        .contextMenu { JointMenu(model: model, joint: j) }
    }
}

/// The verbs of one design joint, shared by the browser row and the timeline tile.
struct JointMenu: View {
    let model: DesignModel
    let joint: DesignJointRow

    var body: some View {
        Button("Edit Joint") { JointSession.of(model).beginEdit(joint: joint.name) }
        Button("Edit Joint Limits") { open("joint.limits") { $0.driveJoint = joint.name } }
        Button("Drive Joints") { open("joint.drive") { $0.driveJoint = joint.name; $0.driveValue = joint.value ?? 0 } }
        Button(joint.suppressed ? "Unsuppress" : "Suppress") { model.run("joint.edit", ["joint": joint.name, "suppressed": !joint.suppressed]) }
        Divider()
        Button("Delete", role: .destructive) { model.run("joint.delete", ["joint": joint.name]) }
    }

    private func open(_ id: String, _ fill: (JointSession) -> Void) {
        guard let c = model.commands.first(where: { $0.id == id }) else { return }
        model.genericCommand = c
        let s = JointSession.of(model)
        s.ensureStarted()
        fill(s)
    }
}

/// One timeline tile per joint after the feature tiles (the engine's timeline lists features
/// only), the same size as a feature tile; double click opens Edit Joint.
struct JointTimelineTiles: View {
    @Environment(\.viaFormTheme) private var theme
    let model: DesignModel

    static func count(_ model: DesignModel) -> Int { DesignJointsCache.rows(model).count }

    var body: some View {
        HStack(spacing: 0) {
            ForEach(DesignJointsCache.rows(model)) { j in
                Image(systemName: j.symbol)
                    .font(VFFont.glyph(12))
                    .foregroundStyle(j.suppressed ? theme.inkTertiary : theme.ink)
                    .frame(width: 20, height: 20)
                    .background(RoundedRectangle(cornerRadius: 3).fill(theme.panel))
                    .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(theme.accent.opacity(0.55), lineWidth: 1))
                    .frame(width: 22, height: 30)
                    .contentShape(Rectangle())
                    .onTapGesture(count: 2) { JointSession.of(model).beginEdit(joint: j.name) }
                    .help(String(localized: "\(j.name) (\(j.typeTitle) joint): double-click to edit"))
                    .contextMenu { JointMenu(model: model, joint: j) }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text("\(j.name), \(j.typeTitle) joint"))
                    .accessibilityAddTraits(.isButton)
                    .accessibilityAction { JointSession.of(model).beginEdit(joint: j.name) }
            }
        }
    }
}
#endif
