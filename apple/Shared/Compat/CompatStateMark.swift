import SwiftUI

extension CompatEdgeState {
    /// The colour of this state in the compat views, from the theme. Compatible is neutral: it
    /// says the contracts match, not that anything was checked.
    func color(_ theme: ViaFormTheme) -> Color {
        switch self {
        case .verified: theme.success
        case .compatible: theme.inkSecondary
        case .broken: theme.danger
        case .unknown: theme.inkTertiary
        }
    }
}

/// The state of one item or edge as a static mark: a filled check when verified, a hollow ring
/// when compatible, a cross when broken, a dashed ring when unknown. Nothing animates (the
/// pipeline's running mark is a spinner, which reads as loading). Shape and colour both say it.
struct CompatStateMark: View {
    @Environment(\.viaFormTheme) private var theme
    let state: CompatEdgeState
    var size: CGFloat = VFSize.dot * 2
    var reason: String? = nil

    private enum Metrics {
        static let ring: CGFloat = 1.5
        static let dash: [CGFloat] = [2, 2]
    }

    var body: some View {
        let color = state.color(theme)
        Group {
            switch state {
            case .verified:
                Image(systemName: "checkmark.circle.fill").resizable().scaledToFit().foregroundStyle(color)
            case .compatible:
                Circle().strokeBorder(color, lineWidth: Metrics.ring)
            case .broken:
                Image(systemName: "xmark.circle.fill").resizable().scaledToFit().foregroundStyle(color)
            case .unknown:
                Circle().strokeBorder(color, style: StrokeStyle(lineWidth: Metrics.ring, dash: Metrics.dash))
            }
        }
        .frame(width: size, height: size)
        .frame(minWidth: size + 3, minHeight: size + 3)
        .help(reason.map { "\(state.title): \($0)" } ?? state.title)
        .accessibilityElement()
        .accessibilityLabel(Text(state.title))
        .accessibilityValue(reason.map { Text($0) } ?? Text(""))
    }
}
