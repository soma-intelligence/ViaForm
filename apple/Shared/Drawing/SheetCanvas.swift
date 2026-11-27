import SwiftUI

/// The paper map of the sheet canvas: paper millimetres (y up) to view points (y down), from the
/// fit of the sheet into the view, the zoom and the pan.
struct PaperMap: Equatable {
    var scale: CGFloat
    var origin: CGPoint  // view point of paper (0, 0)

    static func fit(_ sheet: CGSize, in view: CGSize, zoom: CGFloat = 1, pan: CGSize = .zero, margin: CGFloat = 24) -> PaperMap {
        let s = max(0.01, min((view.width - 2 * margin) / max(sheet.width, 1), (view.height - 2 * margin) / max(sheet.height, 1))) * zoom
        let ox = (view.width - sheet.width * s) / 2 + pan.width
        let oy = (view.height + sheet.height * s) / 2 + pan.height
        return PaperMap(scale: s, origin: CGPoint(x: ox, y: oy))
    }

    func view(_ p: CGPoint) -> CGPoint { CGPoint(x: origin.x + p.x * scale, y: origin.y - p.y * scale) }
    func paper(_ v: CGPoint) -> CGPoint { CGPoint(x: (v.x - origin.x) / scale, y: (origin.y - v.y) / scale) }
}

/// The sheet as paper: every scene item in its line type, text in Helvetica at its height,
/// orphans red, the selected views tinted. Pinch or scroll zooms, a drag pans (or moves the
/// selected view with Select), a tap goes to the armed tool.
struct SheetCanvas: View {
    @Bindable var model: DrawingModel
    var accent: Color = .accentColor
    @State private var zoom: CGFloat = 1
    @State private var pinch: CGFloat = 1
    @State private var pan: CGSize = .zero
    @State private var dragPan: CGSize = .zero
    @State private var moving: CGPoint?
    /// The stroke being drawn with a stroke tool (paper mm).
    @State private var stroke: [CGPoint] = []

    var body: some View {
        GeometryReader { geo in
            let sheet = model.scene?.size ?? CGSize(width: 420, height: 297)
            let map = PaperMap.fit(sheet, in: geo.size, zoom: zoom * pinch, pan: CGSize(width: pan.width + dragPan.width, height: pan.height + dragPan.height))
            Canvas { ctx, _ in
                draw(&ctx, map: map, sheet: sheet)
            }
            .contentShape(Rectangle())
            .gesture(
                SpatialTapGesture().onEnded { e in model.click(at: map.paper(e.location)) }
            )
            .simultaneousGesture(
                DragGesture(minimumDistance: 4)
                    .onChanged { g in
                        let start = map.paper(g.startLocation)
                        if model.tool.takesStroke {
                            if stroke.isEmpty { stroke = [start] }
                            stroke.append(map.paper(g.location))
                            return
                        }
                        if model.tool == .select, let v = model.selection.first, model.scene?.view(at: start) == v {
                            moving = g.location
                        } else {
                            dragPan = g.translation
                        }
                    }
                    .onEnded { g in
                        if !stroke.isEmpty {
                            model.stroke(stroke)
                            stroke = []
                            return
                        }
                        if moving != nil, let v = model.selection.first, let box = model.scene?.views.first(where: { $0.id == v }) {
                            let d = CGPoint(x: g.translation.width / map.scale, y: -g.translation.height / map.scale)
                            let c = CGPoint(x: box.rect.midX + d.x, y: box.rect.midY + d.y)
                            model.moveSelected(to: c)
                        } else {
                            pan.width += g.translation.width
                            pan.height += g.translation.height
                        }
                        moving = nil
                        dragPan = .zero
                    }
            )
            .simultaneousGesture(
                MagnifyGesture()
                    .onChanged { pinch = $0.magnification }
                    .onEnded { zoom = min(40, max(0.2, zoom * $0.magnification)); pinch = 1 }
            )
            .onTapGesture(count: 2) {
                if model.tool.takesStroke { model.finishTool() } else { zoom = 1; pan = .zero }
            }
            .accessibilityLabel(Text("Drawing sheet"))
        }
        .background(Color(white: 0.86))
    }

