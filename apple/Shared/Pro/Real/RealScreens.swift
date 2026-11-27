import SwiftUI

/// Real domain screens of Pro Lab. Placeholder until the domain's screens land.
struct RealToolScreen: View {
    let tool: ProTool

    var body: some View {
        ProCommandList(prefixes: [], tool: tool)
    }
}
