import SwiftUI

/// The interactive router (route.*): a demo board, click or tap to start a route and move its
/// head, via, commit, tune, undo and redo, and the board clearance check.
struct ElecRoutingScreen: View {
    private let session = "pro-lab-routing"

    @State private var demo = "bundle"
    @State private var board: [String: Any] = [:]
    @State private var layer = "F.Cu"
    @State private var routing = false
    @State private var head: [CGPoint] = []
    @State private var cursor: CGPoint?
    @State private var lastTap: CGPoint?
    @State private var tuneNet = "SIG"
    @State private var tuneTarget = 30.0
    @State private var status: String = ""
    @State private var statusOK = true
    @State private var last: ElecReply?
    @State private var check: ElecReply?

    private var layers: [String] { (board["layers"] as? [String]) ?? ["F.Cu", "B.Cu"] }
    private var netNames: [String] { board.elecObjs("nets").compactMap { $0.str("name") } }

    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
    #else
    private var compact: Bool { false }
    #endif

    var body: some View {
        VStack(spacing: 0) {
            if compact {
                // On a phone the toolbar is wider than the screen: let it scroll sideways.
                ScrollView(.horizontal, showsIndicators: false) {
                    toolbar
                        .padding(.horizontal)
                        .padding(.vertical, 8)
                }
            } else {
                toolbar
                    .padding(.horizontal)
                    .padding(.vertical, 8)
            }
            Divider()
            if compact {
                // Board on top, panel below: a 280 pt side panel does not fit beside the board.
                VStack(spacing: 0) {
                    boardView
                        .frame(maxWidth: .infinity)
                        .frame(height: 300)
                    Divider()
                    sidePanel
                }
            } else {
                HStack(spacing: 0) {
                    boardView
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    Divider()
                    sidePanel
                        .frame(width: 280)
                }
            }
        }
        .task { await load() }
    }

    private var boardView: some View {
        ElecBoardView(board: board, activeLayer: layer, head: head, marker: lastTap) { p in
            Task { await tap(p) }
        } hover: { cursor = $0 }
    }

    // MARK: Toolbar

    private var toolbar: some View {
        HStack(spacing: 10) {
            Picker("Board", selection: $demo) {
                Text("Bundle").tag("bundle")
                Text("Walk").tag("walk")
                Text("Pair").tag("pair")
                Text("Empty").tag("empty")
            }
            .fixedSize()
            .onChange(of: demo) { Task { await load() } }
            Picker("Layer", selection: $layer) {
                ForEach(layers, id: \.self) { Text($0).tag($0) }
            }
            .pickerStyle(.segmented)
            .fixedSize()
            .disabled(routing)
            Spacer()
            Group {
                Button("Via", systemImage: "circle.circle") { Task { await via() } }
                    .disabled(!routing)
                Button("Commit", systemImage: "checkmark") { Task { await commit() } }
                    .disabled(!routing)
                    .keyboardShortcut(.return, modifiers: [])
                Button("Cancel", systemImage: "xmark") { Task { await act("route.cancel", [:], ok: "Route dropped") ; routing = false; head = [] } }
                    .disabled(!routing)
                    .keyboardShortcut(.escape, modifiers: [])
                Divider().frame(height: 18)
                Button("Undo", systemImage: "arrow.uturn.backward") { Task { await act("route.history.undo", [:], ok: "Undone") } }
                    .disabled(routing)
                    .keyboardShortcut("z", modifiers: .command)
                Button("Redo", systemImage: "arrow.uturn.forward") { Task { await act("route.history.redo", [:], ok: "Redone") } }
                    .disabled(routing)
                    .keyboardShortcut("z", modifiers: [.command, .shift])
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.bordered)
            .help("Via, commit, cancel, undo, redo")
        }
    }

    // MARK: Side panel

