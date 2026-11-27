import SwiftUI

/// Stackup and impedance: fab templates, the layer cross-section, Z0 / Zdiff calc and solve,
/// differential pair check, and length report and tune on a demo bus (ecad.*).
struct ElecStackupScreen: View {
    // Templates and the evaluated stackup
    @State private var templates: [[String: Any]] = []
    @State private var template = "jlcpcb_4l_jlc04161h_7628"
    @State private var freqGHz = 1.0
    @State private var eval: ElecReply?
    @State private var validate: ElecReply?

    // Impedance
    @State private var layer = "F.Cu"
    @State private var kind = "single"
    @State private var method = "formula"
    @State private var width = 0.2
    @State private var gap = 0.15
    @State private var target = 50.0
    @State private var solveFor = "width"
    @State private var calc: ElecReply?
    @State private var solve: ElecReply?

    // Diff pair
    @State private var pairWidth = 0.15
    @State private var pairGap = 0.15
    @State private var pairLengthP = 20.0
    @State private var pairLengthN = 20.08
    @State private var pairMaxSkew = 0.1
    @State private var pair: ElecReply?

    // Length
    @State private var tolerance = 0.5
    @State private var report: ElecReply?
    @State private var tune: ElecReply?

    private var layers: [[String: Any]] { eval?.obj.elecObjs("layers") ?? [] }
    private var copperNames: [String] {
        layers.filter { $0.str("type") == "copper" }.compactMap { $0.str("name") }
    }

    var body: some View {
        Form {
            stackupSection
            impedanceSection
            pairSection
            lengthSection
        }
        .formStyle(.grouped)
        .task {
            let r = await ElecReply.run("ecad.stackup.templates")
            templates = r.obj.elecObjs("templates")
            await evaluate()
            await runCalc()
            await runLength()
        }
    }

    // MARK: Stackup

