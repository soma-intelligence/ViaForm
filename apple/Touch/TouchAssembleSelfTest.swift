#if os(iOS)
import SwiftUI

/// Track A2 on the iPad: the assemble tools in the column, the Joint option rows and the
/// window's own assembly.
enum TouchAssembleSelfTest {
    @MainActor static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        var c = TouchColumnContext()
        c.assembleStage = true
        let titles = TouchColumnLayout.items(c).map(\.title)
        out.append((titles.starts(with: [String(localized: "Search"), String(localized: "Joint"), String(localized: "As-built")]),
                    "A2 the iPad column lists the assemble tools on the Assemble stage: \(titles)"))
        let m = DesignModel()
        m.newDesign()
        for (id, p) in AssembleSelfTest.twoPartSteps { m.run(id, p, quiet: true) }
        m.genericCommand = m.commands.first { $0.id == "joint.create" }
        JointSession.of(m).ensureStarted()
        let rows = TouchJointChrome.rows(m).map(\.id)
        out.append((rows.starts(with: ["type", "snap", "flip"]), "A2 the iPad Joint shows Shapr3D option rows: \(rows)"))
        out.append((TouchRootView.genericSheetCommand(m) == nil, "A2 the iPad does not open the generic sheet for Joint"))
        JointSession.of(m).cancel()
        let asm = AssembleModel()
        asm.attach(design: m, flow: FlowModel())
        out.append((asm.product == .design, "A2 the iPad has its own AssembleModel on the open project"))
        return out
    }
}
#endif
