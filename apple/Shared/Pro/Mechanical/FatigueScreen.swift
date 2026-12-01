import Charts
import SwiftUI

/// Fatigue (materials, S-N curve, rainflow, life) and a motion study of a pendulum with its
/// joint loads.
struct FatigueScreen: View {
    enum Page: String, CaseIterable, Identifiable {
        case fatigue, motion
        var id: String { rawValue }
        var title: LocalizedStringKey { self == .fatigue ? "Fatigue" : "Motion" }
    }

    @State private var page: Page = .fatigue

    var body: some View {
        VStack(spacing: 0) {
            Picker("Page", selection: $page) {
                ForEach(Page.allCases) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding([.horizontal, .top])
            switch page {
            case .fatigue: FatiguePage()
            case .motion: MotionPage()
            }
        }
    }
}

// MARK: - Fatigue

private struct FatiguePage: View {
    struct SNPoint: Identifiable {
        let id = UUID()
        let cycles: Double
        let strength: Double
    }

    struct Bin: Identifiable {
        let id = UUID()
        let range: Double
        let count: Double
    }

    @State private var materials: [[String: Any]] = []
    @State private var material = "Al 6061-T6"
    @State private var curve: [String: Any]?
    @State private var points: [SNPoint] = []
    @State private var historyText = "0, 140, -20, 160, -40, 120, 0"
    @State private var rainflow: [String: Any]?
    @State private var life: [String: Any]?
    @State private var call = MechCall()

    private var selected: [String: Any]? { materials.first { $0.str("name") == material } }

    var body: some View {
        Form {
            Section("Material") {
                Picker("Material", selection: $material) {
                    ForEach(Array(materials.enumerated()), id: \.offset) { _, m in
                        Text(m.str("name") ?? "").tag(m.str("name") ?? "")
                    }
                }
                if let m = selected {
                    GMMetricRow {
                        GMMetric(label: "Ultimate", value: GMFormat.n(m.num("su"), 0), unit: "MPa")
                        GMMetric(label: "Yield", value: GMFormat.n(m.num("sy"), 0), unit: "MPa")
                        GMMetric(label: "Fatigue", value: GMFormat.n(m.num("se_prime"), 0), unit: "MPa")
                        GMMetric(label: "Modulus", value: GMFormat.n((m.num("e") ?? 0) / 1000, 0), unit: "GPa")
                    }
                    if let src = m.str("source") { Text(src).font(.caption).foregroundStyle(.secondary) }
                }
            }

            Section("S-N curve") {
                if points.isEmpty {
                    Text("Loading the curve").foregroundStyle(.secondary)
                } else {
                    Chart(points) { p in
                        LineMark(x: .value("Cycles", p.cycles), y: .value("Strength", p.strength))
                            .interpolationMethod(.monotone)
                        PointMark(x: .value("Cycles", p.cycles), y: .value("Strength", p.strength))
                            .symbolSize(20)
                    }
                    .chartXScale(type: .log)
                    .chartXAxis {
                        // Full numbers like 10,000,000 truncate on a phone: show 1e7.
                        AxisMarks(values: Self.decades(points.map(\.cycles))) { v in
                            AxisGridLine()
                            AxisTick()
                            AxisValueLabel {
                                if let c = v.as(Double.self), c > 0 { Text("1e\(Int(log10(c).rounded()))") }
                            }
                        }
                    }
                    .chartXAxisLabel("Cycles")
                    .chartYAxisLabel("Amplitude (MPa)")
                    .frame(height: 220)
                }
                if let c = curve {
                    let hasLimit = GMJSON.bool(c["endurance_limit"]) ?? false
                    LabeledContent("Basquin", value: "S = \(GMFormat.n(c.num("a"), 1)) · N^\(GMFormat.n(c.num("b"), 4))")
                        .monospacedDigit()
                    LabeledContent(hasLimit ? "Endurance limit" : "Strength at \(GMFormat.sig(c.num("n_e"), 2)) cycles",
                                   value: GMFormat.n(c.num("se"), 0) + " MPa")
                }
            }

            Section {
                TextField("Stress history (MPa)", text: $historyText, axis: .vertical)
                    .font(.system(.body, design: .monospaced))
                HStack {
                    ProRunButton("Rainflow") { await runRainflow() }
                    Button("Life") { Task { await runLife() } }
                        .buttonStyle(.bordered)
                }
            } header: {
                Text("Load history")
            } footer: {
                Text("Uniaxial stress in MPa, comma separated. Life repeats the history until failure.")
            }

            if let r = rainflow { rainflowView(r) }
            if let l = life { lifeView(l) }
            GMError(failure: call.failure)
            GMRawJSON(value: call.raw)
        }
        .formStyle(.grouped)
        .task {
            if case .success(let v) = await GMEngine.call("fatigue.materials"), let d = v as? [String: Any] {
                materials = GMJSON.dicts(d["materials"])
                if selected == nil, let first = materials.first?.str("name") { material = first }
            }
            await loadCurve()
        }
        .onChange(of: material) {
            life = nil
            Task { await loadCurve() }
        }
    }

