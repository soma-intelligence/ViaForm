import SwiftUI

/// Project domain screens of Pro Lab: the local version history and the engine console.
struct ProjectToolScreen: View {
    let tool: ProTool

    var body: some View {
        switch tool {
        case .versions: VersionsScreen()
        case .console: ConsoleScreen()
        default: ProCommandList(prefixes: [], tool: tool)
        }
    }
}
