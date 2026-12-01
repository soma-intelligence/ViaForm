import Charts
import SwiftUI

/// Signal and power integrity (sipi.*): line loss, TDR, eye diagram, PDN impedance, decap
/// selection and DC drop.
struct ElecSIPIScreen: View {
    enum Tab: String, CaseIterable, Identifiable {
        case loss, tdr, eye, pdn, decap, dcdrop
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .loss: "Loss"
            case .tdr: "TDR"
            case .eye: "Eye"
            case .pdn: "PDN"
            case .decap: "Decaps"
            case .dcdrop: "DC drop"
            }
        }
    }

    @State private var tab: Tab = .loss

    var body: some View {
        VStack(spacing: 0) {
            Picker("View", selection: $tab) {
                ForEach(Tab.allCases) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal)
            .padding(.vertical, 8)
            Group {
                switch tab {
                case .loss: ElecLossTab()
                case .tdr: ElecTDRTab()
                case .eye: ElecEyeTab()
                case .pdn: ElecPDNTab()
                case .decap: ElecDecapTab()
                case .dcdrop: ElecDCDropTab()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

// MARK: - Line loss

private struct ElecLossTab: View {
    @State private var lengthMM = 100.0
    @State private var z0 = 50.0
    @State private var df = 0.02
    @State private var rdc = 3.4
    @State private var rac = 20.0
    @State private var fStopGHz = 20.0
    @State private var reply: ElecReply?

    var body: some View {
        Form {
            Section("Line") {
                ProNumberField(label: "Length", value: $lengthMM, unit: "mm")
                ProNumberField(label: "Z0", value: $z0, unit: "Ω")
                ProNumberField(label: "Df", value: $df)
                ProNumberField(label: "R DC", value: $rdc, unit: "Ω/m")
                ProNumberField(label: "R AC at 1 GHz", value: $rac, unit: "Ω/m")
                ProNumberField(label: "Stop frequency", value: $fStopGHz, unit: "GHz")
                ProRunButton("Sweep") { await run() }
            }
            if let r = reply?.obj, reply?.ok == true {
                let f = r.obj("sparams")?.elecNums("freqs") ?? []
                let s21 = r.elecNums("s21_db"), s11 = r.elecNums("s11_db")
                Section("Insertion and return loss") {
                    ElecStatGrid {
                        ElecStat(title: "IL at \(ElecFormat.siText(f.last, "Hz"))", value: ElecFormat.num(s21.last, 2), unit: "dB", tint: .accentColor)
                        ElecStat(title: "Worst RL", value: ElecFormat.num(s11.max(), 1), unit: "dB")
                        ElecStat(title: "Delay", value: ElecFormat.num((r.num("delay") ?? 0) * 1e12, 0), unit: "ps")
                    }
                    let pts = zip(f, s21).enumerated().map { ElecPoint(index: $0, x: $1.0 / 1e9, y: $1.1, series: "S21") }
                        + zip(f, s11).enumerated().map { ElecPoint(index: $0, x: $1.0 / 1e9, y: $1.1, series: "S11") }
                    Chart(pts) {
                        LineMark(x: .value("GHz", $0.x), y: .value("dB", $0.y))
                            .foregroundStyle(by: .value("Term", $0.series))
                            .interpolationMethod(.monotone)
                    }
                    .chartXAxisLabel("Frequency (GHz)")
                    .chartYAxisLabel("dB")
                    .chartForegroundStyleScale(["S21": Color.accentColor, "S11": Color.orange])
                    .frame(height: 260)
                }
            }
            Section { ElecReplyFooter(reply: reply) }
        }
        .formStyle(.grouped)
        .task { if reply == nil { await run() } }
    }

    private func run() async {
        reply = await ElecReply.run("sipi.line", [
            "line": ["conductor": ["r_dc": rdc, "r_ac_1ghz": rac], "delay_per_m": 6.7e-9,
                     "dielectric": ["df": df], "length": lengthMM / 1000, "z0": z0],
            "sweep": ["f_start": 1e7, "f_stop": fStopGHz * 1e9, "points": 81],
        ])
    }
}

// MARK: - TDR

private struct ElecTDRTab: View {
    @State private var segments: [(z0: Double, mm: Double)] = [(50, 50), (75, 30), (50, 50)]
    @State private var termination = 50.0
    @State private var reply: ElecReply?

    var body: some View {
        Form {
            Section("Chain") {
                ForEach(segments.indices, id: \.self) { i in
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Line \(i + 1)").font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                        ProNumberField(label: "Z0", value: $segments[i].z0, unit: "Ω")
                        ProNumberField(label: "Length", value: $segments[i].mm, unit: "mm")
                    }
                }
                HStack {
                    Button("Add line", systemImage: "plus") { segments.append((50, 20)) }
                    Button("Remove", systemImage: "minus") { if segments.count > 1 { segments.removeLast() } }
                        .disabled(segments.count <= 1)
                }
                .buttonStyle(.borderless)
                ProNumberField(label: "Termination", value: $termination, unit: "Ω")
                ProRunButton("Run TDR") { await run() }
            }
            if let r = reply?.obj, reply?.ok == true {
                let z = r.elecNums("impedance"), dt = r.num("dt") ?? 1e-12
                let pts = elecDecimate(Array(z.enumerated()), limit: 700).map {
                    ElecPoint(index: $0.offset, x: Double($0.offset) * dt * 1e9, y: $0.element)
                }
                Section("Impedance profile") {
                    ElecStatGrid {
                        ElecStat(title: "Min Z", value: ElecFormat.num(z.min(), 1), unit: "Ω")
                        ElecStat(title: "Max Z", value: ElecFormat.num(z.max(), 1), unit: "Ω", tint: .accentColor)
                        ElecStat(title: "Window", value: ElecFormat.num(Double(z.count) * dt * 1e9, 2), unit: "ns")
                    }
                    Chart(pts) {
                        LineMark(x: .value("ns", $0.x), y: .value("Ω", $0.y))
                            .foregroundStyle(Color.accentColor)
                    }
                    .chartXAxisLabel("Round-trip time (ns)")
                    .chartYAxisLabel("Impedance (Ω)")
                    .chartYScale(domain: .automatic(includesZero: false))
                    .frame(height: 260)
                }
            }
            Section { ElecReplyFooter(reply: reply) }
        }
        .formStyle(.grouped)
        .task { if reply == nil { await run() } }
    }

    private func run() async {
        reply = await ElecReply.run("sipi.tdr", [
            "lines": segments.map { ["delay_per_m": 6.7e-9, "length": $0.mm / 1000, "z0": $0.z0] },
            "termination": ["r": termination],
        ])
    }
}

// MARK: - Eye

private struct ElecEyeTab: View {
    @State private var gbps = 10.0
    @State private var lengthMM = 100.0
    @State private var df = 0.02
    @State private var traces = 40.0
    @State private var reply: ElecReply?

    var body: some View {
        Form {
            Section("Channel") {
                ProNumberField(label: "Bit rate", value: $gbps, unit: "Gb/s")
                ProNumberField(label: "Line length", value: $lengthMM, unit: "mm")
                ProNumberField(label: "Df", value: $df)
                ProNumberField(label: "Traces", value: $traces)
                ProRunButton("Run eye") { await run() }
            }
            if let r = reply?.obj, reply?.ok == true {
                Section("Eye") {
                    ElecStatGrid {
                        ElecStat(title: "Height", value: ElecFormat.num((r.num("height") ?? 0) * 1000, 0), unit: "mV", tint: .accentColor)
                        ElecStat(title: "Width", value: ElecFormat.num(r.num("width_ui"), 3), unit: "UI", tint: .accentColor)
                        ElecStat(title: "DJ pp", value: ElecFormat.num((r.num("dj_pp") ?? 0) * 1e12, 2), unit: "ps")
                        ElecStat(title: "UI", value: ElecFormat.num((r.num("ui") ?? 0) * 1e12, 1), unit: "ps")
                    }
                    ElecEyeCanvas(traces: (r["traces"] as? [[Any]] ?? []).map { $0.compactMap { ($0 as? NSNumber)?.doubleValue } },
                                  threshold: r.num("threshold"), levelOne: r.num("level_one"), levelZero: r.num("level_zero"))
                        .frame(height: 280)
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                }
            }
            Section { ElecReplyFooter(reply: reply) }
        }
        .formStyle(.grouped)
        .task { if reply == nil { await run() } }
    }

    private func run() async {
        reply = await ElecReply.run("sipi.eye", [
            "bit_rate": gbps * 1e9,
            "channel": ["linear": ["blocks": [["line": [
                "conductor": ["r_ac_1ghz": 20, "r_dc": 3.4], "delay_per_m": 6.7e-9,
                "dielectric": ["df": df], "length": lengthMM / 1000, "z0": 50,
            ]]], "load_r": 50, "rs": 50]],
            "max_traces": Int(max(1, traces)),
        ])
    }
}

/// Eye traces overlaid on two unit intervals, with the threshold and both levels.
struct ElecEyeCanvas: View {
    let traces: [[Double]]
    let threshold: Double?
    let levelOne: Double?
    let levelZero: Double?

    var body: some View {
        Canvas { ctx, size in
            ctx.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.black.opacity(0.85)))
            let all = traces.flatMap { $0 }
            guard let lo = all.min(), let hi = all.max(), hi > lo else { return }
            let span = hi - lo, pad = span * 0.1
            func y(_ v: Double) -> CGFloat { size.height * (1 - CGFloat((v - lo + pad) / (span + 2 * pad))) }
            // grid: UI boundaries and centre
            for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
                var p = Path()
                p.move(to: CGPoint(x: size.width * f, y: 0))
                p.addLine(to: CGPoint(x: size.width * f, y: size.height))
                ctx.stroke(p, with: .color(.white.opacity(f == 0.5 ? 0.25 : 0.1)), lineWidth: 1)
            }
            for (v, color) in [(levelOne, Color.green), (levelZero, Color.green), (threshold, Color.yellow)] {
                guard let v else { continue }
                var p = Path()
                p.move(to: CGPoint(x: 0, y: y(v)))
                p.addLine(to: CGPoint(x: size.width, y: y(v)))
                ctx.stroke(p, with: .color(color.opacity(0.5)), style: StrokeStyle(lineWidth: 1, dash: [4, 4]))
            }
            for t in traces where t.count > 1 {
                var p = Path()
                for (i, v) in t.enumerated() {
                    let pt = CGPoint(x: size.width * CGFloat(i) / CGFloat(t.count - 1), y: y(v))
                    if i == 0 { p.move(to: pt) } else { p.addLine(to: pt) }
                }
                ctx.stroke(p, with: .color(Color.cyan.opacity(0.35)), lineWidth: 1.2)
            }
            ctx.draw(Text("2 UI").font(.caption2).foregroundStyle(.white.opacity(0.6)),
                     at: CGPoint(x: size.width - 6, y: size.height - 6), anchor: .bottomTrailing)
        }
        .accessibilityLabel("Eye diagram")
    }
}