    private var sidePanel: some View {
        Form {
            Section("Route") {
                HStack(alignment: .firstTextBaseline) {
                    Image(systemName: routing ? "pencil.tip" : "hand.tap")
                        .foregroundStyle(routing ? Color.accentColor : .secondary)
                    Text(routing ? "Click to move the head" : "Click a pad or track end to start")
                        .font(.callout)
                }
                if let m = last?.obj, let len = m.num("length_mm") {
                    ElecStatGrid {
                        ElecStat(title: "Head length", value: ElecFormat.num(len, 2), unit: "mm", tint: .accentColor)
                        ElecStat(title: "Moved", value: "\(Int(m.obj("stats")?.num("lines_moved") ?? 0))")
                    }
                }
                if !status.isEmpty {
                    Label(status, systemImage: statusOK ? "info.circle" : "exclamationmark.triangle.fill")
                        .font(.callout)
                        .foregroundStyle(statusOK ? Color.secondary : Color.orange)
                        .textSelection(.enabled)
                }
                if let c = cursor {
                    LabeledContent("Cursor") {
                        Text("\(ElecFormat.num(c.x, 2)), \(ElecFormat.num(c.y, 2)) mm").monospacedDigit()
                    }
                    .font(.caption)
                }
            }
            Section("Tune") {
                Picker("Net", selection: $tuneNet) {
                    ForEach(netNames.isEmpty ? [tuneNet] : netNames, id: \.self) { Text($0).tag($0) }
                }
                ProNumberField(label: "Target", value: $tuneTarget, unit: "mm")
                ProRunButton("Tune") {
                    await act("route.tune", ["net": tuneNet, "target": tuneTarget], ok: nil)
                    if let o = last?.obj, last?.ok == true {
                        status = "Tuned \(tuneNet): \(ElecFormat.num(o.num("length_before"), 2)) to \(ElecFormat.num(o.num("length_after"), 2)) mm, \(Int(o.num("bumps") ?? 0)) bumps"
                    }
                }
                .disabled(routing)
            }
            Section("Clearance check") {
                ProRunButton("Check board") { await runCheck() }
                if let c = check?.obj, check?.ok == true {
                    let v = c.elecObjs("violations")
                    ElecStatGrid {
                        ElecStat(title: "Violations", value: "\(v.count)", tint: v.isEmpty ? .green : .red)
                    }
                    ForEach(Array(v.prefix(30).enumerated()), id: \.offset) { _, x in
                        Text(violationText(x)).font(.caption).textSelection(.enabled)
                    }
                }
                ElecReplyFooter(reply: check, title: "Raw JSON (check)")
            }
            Section {
                ElecReplyFooter(reply: last)
            }
        }
        .formStyle(.grouped)
    }

    private func violationText(_ v: [String: Any]) -> String {
        if let m = v.str("message") { return m }
        return ProEngine.pretty(v).replacingOccurrences(of: "\n", with: " ")
    }

    // MARK: Actions

    private func load() async {
        routing = false
        head = []
        lastTap = nil
        let r = await ElecReply.run("route.board.demo", ["case": demo, "session": session])
        last = r
        board = r.obj.obj("board") ?? [:]
        if !layers.contains(layer) { layer = layers.first ?? "F.Cu" }
        if !netNames.contains(tuneNet) { tuneNet = netNames.first ?? "SIG" }
        status = r.ok ? "\(Int(r.obj.num("items") ?? 0)) items loaded" : ""
        statusOK = true
        check = nil
    }

    private func refresh() async {
        let r = await ElecReply.run("route.board.get", ["session": session])
        if let b = r.value as? [String: Any] { board = b }
    }

    private func runCheck() async {
        check = await ElecReply.run("route.board.check", ["session": session])
    }

    /// Runs a command, keeps its reply, reloads the board.
    private func act(_ id: String, _ params: [String: Any], ok: String?) async {
        var p = params
        p["session"] = session
        let r = await ElecReply.run(id, p)
        last = r
        if let f = r.failure {
            status = f.message.isEmpty ? f.code : f.message
            statusOK = false
        } else if let ok {
            status = ok
            statusOK = true
        }
        await refresh()
    }

    private func tap(_ p: CGPoint) async {
        if routing {
            let to = snapGrid(p)
            lastTap = to
            await act("route.move", ["to": ["x": to.x, "y": to.y]], ok: nil)
            if let m = last?.obj, last?.ok == true {
                head = m.elecObjs("head").map { CGPoint(x: $0.num("x") ?? 0, y: $0.num("y") ?? 0) }
                let reached = (m["reached"] as? Bool) ?? false
                status = reached ? "Head at \(ElecFormat.num(to.x, 2)), \(ElecFormat.num(to.y, 2))" : (m.str("reason") ?? m.str("status") ?? "Blocked")
                statusOK = reached
            }
        } else {
            let at = snapToCopper(p) ?? snapGrid(p)
            lastTap = at
            await act("route.start", ["at": ["x": at.x, "y": at.y], "layer": layer], ok: nil)
            if last?.ok == true {
                routing = true
                head = [at]
                let net = last?.obj.num("net").flatMap { id in
                    board.elecObjs("nets").first { $0.num("id") == id }?.str("name")
                }
                status = "Routing \(net ?? "net") on \(layer)"
                statusOK = true
            }
        }
    }

    private func via() async {
        let other = layers.first { $0 != layer } ?? layer
        await act("route.via", ["layer": other], ok: "Via placed, now on \(other)")
        if last?.ok == true { layer = other }
    }