    private var stackupSection: some View {
        Section {
            Picker("Template", selection: $template) {
                ForEach(templates.compactMap { $0.str("name") }, id: \.self) { Text($0).tag($0) }
                if templates.isEmpty { Text(template).tag(template) }
            }
            .onChange(of: template) { Task { await evaluate() } }
            ProNumberField(label: "Frequency", value: $freqGHz, unit: "GHz")
                .onSubmit { Task { await evaluate() } }

            ElecStatGrid {
                ElecStat(title: "Copper layers", value: "\(copperNames.count)")
                ElecStat(title: "Thickness", value: ElecFormat.num(eval?.obj.num("thickness_mm"), 3), unit: "mm")
                if let v = validate?.obj {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Validation").font(.caption).foregroundStyle(.secondary)
                        ElecPassBadge(pass: (v["valid"] as? Bool) ?? false, passText: "Valid", failText: "Invalid")
                    }
                }
            }
            if !layers.isEmpty {
                ElecStackupCanvas(layers: layers, highlight: layer)
                    .frame(height: max(220, CGFloat(layers.count) * 30))
            }
            ForEach(Array((validate?.obj.elecObjs("issues") ?? []).enumerated()), id: \.offset) { _, issue in
                ElecIssueRow(issue: issue)
            }
            if let source = templates.first(where: { $0.str("name") == template })?.str("source") {
                Text(source).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            }
            ElecReplyFooter(reply: eval)
        } header: {
            Text("Stackup")
        }
    }

    private func evaluate() async {
        eval = await ElecReply.run("ecad.stackup.eval", ["template": template, "freq_hz": freqGHz * 1e9])
        validate = await ElecReply.run("ecad.stackup.validate", ["template": template])
        if !copperNames.contains(layer), let first = copperNames.first { layer = first }
    }

    // MARK: Impedance

    private var impedanceParams: [String: Any] {
        var p: [String: Any] = ["template": template, "layer": layer, "kind": kind, "width": width,
                                "freq_hz": freqGHz * 1e9]
        if kind != "single" { p["gap"] = gap }
        return p
    }

    private var impedanceSection: some View {
        Section("Impedance") {
            Picker("Layer", selection: $layer) {
                ForEach(copperNames.isEmpty ? [layer] : copperNames, id: \.self) { Text($0).tag($0) }
            }
            Picker("Line", selection: $kind) {
                Text("Single").tag("single")
                Text("Differential").tag("diff")
                Text("Coplanar").tag("coplanar")
            }
            .pickerStyle(.segmented)
            Picker("Method", selection: $method) {
                Text("Formula").tag("formula")
                Text("Field solver").tag("solver")
                Text("Both").tag("both")
            }
            .pickerStyle(.segmented)
            ProNumberField(label: "Width", value: $width, unit: "mm")
            if kind != "single" { ProNumberField(label: "Gap", value: $gap, unit: "mm") }
            ProRunButton("Calculate") { await runCalc() }

            if let c = calc?.obj {
                let results = c.elecObjs("results")
                ForEach(Array(results.enumerated()), id: \.offset) { _, r in
                    VStack(alignment: .leading, spacing: 6) {
                        Text(methodTitle(r.str("method"))).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                        ElecStatGrid {
                            if let zd = r.num("z_diff") {
                                ElecStat(title: "Zdiff", value: ElecFormat.num(zd, 1), unit: "Ω", tint: .accentColor)
                            }
                            ElecStat(title: "Z0", value: ElecFormat.num(r.num("z0"), 1), unit: "Ω",
                                     tint: r.num("z_diff") == nil ? .accentColor : .primary)
                            ElecStat(title: "Eps eff", value: ElecFormat.num(r.num("eps_eff"), 2))
                            ElecStat(title: "Delay", value: ElecFormat.num(r.num("delay_ps_per_mm"), 2), unit: "ps/mm")
                        }
                        if let model = r.str("model") {
                            Text(model).font(.caption).foregroundStyle(.secondary)
                        }
                        ForEach((r.arr("warnings") as? [String]) ?? [], id: \.self) { w in
                            Label(w, systemImage: "exclamationmark.triangle").font(.caption).foregroundStyle(.orange)
                        }
                    }
                }
                if let dev = c.num("deviation_pct") {
                    LabeledContent("Formula vs solver", value: "\(ElecFormat.num(dev, 1)) %")
                }
            }
            ElecReplyFooter(reply: calc)

            Divider()
            ProNumberField(label: kind == "diff" ? "Target Zdiff" : "Target Z0", value: $target, unit: "Ω")
            if kind != "single" {
                Picker("Solve for", selection: $solveFor) {
                    Text("Width").tag("width")
                    Text("Gap").tag("gap")
                }
                .pickerStyle(.segmented)
            }
            ProRunButton("Solve") {
                var p = impedanceParams
                p["target"] = target
                p["method"] = method == "solver" ? "solver" : "formula"
                p["variable"] = kind == "single" ? "width" : solveFor
                solve = await ElecReply.run("ecad.impedance.solve", p)
                if let w = solve?.obj.num("width") { width = (w * 1000).rounded() / 1000 }
                if kind != "single", let g = solve?.obj.num("gap") { gap = (g * 1000).rounded() / 1000 }
            }
            if let s = solve?.obj {
                ElecStatGrid {
                    ElecStat(title: "Width", value: ElecFormat.num(s.num("width"), 3), unit: "mm", tint: .accentColor)
                    if let g = s.num("gap") { ElecStat(title: "Gap", value: ElecFormat.num(g, 3), unit: "mm") }
                    let r = s.obj("result") ?? [:]
                    ElecStat(title: r.num("z_diff") != nil ? "Zdiff" : "Z0",
                             value: ElecFormat.num(r.num("z_diff") ?? r.num("z0"), 1), unit: "Ω")
                }
            }
            ElecReplyFooter(reply: solve)
        }
    }

    private func methodTitle(_ m: String?) -> LocalizedStringKey {
        switch m {
        case "solver": "Field solver"
        case "formula": "Formula"
        default: LocalizedStringKey(m ?? "")
        }
    }

    private func runCalc() async {
        var p = impedanceParams
        p["method"] = method
        calc = await ElecReply.run("ecad.impedance.calc", p)
    }

    // MARK: Diff pair

    private var pairSection: some View {
        Section {
            ProNumberField(label: "Width", value: $pairWidth, unit: "mm")
            ProNumberField(label: "Gap", value: $pairGap, unit: "mm")
            ProNumberField(label: "Length P", value: $pairLengthP, unit: "mm")
            ProNumberField(label: "Length N", value: $pairLengthN, unit: "mm")
            ProNumberField(label: "Max skew", value: $pairMaxSkew, unit: "mm")
            ProRunButton("Check pair") {
                let pitch = pairWidth + pairGap
                let route: [String: Any] = [
                    "layer": layer, "width": pairWidth,
                    "p": [["x": 0.0, "y": 0.0], ["x": pairLengthP, "y": 0.0]],
                    "n": [["x": 0.0, "y": pitch], ["x": pairLengthN, "y": pitch]],
                ]
                pair = await ElecReply.run("ecad.diffpair.check", [
                    "template": template, "route": route,
                    "rule": ["gap": pairGap, "max_skew": pairMaxSkew, "max_uncoupled": 2.0],
                ])
            }
            if let r = pair?.obj {
                ElecStatGrid {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Rule").font(.caption).foregroundStyle(.secondary)
                        ElecPassBadge(pass: (r["ok"] as? Bool) ?? false)
                    }
                    ElecStat(title: "Skew", value: ElecFormat.num(r.num("skew"), 3), unit: "mm",
                             tint: abs(r.num("skew") ?? 0) > pairMaxSkew ? .red : .primary)
                    ElecStat(title: "Coupled", value: ElecFormat.num(r.num("coupled_length"), 2), unit: "mm")
                    ElecStat(title: "Gap mean", value: ElecFormat.num(r.num("gap_mean"), 3), unit: "mm")
                    ElecStat(title: "Longest uncoupled", value: ElecFormat.num(r.num("longest_uncoupled"), 2), unit: "mm")
                }
                ForEach(Array(r.elecObjs("violations").enumerated()), id: \.offset) { _, v in
                    ElecIssueRow(issue: v.merging(["severity": "error"]) { a, _ in a })
                }
                ForEach(Array(((r.arr("violations") as? [String]) ?? []).enumerated()), id: \.offset) { _, v in
                    Label(v, systemImage: "xmark.octagon.fill").foregroundStyle(.red)
                }
            }
            ElecReplyFooter(reply: pair)
        } header: {
            Text("Differential pair")
        } footer: {
            Text("Two straight legs on the selected layer; N is offset by width plus gap.")
        }
    }

    // MARK: Length

    /// The demo bus: four nets on F.Cu, 6 mm apart, of unequal length.
    private var demoNets: [[String: Any]] {
        [("D0", 30.0), ("D1", 25.0), ("D2", 28.0), ("D3", 27.2)].enumerated().map { i, n in
            ["name": n.0, "tracks": [[
                "layer": "F.Cu", "width": 0.15,
                "points": [["x": 0.0, "y": Double(i) * 6], ["x": n.1, "y": Double(i) * 6]],
            ]]]
        }
    }

    private var demoGroup: [String: Any] {
        ["name": "bus", "nets": ["D0", "D1", "D2", "D3"], "target": "longest", "tolerance": ["mm": tolerance]]
    }

    private var lengthSection: some View {
        Section {
            ProNumberField(label: "Tolerance", value: $tolerance, unit: "mm")
            HStack {
                ProRunButton("Report") { await runLength() }
                ProRunButton("Tune short nets") {
                    tune = await ElecReply.run("ecad.length.tune", [
                        "template": template, "nets": demoNets, "group": demoGroup,
                        "meander": ["spacing": 0.3],
                        "tune": [["net": "D1"], ["net": "D2"], ["net": "D3"]],
                    ])
                }
            }
            let group = tune?.obj.obj("after") ?? report?.obj.elecObjs("groups").first
            if let g = group {
                ElecStatGrid {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(tune == nil ? "Before tuning" : "After tuning").font(.caption).foregroundStyle(.secondary)
                        ElecPassBadge(pass: (g["ok"] as? Bool) ?? false, passText: "Matched", failText: "Out of tolerance")
                    }
                    ElecStat(title: "Target", value: ElecFormat.num(g.num("target"), 2), unit: "mm")
                    ElecStat(title: "Spread", value: ElecFormat.num(g.num("spread"), 3), unit: "mm",
                             tint: ((g["ok"] as? Bool) ?? false) ? .primary : .red)
                }
                Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 6) {
                    GridRow {
                        Text("Net"); Text("Length"); Text("Delay"); Text("Deviation"); Text("Status")
                    }
                    .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    ForEach(Array(g.elecObjs("members").enumerated()), id: \.offset) { _, m in
                        GridRow {
                            Text(m.str("name") ?? "").font(.body.monospaced())
                            Text("\(ElecFormat.num(m.num("length"), 2)) mm").monospacedDigit()
                            Text("\(ElecFormat.num(m.num("delay"), 1)) ps").monospacedDigit()
                            Text("\(ElecFormat.num(m.num("deviation"), 2)) mm").monospacedDigit()
                            Image(systemName: m.str("status") == "ok" ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                                .foregroundStyle(m.str("status") == "ok" ? .green : .orange)
                        }
                    }
                }
            }
            if let nets = tune?.obj.elecObjs("nets"), !nets.isEmpty {
                ElecTracksCanvas(nets: nets)
                    .frame(height: 200)
            }
            ElecReplyFooter(reply: tune ?? report)
        } header: {
            Text("Length matching")
        } footer: {
            Text("Demo bus D0 to D3, matched to the longest net.")
        }
    }

    private func runLength() async {
        tune = nil
        report = await ElecReply.run("ecad.length.report", [
            "template": template, "nets": demoNets, "groups": [demoGroup],
        ])
    }
}