    private func draw(_ ctx: inout GraphicsContext, map: PaperMap, sheet: CGSize) {
        let paper = CGRect(origin: map.view(CGPoint(x: 0, y: sheet.height)), size: CGSize(width: sheet.width * map.scale, height: sheet.height * map.scale))
        ctx.fill(Path(paper).offsetBy(dx: 2, dy: 3), with: .color(.black.opacity(0.12)))
        ctx.fill(Path(paper), with: .color(.white))
        guard let scene = model.scene else { return }
        let ink = Color(red: 0.08, green: 0.08, blue: 0.09)
        let red = Color(red: 0xE5 / 255, green: 0x32 / 255, blue: 0x2D / 255)
        for v in scene.views where model.selection.contains(v.id) {
            let r = v.rect.insetBy(dx: -2, dy: -2)
            let a = map.view(CGPoint(x: r.minX, y: r.maxY))
            ctx.fill(Path(roundedRect: CGRect(x: a.x, y: a.y, width: r.width * map.scale, height: r.height * map.scale), cornerRadius: 3), with: .color(accent.opacity(0.10)))
        }
        if let m = moving, let v = model.selection.first, let box = scene.views.first(where: { $0.id == v }) {
            _ = m
            let r = box.rect
            let a = map.view(CGPoint(x: r.minX, y: r.maxY))
            ctx.stroke(Path(CGRect(x: a.x, y: a.y, width: r.width * map.scale, height: r.height * map.scale)), with: .color(accent), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
        }
        // The tool in progress: points clicked so far, the stroke being drawn, the detail circle.
        let pending = model.machine.points.map { CGPoint(x: $0[0], y: $0[1]) }
        for line in [pending, stroke] where line.count >= 2 {
            var p = Path()
            p.addLines(line.map(map.view))
            ctx.stroke(p, with: .color(accent), style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
        }
        if model.tool == .detailView, let c = pending.first, let r = model.machine.radius {
            let v = map.view(c), rr = r * map.scale
            ctx.stroke(Path(ellipseIn: CGRect(x: v.x - rr, y: v.y - rr, width: 2 * rr, height: 2 * rr)), with: .color(accent), lineWidth: 1.5)
        }
        for item in scene.items {
            let selected = model.selection.contains(item.owner.replacingOccurrences(of: "view:", with: ""))
            let color = item.layer.isOrphan ? red : (selected ? accent : ink)
            switch item {
            case .path(let layer, let segs, let closed, _):
                var p = Path()
                var last: CGPoint?
                for s in segs {
                    let st = s.start
                    if last.map({ abs($0.x - st.x) > 1e-6 || abs($0.y - st.y) > 1e-6 }) ?? true { p.move(to: map.view(st)) }
                    switch s {
                    case .line(_, let b):
                        p.addLine(to: map.view(b)); last = b
                    case .arc(let c, let r, let a0, let a1):
                        // y flips, so a counter-clockwise paper arc is clockwise on screen.
                        p.addArc(center: map.view(c), radius: r * map.scale, startAngle: .degrees(-a0), endAngle: .degrees(-a1), clockwise: true)
                        last = CGPoint(x: c.x + r * cos(a1 * .pi / 180), y: c.y + r * sin(a1 * .pi / 180))
                    case .cubic(_, let b, let c2, let d):
                        p.addCurve(to: map.view(d), control1: map.view(b), control2: map.view(c2)); last = d
                    }
                }
                if closed { p.closeSubpath() }
                let w = max(0.5, layer.widthMM * map.scale)
                ctx.stroke(p, with: .color(color), style: StrokeStyle(lineWidth: w, lineCap: .round, lineJoin: .round, dash: layer.dashMM.map { $0 * map.scale }))
            case .fill(_, let rings, _):
                var p = Path()
                for ring in rings where ring.count >= 3 {
                    p.move(to: map.view(ring[0]))
                    for q in ring.dropFirst() { p.addLine(to: map.view(q)) }
                    p.closeSubpath()
                }
                ctx.fill(p, with: .color(color), style: FillStyle(eoFill: true))
            case .text(_, let at, let height, let angle, let anchor, let text, _):
                let size = height * map.scale
                guard size >= 1.5 else { continue }
                let t = Text(text).font(.custom("Helvetica", size: size)).foregroundStyle(color)
                var c = ctx
                c.translateBy(x: map.view(at).x, y: map.view(at).y)
                c.rotate(by: .degrees(-angle))
                // Helvetica: the cap height sits at 0.718 em; anchors name the cap box.
                let resolved = c.resolve(t)
                let sz = resolved.measure(in: CGSize(width: 10_000, height: 10_000))
                let fx: CGFloat = anchor.hasSuffix("left") ? 0 : (anchor.hasSuffix("right") ? 1 : 0.5)
                let fy: CGFloat = anchor.hasPrefix("bottom") ? 0 : (anchor.hasPrefix("top") ? 1 : 0.5)
                let cap = 0.718 * size
                // Baseline of the text line in the measured box: about 0.8 of its height.
                let baseline = sz.height * 0.8
                let x = -fx * sz.width
                let y = -baseline + fy * cap
                c.draw(resolved, at: CGPoint(x: x, y: y), anchor: .topLeading)
            }
        }
    }
}
