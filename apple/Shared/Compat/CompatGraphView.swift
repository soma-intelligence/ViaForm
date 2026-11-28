import SwiftUI

/// Where the items of a compat graph sit: one column per step away from the root, the items
/// that need the root on the left and the ones it needs on the right.
enum CompatGraphLayout {
    /// Item id to column: the root is 0, a provider is one more than its requirer, a requirer one less.
    static func columns(_ graph: CompatGraph, root: String) -> [String: Int] {
        var col: [String: Int] = [root: 0]
        var changed = true
        while changed {
            changed = false
            for e in graph.edges {
                guard let p = e.provider else { continue }
                if let r = col[e.requirer], col[p] == nil { col[p] = r + 1; changed = true }
                else if let c = col[p], col[e.requirer] == nil { col[e.requirer] = c - 1; changed = true }
            }
        }
        return col
    }

    /// The accessibility sentence of one edge.
    static func sentence(_ e: CompatEdge, in graph: CompatGraph) -> String {
        let name = { (id: String) in graph.nodes.first { $0.item == id }?.label ?? id }
        let to = e.provider.map(name) ?? String(localized: "nothing")
        let base = "\(name(e.requirer)) to \(to), \(e.interface): \(e.state.title)"
        guard let reason = e.reason, !reason.isEmpty else { return base }
        return base + ", " + reason
    }
}

/// The compat graph around one item: nodes as rounded labels in columns by distance from the
/// root, edges coloured by their state (dashed when unknown, so colour is never alone).
struct CompatGraphView: View {
    @Environment(\.viaFormTheme) private var theme
    let graph: CompatGraph
    let root: String

    private enum Metrics {
        static let nodeWidth: CGFloat = 128
        static let nodeHeight: CGFloat = 30
        static let labelInset: CGFloat = 6
        static let labelChars = 16
        static let arrow: CGFloat = 7
        static let arrowSpread = 0.45
        static let thin: CGFloat = 1.5
        static let thick: CGFloat = 2.5
        static let dash: [CGFloat] = [4, 3]
    }
    private let nodeSize = CGSize(width: Metrics.nodeWidth, height: Metrics.nodeHeight)

    var body: some View {
        let columns = CompatGraphLayout.columns(graph, root: root)
        Canvas { context, size in
            let spots = positions(columns, in: size)
            for e in graph.edges {
                guard let p = e.provider, let a = spots[e.requirer], let b = spots[p] else { continue }
                draw(e, from: a, to: b, in: &context)
            }
            for n in graph.nodes {
                guard let at = spots[n.item] else { continue }
                let box = CGRect(x: at.x - nodeSize.width / 2, y: at.y - nodeSize.height / 2, width: nodeSize.width, height: nodeSize.height)
                let shape = Path(roundedRect: box, cornerRadius: VFRadius.control)
                context.fill(shape, with: .color(n.item == root ? theme.selection : theme.well))
                context.stroke(shape, with: .color(theme.hairline), lineWidth: VFSize.hairline)
                let text = context.resolve(Text(Self.fit(n.label)).font(VFFont.small).foregroundStyle(theme.ink))
                // The label stays inside the box: clipped to it, with room at both ends.
                context.drawLayer { layer in
                    layer.clip(to: Path(box.insetBy(dx: Metrics.labelInset, dy: 0)))
                    layer.draw(text, in: box.insetBy(dx: Metrics.labelInset, dy: 0))
                }
            }
        }
        .accessibilityChildren {
            ForEach(graph.edges) { e in
                Text(CompatGraphLayout.sentence(e, in: graph))
            }
        }
    }

    /// A label cut with an ellipsis so it fits inside the node.
    private static func fit(_ label: String) -> String {
        label.count <= Metrics.labelChars ? label : String(label.prefix(Metrics.labelChars - 1)) + "…"
    }

    /// Node centres: a column per step, the nodes of a column spread over the height.
    private func positions(_ columns: [String: Int], in size: CGSize) -> [String: CGPoint] {
        let lo = columns.values.min() ?? 0, hi = columns.values.max() ?? 0
        let span = max(hi - lo, 1)
        var out: [String: CGPoint] = [:]
        for c in lo...hi {
            let ids = graph.nodes.map(\.item).filter { columns[$0] == c }
            for (i, id) in ids.enumerated() {
                let x = hi == lo ? size.width / 2
                    : nodeSize.width / 2 + VFSpace.l + (size.width - nodeSize.width - 2 * VFSpace.l) * CGFloat(c - lo) / CGFloat(span)
                let y = size.height * (CGFloat(i) + 1) / (CGFloat(ids.count) + 1)
                out[id] = CGPoint(x: x, y: y)
            }
        }
        return out
    }

    private func draw(_ e: CompatEdge, from a: CGPoint, to b: CGPoint, in context: inout GraphicsContext) {
        let dir: CGFloat = b.x >= a.x ? 1 : -1
        let start = CGPoint(x: a.x + dir * nodeSize.width / 2, y: a.y)
        let end = CGPoint(x: b.x - dir * nodeSize.width / 2, y: b.y)
        var line = Path()
        line.move(to: start)
        line.addLine(to: end)
        let color = theme.status(e.state.vfStatus)
        let style = StrokeStyle(lineWidth: e.state == .broken ? Metrics.thick : Metrics.thin, lineCap: .round,
                                dash: e.state == .unknown ? Metrics.dash : [])
        context.stroke(line, with: .color(color), style: style)
        // Arrow head at the provider.
        let angle = atan2(end.y - start.y, end.x - start.x)
        var head = Path()
        head.move(to: end)
        head.addLine(to: CGPoint(x: end.x - Metrics.arrow * cos(angle - Metrics.arrowSpread), y: end.y - Metrics.arrow * sin(angle - Metrics.arrowSpread)))
        head.addLine(to: CGPoint(x: end.x - Metrics.arrow * cos(angle + Metrics.arrowSpread), y: end.y - Metrics.arrow * sin(angle + Metrics.arrowSpread)))
        head.closeSubpath()
        context.fill(head, with: .color(color))
        let mid = CGPoint(x: (start.x + end.x) / 2, y: (start.y + end.y) / 2 - VFSpace.s)
        context.draw(context.resolve(Text(e.interface).font(VFFont.micro).foregroundStyle(theme.inkSecondary)), at: mid, anchor: .bottom)
    }
}
