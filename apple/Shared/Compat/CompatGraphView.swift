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

    /// Sizes of a node and the room one needs in a column.
    enum Metrics {
        static let nodeWidth: CGFloat = 128
        static let nodeHeight: CGFloat = 30
        /// Gap kept between two nodes of a column.
        static let nodeGap: CGFloat = 6
        /// Fewest nodes a column shows before it folds the rest into a "+N" node.
        static let minSlots = 3
        /// At most this many edges keep their interface label; more edges collide on the canvas
        /// (the reasons list holds the same facts).
        static let labelledEdges = 8
    }

    /// A "+N" node standing for the nodes a crowded column does not show.
    struct More: Equatable {
        let column: Int
        let hidden: Int
        let center: CGPoint
    }

    /// Where every node sits for a canvas of `size`.
    struct Placement: Equatable {
        var spots: [String: CGPoint] = [:]
        var more: [More] = []
        /// The height the nodes need; the canvas is at least this tall, so nodes never overlap.
        var height: CGFloat = 0
        var labelsEdges = true
    }

    /// The layout rule: a column shows as many nodes as fit its height, with one slot kept for a
    /// "+N" node that stands for the rest and expands the column when tapped (`expanded`). The
    /// nodes kept are the root, then the ones on a broken edge, then on an unknown one, then
    /// the others in their order, so the problems are never the nodes folded away. An edge whose
    /// end is folded away is not drawn. Edge labels are drawn only up to `Metrics.labelledEdges`
    /// drawn edges.
    static func place(_ graph: CompatGraph, root: String, size: CGSize, expanded: Set<Int> = []) -> Placement {
        let columns = Self.columns(graph, root: root)
        let lo = columns.values.min() ?? 0, hi = columns.values.max() ?? 0
        let pitch = Metrics.nodeHeight + Metrics.nodeGap
        let slots = max(Metrics.minSlots, Int(size.height / pitch) - 1)
        func rank(_ id: String) -> Int {
            if id == root { return 0 }
            let states = graph.edges.filter { $0.requirer == id || $0.provider == id }.map(\.state)
            return states.contains(.broken) ? 1 : states.contains(.unknown) ? 2 : 3
        }
        var out = Placement()
        var shown: [String: Int] = [:]   // item to row in its column, for nodes that stay
        var rows: [Int: (kept: [String], hidden: Int)] = [:]
        for c in lo...hi {
            let ids = graph.nodes.map(\.item).filter { columns[$0] == c }
            if ids.count <= slots || expanded.contains(c) {
                rows[c] = (ids, 0)
            } else {
                let order = ids.enumerated().sorted { (rank($0.element), $0.offset) < (rank($1.element), $1.offset) }
                let keep = Set(order.prefix(slots - 1).map(\.element))
                rows[c] = (ids.filter(keep.contains), ids.count - (slots - 1))
            }
        }
        let tallest = rows.values.map { $0.kept.count + ($0.hidden > 0 ? 1 : 0) }.max() ?? 0
        out.height = max(size.height, CGFloat(tallest + 1) * pitch)
        let span = max(hi - lo, 1)
        for c in lo...hi {
            guard let r = rows[c] else { continue }
            let total = r.kept.count + (r.hidden > 0 ? 1 : 0)
            let x = hi == lo ? size.width / 2
                : Metrics.nodeWidth / 2 + VFSpace.l + (size.width - Metrics.nodeWidth - 2 * VFSpace.l) * CGFloat(c - lo) / CGFloat(span)
            for (i, id) in r.kept.enumerated() {
                shown[id] = i
                out.spots[id] = CGPoint(x: x, y: out.height * (CGFloat(i) + 1) / (CGFloat(total) + 1))
            }
            if r.hidden > 0 {
                out.more.append(More(column: c, hidden: r.hidden, center: CGPoint(x: x, y: out.height * (CGFloat(total)) / (CGFloat(total) + 1))))
            }
        }
        let drawn = graph.edges.filter { e in e.provider.map { out.spots[$0] != nil } == true && out.spots[e.requirer] != nil }
        out.labelsEdges = drawn.count <= Metrics.labelledEdges
        return out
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
/// root, edges coloured by their state (dashed when unknown, so colour is never alone). A crowded
/// column folds into a "+N" node that expands it (see `CompatGraphLayout.place`).
struct CompatGraphView: View {
    @Environment(\.viaFormTheme) private var theme
    let graph: CompatGraph
    let root: String
    @State private var expanded: Set<Int> = []

    private enum Metrics {
        static let labelInset: CGFloat = 6
        static let labelChars = 16
        static let arrow: CGFloat = 7
        static let arrowSpread = 0.45
        static let thin: CGFloat = 1.5
        static let thick: CGFloat = 2.5
        static let dash: [CGFloat] = [4, 3]
    }
    private let nodeSize = CGSize(width: CompatGraphLayout.Metrics.nodeWidth, height: CompatGraphLayout.Metrics.nodeHeight)

    var body: some View {
        GeometryReader { geo in
            let plan = CompatGraphLayout.place(graph, root: root, size: geo.size, expanded: expanded)
            ScrollView(.vertical, showsIndicators: plan.height > geo.size.height) {
                ZStack {
                    canvas(plan)
                    ForEach(plan.more, id: \.column) { m in
                        Button { expanded.insert(m.column) } label: { Color.clear }
                            .buttonStyle(.plain)
                            .frame(width: nodeSize.width, height: nodeSize.height)
                            .contentShape(Rectangle())
                            .position(m.center)
                            .accessibilityLabel(String(localized: "Show \(m.hidden) more"))
                    }
                }
                .frame(width: geo.size.width, height: plan.height)
            }
        }
    }

    private func canvas(_ plan: CompatGraphLayout.Placement) -> some View {
        Canvas { context, _ in
            let spots = plan.spots
            for e in graph.edges {
                guard let p = e.provider, let a = spots[e.requirer], let b = spots[p] else { continue }
                draw(e, from: a, to: b, labelled: plan.labelsEdges, in: &context)
            }
            for n in graph.nodes {
                guard let at = spots[n.item] else { continue }
                let box = CGRect(x: at.x - nodeSize.width / 2, y: at.y - nodeSize.height / 2, width: nodeSize.width, height: nodeSize.height)
                let shape = Path(roundedRect: box, cornerRadius: VFRadius.control)
                context.fill(shape, with: .color(n.item == root ? theme.selection : theme.well))
                context.stroke(shape, with: .color(theme.hairline), lineWidth: VFSize.hairline)
                drawLabel(Self.fit(n.label), in: box, context: &context)
            }
            for m in plan.more {
                let box = CGRect(x: m.center.x - nodeSize.width / 2, y: m.center.y - nodeSize.height / 2, width: nodeSize.width, height: nodeSize.height)
                let shape = Path(roundedRect: box, cornerRadius: VFRadius.control)
                context.fill(shape, with: .color(theme.well))
                context.stroke(shape, with: .color(theme.inkSecondary), style: StrokeStyle(lineWidth: VFSize.hairline, dash: Metrics.dash))
                drawLabel("+\(m.hidden)", in: box, context: &context)
            }
        }
        .accessibilityChildren {
            ForEach(graph.edges) { e in
                Text(CompatGraphLayout.sentence(e, in: graph))
            }
        }
    }

    private func drawLabel(_ string: String, in box: CGRect, context: inout GraphicsContext) {
        let text = context.resolve(Text(string).font(VFFont.small).foregroundStyle(theme.ink))
        // The label stays inside the box: clipped to it, with room at both ends.
        context.drawLayer { layer in
            layer.clip(to: Path(box.insetBy(dx: Metrics.labelInset, dy: 0)))
            layer.draw(text, in: box.insetBy(dx: Metrics.labelInset, dy: 0))
        }
    }

    /// A label cut with an ellipsis so it fits inside the node.
    private static func fit(_ label: String) -> String {
        label.count <= Metrics.labelChars ? label : String(label.prefix(Metrics.labelChars - 1)) + "…"
    }

    private func draw(_ e: CompatEdge, from a: CGPoint, to b: CGPoint, labelled: Bool, in context: inout GraphicsContext) {
        let dir: CGFloat = b.x >= a.x ? 1 : -1
        let start = CGPoint(x: a.x + dir * nodeSize.width / 2, y: a.y)
        let end = CGPoint(x: b.x - dir * nodeSize.width / 2, y: b.y)
        var line = Path()
        line.move(to: start)
        line.addLine(to: end)
        let color = e.state.color(theme)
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
        guard labelled else { return }
        let mid = CGPoint(x: (start.x + end.x) / 2, y: (start.y + end.y) / 2 - VFSpace.s)
        context.draw(context.resolve(Text(e.interface).font(VFFont.micro).foregroundStyle(theme.inkSecondary)), at: mid, anchor: .bottom)
    }
}
