import Charts
import SwiftUI

/// SPICE: a netlist editor, run, and the Bode plot (magnitude and phase) of an AC analysis, or
/// the waveforms of any other analysis (spice.run).
struct ElecSpiceScreen: View {
    private static let examples: [(String, String)] = [
        ("RC low pass", "rc low pass\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 10 10 100k\n.end\n"),
        ("RLC band pass", "rlc band pass\nV1 in 0 AC 1\nR1 in out 50\nL1 out 0 10u\nC1 out 0 100n\n.ac dec 20 1k 10meg\n.end\n"),
        ("RC step (transient)", "rc step\nV1 in 0 PULSE(0 1 0 1n 1n 5m 10m)\nR1 in out 1k\nC1 out 0 1u\n.tran 10u 5m\n.end\n"),
    ]

    @State private var netlist = examples[0].1
    @State private var reply: ElecReply?
    @State private var trace = "v(out)"

    private var datasets: [[String: Any]] { reply?.obj.elecObjs("datasets") ?? [] }

    var body: some View {
        Form {
            Section {
                TextEditor(text: $netlist)
                    .font(.system(.callout, design: .monospaced))
                    .frame(minHeight: 160)
                    .scrollContentBackground(.hidden)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                HStack {
                    Menu("Examples") {
                        ForEach(Self.examples, id: \.0) { ex in
                            Button(ex.0) { netlist = ex.1; Task { await run() } }
                        }
                    }
                    .fixedSize()
                    Spacer()
                    ProRunButton("Run") { await run() }
                        .keyboardShortcut(.return, modifiers: .command)
                }
            } header: {
                Text("Netlist")
            }

            if let failure = reply?.failure {
                Section {
                    Label(failure.message.isEmpty ? failure.code : failure.message, systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(.red)
                        .textSelection(.enabled)
                }
            }

            ForEach(Array(datasets.enumerated()), id: \.offset) { _, ds in
                if ds.str("analysis") == "ac" {
                    bode(ds)
                } else {
                    waveforms(ds)
                }
            }

            if let r = reply?.obj, let op = r.obj("op"), let nodes = op["nodes"] as? [String: Any], !nodes.isEmpty {
                Section("Operating point") {
                    ForEach(nodes.keys.sorted(), id: \.self) { k in
                        LabeledContent(k) {
                            Text(ElecFormat.siText(nodes.num(k), "V")).monospacedDigit()
                        }
                    }
                    if let cur = op["currents"] as? [String: Any] {
                        ForEach(cur.keys.sorted(), id: \.self) { k in
                            LabeledContent(k) {
                                Text(ElecFormat.siText(cur.num(k), "A")).monospacedDigit()
                            }
                        }
                    }
                }
            }
            if let r = reply?.obj, !r.elecObjs("measures").isEmpty {
                Section("Measures") {
                    ForEach(Array(r.elecObjs("measures").enumerated()), id: \.offset) { _, m in
                        LabeledContent(m.str("name") ?? "", value: ElecFormat.num(m.num("value"), 4))
                    }
                }
            }
            if let warnings = reply?.obj.arr("warnings") as? [String], !warnings.isEmpty {
                Section("Warnings") {
                    ForEach(warnings, id: \.self) { Label($0, systemImage: "exclamationmark.triangle").foregroundStyle(.orange) }
                }
            }
            Section { ElecReplyFooter(reply: reply.map { ElecReply(value: $0.value, failure: nil) }) }
        }
        .formStyle(.grouped)
        .task { if reply == nil { await run() } }
    }

    private func run() async {
        reply = await ElecReply.run("spice.run", ["netlist": netlist])
        let names = datasets.first?.elecObjs("traces").compactMap { $0.str("name") } ?? []
        if !names.contains(trace) {
            trace = names.first { $0.hasPrefix("v(") && $0 != "v(in)" } ?? names.first ?? trace
        }
    }

    // MARK: Bode

    private struct BodeSample: Identifiable {
        let id: Int
        let f: Double
        let db: Double
        let phase: Double
    }

    private func bodeSamples(_ ds: [String: Any]) -> [BodeSample] {
        let x = ds.elecNums("x")
        guard let t = ds.elecObjs("traces").first(where: { $0.str("name") == trace }) else { return [] }
        let re = t.elecNums("values"), im = t.elecNums("imag")
        return x.indices.compactMap { i in
            guard i < re.count, x[i] > 0 else { return nil }
            let imv = i < im.count ? im[i] : 0
            let mag = (re[i] * re[i] + imv * imv).squareRoot()
            return BodeSample(id: i, f: x[i], db: 20 * log10(max(mag, 1e-30)), phase: atan2(imv, re[i]) * 180 / .pi)
        }
    }

    /// First crossing of `level` after the peak, interpolated on log frequency between the two
    /// samples that bracket it (the sweep grid alone snaps an RC corner of 159 Hz to 200 Hz).
    private static func corner(_ s: [BodeSample], below level: Double, after peakF: Double) -> BodeSample? {
        guard let i = s.firstIndex(where: { $0.db <= level && $0.f > peakF }) else { return nil }
        guard i > 0, s[i - 1].db > level, s[i - 1].f > 0, s[i].f > 0 else { return s[i] }
        let a = s[i - 1], b = s[i]
        let t = (a.db - level) / (a.db - b.db)
        let f = pow(10, log10(a.f) + t * (log10(b.f) - log10(a.f)))
        return BodeSample(id: b.id, f: f, db: level, phase: a.phase + t * (b.phase - a.phase))
    }

    @ViewBuilder
    private func bode(_ ds: [String: Any]) -> some View {
        let names = ds.elecObjs("traces").compactMap { $0.str("name") }.filter { $0.hasPrefix("v(") }
        let s = bodeSamples(ds)
        let peak = s.max { $0.db < $1.db }
        let ref = s.first?.db ?? 0
        let corner = Self.corner(s, below: (peak?.db ?? ref) - 3, after: peak?.f ?? 0)
        Section {
            Picker("Trace", selection: $trace) {
                ForEach(names, id: \.self) { Text($0).tag($0) }
            }
            ElecStatGrid {
                ElecStat(title: "Low-frequency gain", value: ElecFormat.num(ref, 2), unit: "dB")
                ElecStat(title: "Peak", value: ElecFormat.num(peak?.db, 2), unit: "dB")
                ElecStat(title: "At", value: ElecFormat.si(peak?.f, "Hz").0, unit: ElecFormat.si(peak?.f, "Hz").1)
                ElecStat(title: "-3 dB corner", value: ElecFormat.si(corner?.f, "Hz").0,
                         unit: ElecFormat.si(corner?.f, "Hz").1, tint: .accentColor)
            }
            Chart(s) {
                LineMark(x: .value("Hz", $0.f), y: .value("dB", $0.db))
                    .foregroundStyle(Color.accentColor)
                if let corner {
                    PointMark(x: .value("Hz", corner.f), y: .value("dB", corner.db))
                        .foregroundStyle(.red)
                }
            }
            .chartXScale(type: .log)
            .chartXAxis { logFrequencyAxis }
            .chartYAxisLabel("Magnitude (dB)")
            .frame(height: 220)
            Chart(s) {
                LineMark(x: .value("Hz", $0.f), y: .value("deg", $0.phase))
                    .foregroundStyle(Color.orange)
            }
            .chartXScale(type: .log)
            .chartXAxis { logFrequencyAxis }
            .chartYAxisLabel("Phase (°)")
            .frame(height: 180)
        } header: {
            Text("Bode plot")
        }
    }

    private var logFrequencyAxis: some AxisContent {
        AxisMarks(values: .automatic(desiredCount: 6)) { v in
            AxisGridLine()
            AxisValueLabel { if let d = v.as(Double.self) { Text(ElecFormat.siText(d, "Hz", digits: 2)) } }
        }
    }

    // MARK: Other analyses

    @ViewBuilder
    private func waveforms(_ ds: [String: Any]) -> some View {
        let x = ds.elecNums("x")
        let traces = ds.elecObjs("traces").filter { ($0.str("name") ?? "").hasPrefix("v(") }
        let pts: [ElecPoint] = traces.flatMap { t -> [ElecPoint] in
            let name = t.str("name") ?? ""
            let v = t.elecNums("values")
            return elecDecimate(Array(zip(x, v).enumerated()), limit: 600).map {
                ElecPoint(index: $0.offset, x: $0.element.0, y: $0.element.1, series: name)
            }
        }
        Section {
            ElecStatGrid {
                ElecStat(title: "Points", value: "\(x.count)")
                ElecStat(title: "Span", value: ElecFormat.si(x.last, ds.str("sweep") == "time" ? "s" : "").0,
                         unit: ElecFormat.si(x.last, ds.str("sweep") == "time" ? "s" : "").1)
                ForEach(traces.indices, id: \.self) { i in
                    let name = traces[i].str("name") ?? ""
                    ElecStat(title: "Final \(name)", value: ElecFormat.si(traces[i].elecNums("values").last, "V").0,
                             unit: ElecFormat.si(traces[i].elecNums("values").last, "V").1)
                }
            }
            Chart(pts) {
                LineMark(x: .value("x", $0.x), y: .value("V", $0.y))
                    .foregroundStyle(by: .value("Trace", $0.series))
            }
            .chartXAxis {
                AxisMarks { v in
                    AxisGridLine()
                    AxisValueLabel { if let d = v.as(Double.self) { Text(ElecFormat.siText(d, ds.str("sweep") == "time" ? "s" : "", digits: 2)) } }
                }
            }
            .chartYAxisLabel("Volts")
            .frame(height: 240)
        } header: {
            Text((ds.str("analysis") ?? "analysis").uppercased())
        }
    }
}