    private func commit() async {
        await act("route.commit", [:], ok: nil)
        if let c = last?.obj, last?.ok == true {
            status = "Committed: \(Int(c.num("items") ?? 0)) items on the board"
            statusOK = true
            routing = false
            head = []
        }
    }

    private func snapGrid(_ p: CGPoint) -> CGPoint {
        CGPoint(x: (p.x * 10).rounded() / 10, y: (p.y * 10).rounded() / 10)
    }

    /// The nearest pad, via or track end within 1.5 mm, so a start lands on copper.
    private func snapToCopper(_ p: CGPoint) -> CGPoint? {
        var best: (CGPoint, CGFloat)?
        func consider(_ q: CGPoint) {
            let d = hypot(q.x - p.x, q.y - p.y)
            if d < 1.5, d < (best?.1 ?? .infinity) { best = (q, d) }
        }
        for item in board.elecObjs("items") {
            switch item.str("kind") {
            case "pad", "via":
                if let at = item.obj("at") { consider(ElecBoardView.pt(at)) }
            case "segment":
                if let a = item.obj("a") { consider(ElecBoardView.pt(a)) }
                if let b = item.obj("b") { consider(ElecBoardView.pt(b)) }
            default: break
            }
        }
        return best?.0
    }
}

// MARK: - Board drawing

/// A router board drawn with Canvas: outline, keepouts, tracks per layer (active layer on top),
/// pads, vias and the route head. Clicks and hover report board millimetres.
struct ElecBoardView: View {
    let board: [String: Any]
    let activeLayer: String
    let head: [CGPoint]
    let marker: CGPoint?
    let onTap: (CGPoint) -> Void
    let hover: (CGPoint?) -> Void

    static let layerColors: [String: Color] = [
        "F.Cu": Color(red: 0.86, green: 0.22, blue: 0.20),
        "B.Cu": Color(red: 0.24, green: 0.48, blue: 0.95),
        "In1.Cu": Color(red: 0.85, green: 0.70, blue: 0.20),
        "In2.Cu": Color(red: 0.70, green: 0.35, blue: 0.85),
    ]

    static func pt(_ d: [String: Any]) -> CGPoint { CGPoint(x: d.num("x") ?? 0, y: d.num("y") ?? 0) }

    /// Board-space bounds: the outline, or every item when there is none.
    private var bounds: CGRect {
        var pts = board.elecObjs("outline").map(Self.pt)
        if pts.isEmpty {
            for item in board.elecObjs("items") {
                for k in ["at", "a", "b"] { if let o = item.obj(k) { pts.append(Self.pt(o)) } }
                pts += item.elecObjs("outline").map(Self.pt)
            }
        }
        guard let minX = pts.map(\.x).min(), let maxX = pts.map(\.x).max(),
              let minY = pts.map(\.y).min(), let maxY = pts.map(\.y).max() else {
            return CGRect(x: 0, y: 0, width: 30, height: 20)
        }
        let hasOutline = !board.elecObjs("outline").isEmpty
        let m: CGFloat = hasOutline ? 0 : 3
        return CGRect(x: minX - m, y: minY - m, width: max(maxX - minX + 2 * m, 1), height: max(maxY - minY + 2 * m, 1))
    }

    private struct Transform {
        let scale: CGFloat
        let origin: CGPoint
        let bounds: CGRect
        func view(_ p: CGPoint) -> CGPoint {
            CGPoint(x: origin.x + (p.x - bounds.minX) * scale, y: origin.y + (p.y - bounds.minY) * scale)
        }
        func board(_ v: CGPoint) -> CGPoint {
            CGPoint(x: (v.x - origin.x) / scale + bounds.minX, y: (v.y - origin.y) / scale + bounds.minY)
        }
    }

    private func transform(_ size: CGSize) -> Transform {
        let b = bounds, pad: CGFloat = 24
        let s = min((size.width - 2 * pad) / b.width, (size.height - 2 * pad) / b.height)
        let origin = CGPoint(x: (size.width - b.width * s) / 2, y: (size.height - b.height * s) / 2)
        return Transform(scale: max(s, 0.01), origin: origin, bounds: b)
    }

    var body: some View {
        GeometryReader { geo in
            let t = transform(geo.size)
            Canvas { ctx, _ in draw(&ctx, t) }
                .contentShape(Rectangle())
                .onTapGesture(coordinateSpace: .local) { onTap(t.board($0)) }
                .onContinuousHover(coordinateSpace: .local) { phase in
                    switch phase {
                    case .active(let p): hover(t.board(p))
                    case .ended: hover(nil)
                    }
                }
        }
        .background(Color(red: 0.10, green: 0.11, blue: 0.12))
        .accessibilityLabel("Board")
    }