// MARK: - PDN impedance

private struct ElecPDNTab: View {
    @State private var voltage = 1.0
    @State private var ripplePct = 3.0
    @State private var iStep = 2.0
    @State private var capCount = 10.0
    @State private var planeAreaCm2 = 40.0
    @State private var separationUm = 100.0
    @State private var target: ElecReply?
    @State private var reply: ElecReply?

    var body: some View {
        Form {
            Section("Target") {
                ProNumberField(label: "Rail", value: $voltage, unit: "V")
                ProNumberField(label: "Ripple", value: $ripplePct, unit: "%")
                ProNumberField(label: "Current step", value: $iStep, unit: "A")
            }
            Section("Network") {
                ProNumberField(label: "100 nF 0402 count", value: $capCount)
                ProNumberField(label: "Plane area", value: $planeAreaCm2, unit: "cm²")
                ProNumberField(label: "Plane separation", value: $separationUm, unit: "µm")
                ProRunButton("Compute") { await run() }
            }
            if let r = reply?.obj, reply?.ok == true {
                let zt = r.num("target") ?? target?.obj.num("target") ?? 0
                Section("Impedance") {
                    ElecStatGrid {
                        ElecStat(title: "Target", value: ElecFormat.num(zt * 1000, 1), unit: "mΩ", tint: .accentColor)
                        ElecStat(title: "Max Z", value: ElecFormat.si(r.num("max_z"), "Ω").0, unit: ElecFormat.si(r.num("max_z"), "Ω").1,
                                 tint: ((r["pass"] as? Bool) ?? false) ? .primary : .red)
                        ElecStat(title: "At", value: ElecFormat.si(r.num("max_z_freq"), "Hz").0, unit: ElecFormat.si(r.num("max_z_freq"), "Hz").1)
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Result").font(.caption).foregroundStyle(.secondary)
                            ElecPassBadge(pass: (r["pass"] as? Bool) ?? false)
                        }
                    }
                    ElecImpedanceChart(freqs: r.elecNums("freqs"), z: r.elecNums("z"), target: zt)
                    ForEach(Array(r.elecObjs("capacitor_srf").enumerated()), id: \.offset) { _, c in
                        LabeledContent("SRF \(c.str("name") ?? "")", value: ElecFormat.siText(c.num("srf"), "Hz"))
                    }
                    LabeledContent("Plane capacitance", value: ElecFormat.siText(r.num("plane_capacitance"), "F"))
                }
            }
            Section {
                ElecReplyFooter(reply: target, title: "Raw JSON (target)")
                ElecReplyFooter(reply: reply)
            }
        }
        .formStyle(.grouped)
        .task { if reply == nil { await run() } }
    }

    private func run() async {
        target = await ElecReply.run("sipi.pi.target", ["voltage": voltage, "ripple": ripplePct / 100, "i_step": iStep])
        let zt = target?.obj.num("target") ?? 0.03
        reply = await ElecReply.run("sipi.pi.impedance", [
            "pdn": [
                "caps": [["c": 1e-7, "count": Int(max(0, capCount)), "esl": 4e-10, "esr": 0.02, "mount_l": 6e-10, "name": "100n 0402"]],
                "plane": ["area": planeAreaCm2 * 1e-4, "er": 4.2, "separation": separationUm * 1e-6],
                "vrm": ["l": 2e-8, "r": 0.002],
            ],
            "target": zt,
        ])
    }
}