    @ViewBuilder
    private func rainflowView(_ r: [String: Any]) -> some View {
        let bins = GMJSON.dicts(r["histogram"]).map { Bin(range: $0.num("range") ?? 0, count: $0.num("count") ?? 0) }
        Section("Rainflow") {
            GMMetricRow {
                GMMetric(label: "Cycles", value: GMFormat.n(r.num("total_count"), 1))
                GMMetric(label: "Largest range", value: GMFormat.n(bins.map(\.range).max(), 0), unit: "MPa")
            }
            Chart(bins) { b in
                BarMark(x: .value("Range", "\(GMFormat.n(b.range, 0))"), y: .value("Count", b.count))
            }
            .chartXAxisLabel("Range (MPa)")
            .chartYAxisLabel("Cycles")
            .frame(height: 160)
            ForEach(Array(GMJSON.dicts(r["cycles"]).enumerated()), id: \.offset) { _, c in
                HStack {
                    Text("Range \(GMFormat.n(c.num("range"), 1))")
                    Text("mean \(GMFormat.n(c.num("mean"), 1))").foregroundStyle(.secondary)
                    Spacer()
                    Text((c.num("count") ?? 0) < 1 ? "half" : "full").foregroundStyle(.secondary)
                }
                .monospacedDigit()
                .font(.callout)
            }
        }
    }

    @ViewBuilder
    private func lifeView(_ l: [String: Any]) -> some View {
        let sf = l.num("safety_factor")
        Section("Life") {
            GMMetricRow {
                GMMetric(label: "Repeats to failure", value: GMFormat.sig(l.num("repeats_to_failure")))
                GMMetric(label: "Safety factor", value: GMFormat.n(sf, 2), tint: (sf ?? 0) >= 1 ? .green : .red)
                GMMetric(label: "Yield factor", value: GMFormat.n(l.num("yield_safety_factor"), 2))
            }
            LabeledContent("Damage per repeat", value: GMFormat.sig(l.num("damage_per_repeat")))
            LabeledContent("Target repeats", value: GMFormat.sig(l.num("target_repeats")))
            LabeledContent("Peak stress", value: GMFormat.n(l.num("max_stress"), 1) + " MPa")
            ForEach(GMJSON.strings(l["warnings"]), id: \.self) { Text($0).font(.caption).foregroundStyle(.orange) }
        }
    }

    private func loadCurve() async {
        let r = await call.run("fatigue.sn_curve", ["material": material, "amplitudes": [100]])
        curve = r?.obj("curve")
        points = GMJSON.dicts(r?["points"]).map { SNPoint(cycles: $0.num("cycles") ?? 1, strength: $0.num("strength") ?? 0) }
    }

    private func runRainflow() async {
        rainflow = await call.run("fatigue.rainflow", ["history": GMJSON.parseList(historyText)])
    }

    private func runLife() async {
        life = await call.run("fatigue.life", ["material": material,
                                               "history": ["kind": "uniaxial", "s": GMJSON.parseList(historyText)]])
    }

    /// Powers of ten spanning the cycle range, for the log axis marks.
    static func decades(_ cycles: [Double]) -> [Double] {
        let positive = cycles.filter { $0 > 0 }
        guard let lo = positive.min(), let hi = positive.max() else { return [] }
        let a = Int(log10(lo).rounded(.down)), b = Int(log10(hi).rounded(.up))
        return (a...max(a, b)).map { pow(10, Double($0)) }
    }
}

// MARK: - Motion

private struct MotionPage: View {
    enum Plot: String, CaseIterable, Identifiable {
        case angle, position
        var id: String { rawValue }
        var title: LocalizedStringKey { self == .angle ? "Angle" : "Position" }
    }

    struct Sample: Identifiable {
        let id: Int
        let t: Double
        let value: Double
        let series: String
    }

    @State private var length = 1.0
    @State private var startAngle = 30.0
    @State private var mass = 1.0
    @State private var duration = 2.0
    @State private var plot: Plot = .angle
    @State private var motion: [Sample] = []
    @State private var loads: [Sample] = []
    @State private var peakForce: Double?
    @State private var period: Double?
    @State private var energyDrift: Double?
    @State private var steps = 0
    @State private var call = MechCall()

