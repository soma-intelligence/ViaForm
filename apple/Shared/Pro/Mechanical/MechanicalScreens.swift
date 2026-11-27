import SwiftUI

/// Mechanical domain screens of Pro Lab. Placeholder until the domain's screens land.
struct MechanicalToolScreen: View {
    let tool: ProTool

    var body: some View {
        ProCommandList(prefixes: [], tool: tool)
    }
}