    private func draw(_ ctx: inout GraphicsContext, _ t: Transform) {
        let items = board.elecObjs("items")

        // Outline
        let outline = board.elecObjs("outline").map(Self.pt)
        if outline.count > 2 {
            var p = Path()
            p.addLines(outline.map(t.view))
            p.closeSubpath()
            ctx.fill(p, with: .color(Color(red: 0.09, green: 0.20, blue: 0.14)))
            ctx.stroke(p, with: .color(.yellow.opacity(0.7)), lineWidth: 1.5)
        }

        // Keepouts
        for k in items where k.str("kind") == "keepout" {
            let pts = k.elecObjs("outline").map(Self.pt)
            guard pts.count > 2 else { continue }
            var p = Path()
            p.addLines(pts.map(t.view))
            p.closeSubpath()
            ctx.fill(p, with: .color(.red.opacity(0.12)))
            ctx.stroke(p, with: .color(.red.opacity(0.7)), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
        }

        // Tracks: inactive layers first, dimmed; the active layer on top.
        let segs = items.filter { $0.str("kind") == "segment" }
        let present = Set(segs.compactMap { $0.str("layer") })
        let order = present.filter { $0 != activeLayer }.sorted() + (present.contains(activeLayer) ? [activeLayer] : [])
        for layer in order {
            let color = Self.layerColors[layer] ?? .gray
            let active = layer == activeLayer
            for s in segs where s.str("layer") == layer {
                guard let a = s.obj("a"), let b = s.obj("b") else { continue }
                var p = Path()
                p.move(to: t.view(Self.pt(a)))
                p.addLine(to: t.view(Self.pt(b)))
                let w = max(1, CGFloat(s.num("width") ?? 0.2) * t.scale)
                ctx.stroke(p, with: .color(color.opacity(active ? 0.95 : 0.45)),
                           style: StrokeStyle(lineWidth: w, lineCap: .round))
            }
        }

        // Pads
        for pad in items where pad.str("kind") == "pad" {
            guard let at = pad.obj("at") else { continue }
            let c = t.view(Self.pt(at))
            let shape = pad.obj("shape") ?? [:]
            let gold = Color(red: 0.85, green: 0.70, blue: 0.30)
            if shape.str("type") == "circle" || shape.num("diameter") != nil {
                let r = max(2, CGFloat(shape.num("diameter") ?? 0.6) * t.scale / 2)
                ctx.fill(Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r)), with: .color(gold))
            } else {
                let w = max(3, CGFloat(shape.num("width") ?? shape.num("w") ?? 0.6) * t.scale)
                let h = max(3, CGFloat(shape.num("height") ?? shape.num("h") ?? 0.6) * t.scale)
                ctx.fill(Path(CGRect(x: c.x - w / 2, y: c.y - h / 2, width: w, height: h)), with: .color(gold))
            }
        }

        // Vias
        for v in items where v.str("kind") == "via" {
            guard let at = v.obj("at") else { continue }
            let c = t.view(Self.pt(at))
            let r = max(2.5, CGFloat(v.num("diameter") ?? 0.6) * t.scale / 2)
            let d = max(1, CGFloat(v.num("drill") ?? 0.3) * t.scale / 2)
            ctx.fill(Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r)), with: .color(Color(white: 0.75)))
            ctx.fill(Path(ellipseIn: CGRect(x: c.x - d, y: c.y - d, width: 2 * d, height: 2 * d)), with: .color(.black))
        }

        // Head of the route in progress
        if head.count > 1 {
            var p = Path()
            p.addLines(head.map(t.view))
            ctx.stroke(p, with: .color(.white.opacity(0.9)), style: StrokeStyle(lineWidth: 1, dash: [3, 3]))
        }
        if let m = marker {
            let c = t.view(m)
            var cross = Path()
            cross.move(to: CGPoint(x: c.x - 6, y: c.y)); cross.addLine(to: CGPoint(x: c.x + 6, y: c.y))
            cross.move(to: CGPoint(x: c.x, y: c.y - 6)); cross.addLine(to: CGPoint(x: c.x, y: c.y + 6))
            ctx.stroke(cross, with: .color(.white), lineWidth: 1)
        }

        // Legend
        var x: CGFloat = 10
        for layer in (board["layers"] as? [String]) ?? [] {
            let color = Self.layerColors[layer] ?? .gray
            ctx.fill(Path(roundedRect: CGRect(x: x, y: 10, width: 10, height: 10), cornerRadius: 2), with: .color(color))
            ctx.draw(Text(layer).font(.caption2).foregroundStyle(.white.opacity(layer == activeLayer ? 1 : 0.6)),
                     at: CGPoint(x: x + 14, y: 15), anchor: .leading)
            x += 64
        }
    }
}