/// |Z| against frequency on log-log axes, with the target as a rule.
struct ElecImpedanceChart: View {
    let freqs: [Double]
    let z: [Double]
    let target: Double

    var body: some View {
        let pts = zip(freqs, z).enumerated().compactMap { i, p in
            p.0 > 0 && p.1 > 0 ? ElecPoint(index: i, x: p.0, y: p.1) : nil
        }
        Chart {
            ForEach(pts) { p in
                LineMark(x: .value("Hz", p.x), y: .value("Ω", p.y))
                    .foregroundStyle(Color.accentColor)
            }
            if target > 0 {
                RuleMark(y: .value("Target", target))
                    .foregroundStyle(.red)
                    .lineStyle(StrokeStyle(lineWidth: 1, dash: [5, 4]))
                    .annotation(position: .top, alignment: .leading) {
                        Text("Target").font(.caption2).foregroundStyle(.red)
                    }
            }
        }
        .chartXScale(type: .log)
        .chartYScale(type: .log)
        .chartXAxis {
            AxisMarks(values: .automatic(desiredCount: 6)) { v in
                AxisGridLine()
                AxisValueLabel { if let d = v.as(Double.self) { Text(ElecFormat.siText(d, "Hz", digits: 2)) } }
            }
        }
        .chartYAxis {
            AxisMarks(values: .automatic(desiredCount: 5)) { v in
                AxisGridLine()
                AxisValueLabel { if let d = v.as(Double.self) { Text(ElecFormat.siText(d, "Ω", digits: 2)) } }
            }
        }
        .frame(height: 260)
    }
}

