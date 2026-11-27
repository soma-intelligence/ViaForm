import SwiftUI

/// Keeps a window's assembly mated to its design: attaches the `AssembleModel` to the design
/// when the window appears, then mates again (`mate_cad`) whenever the design changes, so a
/// joint made, edited, deleted or undone in the design reaches `assembly.json` at once.
struct AssembleSync: ViewModifier {
    let design: DesignModel
    let assemble: AssembleModel
    let flow: FlowModel

    func body(content: Content) -> some View {
        content
            .onAppear { assemble.attach(design: design, flow: flow) }
            .onChange(of: design.snapshot.revision) { _, _ in
                // A joint dialog's preview is not a design change to mate.
                guard !JointSession.of(design).applied else { return }
                assemble.syncFromDesign()
            }
    }
}