// MARK: - Cross-section

/// The stackup drawn as a cross-section. Thin copper gets a minimum height so it stays visible;
/// a trace sits on the highlighted layer.
struct ElecStackupCanvas: View {
    let layers: [[String: Any]]
    let highlight: String

    var body: some View {
        Canvas { ctx, size in
            let labelWidth: CGFloat = min(260, size.width * 0.45)
            let stackWidth = size.width - labelWidth - 12
            let minCopper: CGFloat = 8, minDielectric: CGFloat = 16
            let thick = layers.map { CGFloat($0.num("thickness_mm") ?? 0.1) }
            let total = thick.reduce(0, +)
            let floor = layers.map { $0.str("type") == "copper" ? minCopper : minDielectric }
            let free = max(0, size.height - floor.reduce(0, +))
            var y: CGFloat = 0
            for (i, l) in layers.enumerated() {
                let h = floor[i] + (total > 0 ? free * thick[i] / total : 0)
                let rect = CGRect(x: 0, y: y, width: stackWidth, height: h)
                let isCopper = l.str("type") == "copper"
                let name = l.str("name") ?? ""
                if isCopper {
                    let plane = l.str("role") == "plane"
                    ctx.fill(Path(rect), with: .color(plane ? Color(red: 0.72, green: 0.45, blue: 0.20)
                                                            : Color(red: 0.85, green: 0.55, blue: 0.25)))
                    if name == highlight {
                        let trace = CGRect(x: stackWidth * 0.42, y: y - 4, width: stackWidth * 0.16, height: h + 8)
                        ctx.fill(Path(roundedRect: trace, cornerRadius: 2), with: .color(.accentColor))
                    }
                } else {
                    let core = l.str("kind") == "core"
                    ctx.fill(Path(rect), with: .color(core ? Color(red: 0.42, green: 0.55, blue: 0.36)
                                                          : Color(red: 0.62, green: 0.72, blue: 0.50)))
                }
                ctx.stroke(Path(rect), with: .color(.black.opacity(0.15)), lineWidth: 0.5)

                let thicknessUm = (l.num("thickness_mm") ?? 0) * 1000
                let title = isCopper ? name : (l.str("material") ?? l.str("kind") ?? "")
                var detail = "\(ElecFormat.num(thicknessUm, 1)) µm"
                if let dk = l.num("dk") { detail += "  Dk \(ElecFormat.num(dk, 2))" }
                if let df = l.num("df") { detail += "  Df \(ElecFormat.num(df, 3))" }
                if isCopper, let role = l.str("role") { detail += "  \(role)" }
                let text = Text("\(Text(title).font(.caption.weight(isCopper ? .semibold : .regular)))  \(Text(detail).font(.caption2).foregroundStyle(.secondary))")
                ctx.draw(text, at: CGPoint(x: stackWidth + 12, y: y + h / 2), anchor: .leading)
                y += h
            }
        }
        .accessibilityLabel("Stackup cross-section")
    }
}