// MARK: - Decap selection

private struct ElecDecapTab: View {
    @State private var targetMilli = 30.0
    @State private var fLoKHz = 10.0
    @State private var fHiMHz = 100.0
    @State private var reply: ElecReply?

    private let library: [[String: Any]] = [
        ["c": 1e-5, "esl": 8e-10, "esr": 0.005, "mount_l": 5e-10, "name": "10u 0805"],
        ["c": 1e-6, "esl": 4e-10, "esr": 0.01, "mount_l": 5e-10, "name": "1u 0402"],
        ["c": 1e-7, "esl": 2.5e-10, "esr": 0.03, "mount_l": 4e-10, "name": "100n 0201"],
    ]

    var body: some View {
        Form {
            Section("Band and target") {
                ProNumberField(label: "Target", value: $targetMilli, unit: "mΩ")
                ProNumberField(label: "From", value: $fLoKHz, unit: "kHz")
                ProNumberField(label: "To", value: $fHiMHz, unit: "MHz")
                ProRunButton("Select decaps") { await run() }
            }
            Section("Library") {
                ForEach(Array(library.enumerated()), id: \.offset) { _, c in
                    LabeledContent(c.str("name") ?? "") {
                        Text("ESR \(ElecFormat.siText(c.num("esr"), "Ω"))  ESL \(ElecFormat.siText(c.num("esl"), "H"))")
                            .font(.caption).monospacedDigit()
                    }
                }
            }
            if let r = reply?.obj, reply?.ok == true {
                Section("Selection") {
                    ElecStatGrid {
                        ElecStat(title: "Parts", value: "\(Int(r.num("total_parts") ?? 0))", tint: .accentColor)
                        ElecStat(title: "Worst ratio", value: ElecFormat.num(r.num("worst_ratio"), 2), unit: "x",
                                 tint: ((r["pass"] as? Bool) ?? false) ? .primary : .red)
                        ElecStat(title: "At", value: ElecFormat.si(r.num("worst_freq"), "Hz").0, unit: ElecFormat.si(r.num("worst_freq"), "Hz").1)
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Result").font(.caption).foregroundStyle(.secondary)
                            ElecPassBadge(pass: (r["pass"] as? Bool) ?? false)
                        }
                    }
                    ForEach(Array(r.elecObjs("added").enumerated()), id: \.offset) { _, c in
                        LabeledContent(c.str("name") ?? "") {
                            Text("x \(Int(c.num("count") ?? 0))").font(.title3.weight(.semibold)).monospacedDigit()
                        }
                    }
                    ElecImpedanceChart(freqs: r.elecNums("freqs"), z: r.elecNums("z"), target: r.num("target") ?? 0)
                }
            }
            Section { ElecReplyFooter(reply: reply) }
        }
        .formStyle(.grouped)
        .task { if reply == nil { await run() } }
    }

    private func run() async {
        reply = await ElecReply.run("sipi.pi.decap_select", [
            "base": ["vrm": ["l": 2e-8, "r": 0.002]],
            "f_lo": fLoKHz * 1e3, "f_hi": fHiMHz * 1e6,
            "library": library, "points": 120, "target": targetMilli / 1000,
        ])
    }
}

