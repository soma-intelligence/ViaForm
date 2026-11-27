import SwiftUI

/// Generative domain screens of Pro Lab. Placeholder until the domain's screens land.
struct GenerativeToolScreen: View {
    let tool: ProTool

    var body: some View {
        ProCommandList(prefixes: [], tool: tool)
    }
}