    var body: some View {
        Form {
            Section {
                ProNumberField(label: "Length", value: $length, unit: "m")
                ProNumberField(label: "Release angle", value: $startAngle, unit: "°")
                ProNumberField(label: "Bob mass", value: $mass, unit: "kg")
                ProNumberField(label: "Duration", value: $duration, unit: "s")
                ProRunButton("Simulate") { await run() }
            } header: {
                Text("Pendulum")
            } footer: {
                Text("A point mass on a revolute pivot under gravity, released at rest.")
            }

            if !motion.isEmpty {
                Section {
                    GMMetricRow {
                        GMMetric(label: "Period", value: GMFormat.n(period, 3), unit: "s")
                        GMMetric(label: "Peak pivot load", value: GMFormat.n(peakForce, 2), unit: "N")
                        GMMetric(label: "Energy drift", value: GMFormat.pct(energyDrift, 3))
                        GMMetric(label: "Steps", value: "\(steps)")
                    }
                    Picker("Plot", selection: $plot) {
                        ForEach(Plot.allCases) { Text($0.title).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    Chart(motion.filter { plot == .angle ? $0.series == "angle" : $0.series != "angle" }) { s in
                        LineMark(x: .value("Time", s.t), y: .value(plot == .angle ? "Angle" : "Position", s.value))
                            .foregroundStyle(by: .value("Series", s.series))
                    }
                    .chartXAxisLabel("Time (s)")
                    .chartYAxisLabel(plot == .angle ? "Angle (°)" : "Position (m)")
                    .frame(height: 220)
                } header: {
                    Text("Motion")
                }

                Section("Joint loads at the pivot") {
                    Chart(loads) { s in
                        LineMark(x: .value("Time", s.t), y: .value("Force", s.value))
                            .foregroundStyle(by: .value("Component", s.series))
                    }
                    .chartXAxisLabel("Time (s)")
                    .chartYAxisLabel("Force (N)")
                    .frame(height: 220)
                }
            }

            GMError(failure: call.failure)
            GMRawJSON(value: call.raw)
        }
        .formStyle(.grouped)
    }

    private func run() async {
        let th = startAngle * .pi / 180
        let l = max(length, 0.01)
        let pendulum: [String: Any] = [
            "gravity": [0, -9.81, 0],
            "bodies": [["name": "bob", "mass": max(mass, 1e-3), "inertia": [1e-4, 1e-4, 1e-4],
                        "position": [l * sin(th), -l * cos(th), 0]]],
            "joints": [["name": "pivot", "type": "revolute", "body_a": "ground", "body_b": "bob",
                        "point": [0, 0, 0], "axis": [0, 0, 1]]],
        ]
        let t = min(max(duration, 0.05), 20)
        let dt = t / 1000 < 0.002 ? 0.002 : t / 1000
        guard let r = await call.run("fatigue.motion.simulate", ["mechanism": pendulum, "options": ["t_end": t, "dt": dt]]) else { return }
        let times = GMJSON.doubles(r["t"])
        steps = Int(r.num("steps") ?? 0)
        let bob = GMJSON.dicts(r["bodies"]).first ?? [:]
        let pos = GMJSON.matrix(bob["position"])
        var m: [Sample] = []
        var angles: [Double] = []
        for (i, (time, p)) in zip(times, pos).enumerated() where p.count >= 2 {
            let a = atan2(p[0], -p[1]) * 180 / .pi
            angles.append(a)
            m.append(Sample(id: 3 * i, t: time, value: a, series: "angle"))
            m.append(Sample(id: 3 * i + 1, t: time, value: p[0], series: "x"))
            m.append(Sample(id: 3 * i + 2, t: time, value: p[1], series: "y"))
        }
        motion = m
        period = Self.period(times, angles)
        let energy = GMJSON.doubles(r["energy"])
        if let e0 = energy.first, let e1 = energy.last, e0 != 0 { energyDrift = (e1 - e0) / abs(e0) * 100 } else { energyDrift = nil }

        let joint = GMJSON.dicts(r["joints"]).first { $0.str("name") == "pivot" } ?? [:]
        let force = GMJSON.matrix(joint["force"])
        var f: [Sample] = []
        var peak = 0.0
        for (i, (time, v)) in zip(times, force).enumerated() where v.count >= 2 {
            let mag = (v[0] * v[0] + v[1] * v[1] + (v.count > 2 ? v[2] * v[2] : 0)).squareRoot()
            peak = max(peak, mag)
            f.append(Sample(id: 3 * i, t: time, value: v[0], series: "Fx"))
            f.append(Sample(id: 3 * i + 1, t: time, value: v[1], series: "Fy"))
            f.append(Sample(id: 3 * i + 2, t: time, value: mag, series: "|F|"))
        }
        loads = f
        peakForce = f.isEmpty ? nil : peak
    }

    /// Period from the zero crossings of the angle (two per period).
    private static func period(_ t: [Double], _ a: [Double]) -> Double? {
        let n = min(t.count, a.count)
        guard n >= 2 else { return nil }
        var crossings: [Double] = []
        for i in 1..<n where (a[i - 1] < 0) != (a[i] < 0) && a[i - 1] != a[i] {
            let f = a[i - 1] / (a[i - 1] - a[i])
            crossings.append(t[i - 1] + f * (t[i] - t[i - 1]))
        }
        guard let first = crossings.first, let last = crossings.last, crossings.count >= 2 else { return nil }
        return 2 * (last - first) / Double(crossings.count - 1)
    }
}