// MARK: - DC drop

private struct ElecDCDropTab: View {
    @State private var loadA = 3.0
    @State private var sheetMilli = 0.5
    @State private var void = true
    @State private var reply: ElecReply?
    private let nx = 40, ny = 20

    var body: some View {
        Form {
            Section("Plane") {
                ProNumberField(label: "Load current", value: $loadA, unit: "A")
                ProNumberField(label: "Sheet resistance", value: $sheetMilli, unit: "mΩ/sq")
                Toggle("Slot in the plane", isOn: $void)
                ProRunButton("Solve") { await run() }
            }
            if let r = reply?.obj, reply?.ok == true {
                Section("Voltage map") {
                    ElecStatGrid {
                        ElecStat(title: "Worst drop", value: ElecFormat.num((r.num("max_drop") ?? 0) * 1000, 2), unit: "mV", tint: .accentColor)
                        ElecStat(title: "Max current density", value: ElecFormat.num(r.num("max_current_density"), 0), unit: "A/m")
                        ElecStat(title: "Iterations", value: "\(Int(r.num("iterations") ?? 0))")
                    }
                    // Void cells come back as null: keep them as NaN so the grid stays nx * ny.
                    let volts = (r["voltage"] as? [Any])?.map { ($0 as? NSNumber)?.doubleValue ?? .nan } ?? []
                    let finite = volts.filter(\.isFinite)
                    ElecHeatmapCanvas(values: volts, nx: nx, ny: ny,
                                      sources: [(0, ny / 2)], loads: [(nx - 1, ny / 2)],
                                      voids: void ? [voidRect] : [])
                        .aspectRatio(CGFloat(nx) / CGFloat(ny), contentMode: .fit)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    HStack {
                        Text(ElecFormat.num(finite.min(), 4) + " V")
                        LinearGradient(colors: ElecHeatmapCanvas.ramp, startPoint: .leading, endPoint: .trailing)
                            .frame(height: 8).clipShape(Capsule())
                        Text(ElecFormat.num(finite.max(), 4) + " V")
                    }
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                }
            }
            Section { ElecReplyFooter(reply: reply) }
        }
        .formStyle(.grouped)
        .task { if reply == nil { await run() } }
    }

