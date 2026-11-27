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

/// Which history Command-Z (and the Undo buttons) reaches on the design stages, the same rule on
/// the Mac and the iPad: the open drawing's while a drawing covers the window, the assembly's in
/// Assemble when its last edit came after the design's last command, else the design's.
enum DesignUndoRoute: Equatable {
    case drawing, assembly, design

    @MainActor
    static func pick(design: DesignModel, assemble: AssembleModel?, onAssembleStage: Bool) -> DesignUndoRoute {
        if DrawingModel.of(design).isOpen { return .drawing }
        if onAssembleStage, let assemble, assemble.isActive,
           assemble.undoTarget(designSerial: design.lastRun?.serial ?? 0) == .assembly {
            return .assembly
        }
        return .design
    }
}