/// Tracks of nets (ecad length tune output) drawn to fit, one colour per net.
struct ElecTracksCanvas: View {
    let nets: [[String: Any]]

    var body: some View {
        Canvas { ctx, size in
            var all: [CGPoint] = []
            let polylines: [(String, [CGPoint])] = nets.flatMap { n in
                n.elecObjs("tracks").map { t in
                    let pts = t.elecObjs("points").map { CGPoint(x: $0.num("x") ?? 0, y: $0.num("y") ?? 0) }
                    all += pts
                    return (n.str("name") ?? "", pts)
                }
            }
            guard let minX = all.map(\.x).min(), let maxX = all.map(\.x).max(),
                  let minY = all.map(\.y).min(), let maxY = all.map(\.y).max() else { return }
            let pad: CGFloat = 16, labelW: CGFloat = 36
            let sx = (size.width - 2 * pad - labelW) / max(maxX - minX, 1)
            let sy = (size.height - 2 * pad) / max(maxY - minY, 1)
            let s = min(sx, sy)
            func map(_ p: CGPoint) -> CGPoint {
                CGPoint(x: pad + labelW + (p.x - minX) * s, y: pad + (p.y - minY) * s)
            }
            let palette: [Color] = [.blue, .orange, .green, .purple, .pink, .teal]
            for (i, pl) in polylines.enumerated() {
                guard let first = pl.1.first else { continue }
                var path = Path()
                path.move(to: map(first))
                for p in pl.1.dropFirst() { path.addLine(to: map(p)) }
                ctx.stroke(path, with: .color(palette[i % palette.count]), style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                ctx.draw(Text(pl.0).font(.caption.monospaced()), at: CGPoint(x: pad, y: map(first).y), anchor: .leading)
            }
        }
        .accessibilityLabel("Tuned tracks")
    }
}