    private var voidRect: (Int, Int, Int, Int) { (nx / 2 - 1, nx / 2, 0, ny * 6 / 10) }

    private func run() async {
        var p: [String: Any] = [
            "dx": 0.001, "dy": 0.001, "nx": nx, "ny": ny, "sheet_r": sheetMilli / 1000,
            "loads": [["i": loadA, "x": nx - 1, "y": ny / 2]],
            "sources": [["v": 1.0, "x": 0, "y": ny / 2]],
        ]
        let v = voidRect
        p["voids"] = void ? [["x0": v.0, "x1": v.1, "y0": v.2, "y1": v.3]] : []
        reply = await ElecReply.run("sipi.pi.dc_drop", p)
    }
}

/// A row-major voltage grid (index y * nx + x) drawn as a heatmap, with sources, loads and voids.
struct ElecHeatmapCanvas: View {
    let values: [Double]
    let nx: Int
    let ny: Int
    var sources: [(Int, Int)] = []
    var loads: [(Int, Int)] = []
    var voids: [(Int, Int, Int, Int)] = []

    static let ramp: [Color] = [.indigo, .blue, .teal, .green, .yellow, .orange, .red].reversed()

    var body: some View {
        Canvas { ctx, size in
            let finite = values.filter(\.isFinite)
            guard values.count >= nx * ny, let lo = finite.min(), let hi = finite.max() else { return }
            let cw = size.width / CGFloat(nx), ch = size.height / CGFloat(ny)
            func inVoid(_ x: Int, _ y: Int) -> Bool {
                voids.contains { x >= $0.0 && x <= $0.1 && y >= $0.2 && y <= $0.3 }
            }
            for y in 0..<ny {
                for x in 0..<nx {
                    let rect = CGRect(x: CGFloat(x) * cw, y: CGFloat(y) * ch, width: cw + 0.5, height: ch + 0.5)
                    if inVoid(x, y) || !values[y * nx + x].isFinite {
                        ctx.fill(Path(rect), with: .color(Color.gray.opacity(0.35)))
                        continue
                    }
                    let t = hi > lo ? (values[y * nx + x] - lo) / (hi - lo) : 1
                    ctx.fill(Path(rect), with: .color(Self.color(t)))
                }
            }
            for (x, y) in sources {
                let c = CGPoint(x: (CGFloat(x) + 0.5) * cw, y: (CGFloat(y) + 0.5) * ch)
                ctx.fill(Path(ellipseIn: CGRect(x: c.x - 6, y: c.y - 6, width: 12, height: 12)), with: .color(.white))
                ctx.draw(Text("VRM").font(.caption2.weight(.bold)), at: CGPoint(x: c.x + 8, y: c.y), anchor: .leading)
            }
            for (x, y) in loads {
                let c = CGPoint(x: (CGFloat(x) + 0.5) * cw, y: (CGFloat(y) + 0.5) * ch)
                ctx.stroke(Path(ellipseIn: CGRect(x: c.x - 6, y: c.y - 6, width: 12, height: 12)), with: .color(.white), lineWidth: 2)
                ctx.draw(Text("Load").font(.caption2.weight(.bold)), at: CGPoint(x: c.x - 8, y: c.y), anchor: .trailing)
            }
        }
        .accessibilityLabel("DC drop heatmap")
    }

    /// t = 0 for the lowest voltage (red), 1 for the highest (indigo).
    static func color(_ t: Double) -> Color {
        let stops = ramp.count - 1
        let x = max(0, min(1, t)) * Double(stops)
        let i = min(stops - 1, Int(x))
        return Color.mix(ramp[i], ramp[i + 1], by: x - Double(i))
    }
}

private extension Color {
    static func mix(_ a: Color, _ b: Color, by f: Double) -> Color {
        a.mix(with: b, by: f)
    }
}
