import SwiftUI

/// Mechanical domain screens of Pro Lab: GD&T and tolerances, CAM, fatigue and motion.
struct MechanicalToolScreen: View {
    let tool: ProTool

    var body: some View {
        switch tool {
        case .tolerances: TolerancesScreen()
        case .cam: CamScreen()
        case .fatigue: FatigueScreen()
        default: ProCommandList(prefixes: ["gdt.", "cam.", "fatigue."], tool: tool)
        }
    }
}

/// Runs a command and keeps its raw reply and error for a screen section.
@MainActor
@Observable
final class MechCall {
    var raw: Any?
    var failure: ProEngine.Failure?

    func run(_ id: String, _ params: [String: Any]) async -> [String: Any]? {
        switch await GMEngine.call(id, params) {
        case .success(let v):
            raw = v
            failure = nil
            return v as? [String: Any] ?? ["value": v]
        case .failure(let f):
            failure = f
            return nil
        }
    }

    func runAny(_ id: String, _ params: [String: Any]) async -> Any? {
        switch await GMEngine.call(id, params) {
        case .success(let v):
            raw = v
            failure = nil
            return v
        case .failure(let f):
            failure = f
            return nil
        }
    }
}
