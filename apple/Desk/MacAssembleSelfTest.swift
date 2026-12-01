#if os(macOS)
import SwiftUI

/// Track A2 on the Mac: Fusion's ASSEMBLE menu, keys and Joint dialog.
enum MacAssembleSelfTest {
    @MainActor static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let m = DesignModel()
        m.newDesign()
        let panel = FusionRibbon.panels(tab: "SOLID", commands: m.commands).first { $0.name == "ASSEMBLE" }
        let ids = panel?.commands.map(\.id) ?? []
        out.append((Array(ids.prefix(7)) == ["component.create", "joint.create", "joint.as_built", "joint.origin", "joint.rigid_group", "joint.drive", "joint.motion_link"],
                    "A2 ASSEMBLE lists Fusion's commands in Fusion's order: \(ids.prefix(7))"))
        out.append((DeskKeymap.command(for: "J", in: .design, model: m)?.id == "joint.create", "A2 J opens Joint"))
        out.append((DeskKeymap.command(for: "Shift+J", in: .design, model: m)?.id == "joint.as_built", "A2 Shift+J opens As-built Joint"))
        if let joint = m.commands.first(where: { $0.id == "joint.create" }) { CommandRouter.run(joint, m) }
        JointSession.of(m).ensureStarted()
        out.append((JointSession.of(m).kind == .joint && JointSession.handles(m.genericCommand?.id ?? ""), "A2 the Joint command opens the Joint dialog, not the generic form"))
        out.append((CommandDialog.missing(m) != nil, "A2 OK waits for both parts in the Joint dialog"))
        CommandDialog.cancel(m)
        out.append((m.genericCommand == nil, "A2 Cancel closes the Joint dialog"))
        // Browser, timeline and the Assemble ribbon on the project.
        let d = DesignModel()
        d.newDesign()
        for (id, p) in AssembleSelfTest.chainSteps { d.run(id, p, quiet: true) }
        out.append((JointsBrowserFolder.rows(d).map(\.name) == ["Rev1", "Rev2"], "A2 the browser's Joints folder lists the design's joints"))
        out.append((JointTimelineTiles.count(d) == 2, "A2 the timeline shows one tile per joint after the features"))
        let groups = AssembleRibbon.groups(.assembly, product: .design).flatMap(\.commands).map(\.id)
        out.append((groups.starts(with: ["component.create", "joint.create", "joint.as_built"]), "A2 Assemble's ASSEMBLY tab starts with New Component, Joint, As-built Joint: \(groups)"))
        out.append((AssembleRibbon.unavailableReason("dragTip", product: .design, kinTool: false) != nil, "A2 Drag Tip says why without a tool frame"))
        return out
    }
}
#endif
