import SwiftUI

/// The generation store: a brief and a result are scored by the judges (physics, fabrication,
/// aesthetics), kept in the session store, listed, and the tuner proposes the next settings.
struct LearningScreen: View {
    private static let session = "pro-lab"

    // Brief
    @State private var massTarget = 50.0
    @State private var maxDisplacement = 0.5
    @State private var maxStress = 120.0
    @State private var minWall = 0.0
    // Result
    @State private var mass = 48.0
    @State private var stress = 60.0
    @State private var displacement = 0.3
    @State private var wall = 0.0
    @State private var feasible = true
    @State private var converged = true
    // Aesthetic
    @State private var useAesthetic = true
    @State private var aesthetic = 0.6

    @State private var score: [String: Any]?
    @State private var records: [[String: Any]] = []
    @State private var total = 0
    @State private var tune: [String: Any]?
    @State private var raw: Any?
    @State private var failure: ProEngine.Failure?

    var body: some View {
        Form {
            Section("Brief") {
                ProNumberField(label: "Mass target", value: $massTarget, unit: "g")
                ProNumberField(label: "Max displacement", value: $maxDisplacement, unit: "mm")
                ProNumberField(label: "Max stress", value: $maxStress, unit: "MPa")
                ProNumberField(label: "Min wall (0 = none)", value: $minWall, unit: "mm")
            }
            Section("Result") {
                ProNumberField(label: "Mass", value: $mass, unit: "g")
                ProNumberField(label: "Max stress", value: $stress, unit: "MPa")
                ProNumberField(label: "Max displacement", value: $displacement, unit: "mm")
                ProNumberField(label: "Min wall (0 = not measured)", value: $wall, unit: "mm")
                Toggle("Feasible", isOn: $feasible)
                Toggle("Converged", isOn: $converged)
            }
            Section {
                Toggle("Aesthetic score", isOn: $useAesthetic)
                if useAesthetic {
                    LabeledContent("Score \(GMFormat.n(aesthetic, 2))") {
                        Slider(value: $aesthetic, in: 0...1).frame(maxWidth: 220)
                    }
                }
                HStack {
                    ProRunButton("Score") { await runScore() }
                    Button("Add to store") { Task { await add() } }
                        .buttonStyle(.bordered)
                }
            } header: {
                Text("Judges")
            } footer: {
                Text("Aesthetics never rescues a failed physics or fabrication judge: the verdict fails whenever one of them fails, whatever the aesthetic score.")
            }

            if let s = score { verdict(s) }

            Section {
                if records.isEmpty {
                    Text("No records yet").foregroundStyle(.secondary)
                } else {
                    ForEach(Array(records.enumerated()), id: \.offset) { i, rec in recordRow(i, rec) }
                }
                HStack {
                    Button("Refresh") { Task { await list() } }
                    Button("Clear store", role: .destructive) { Task { await reset() } }
                }
                .buttonStyle(.bordered)
            } header: {
                Text("Store (\(total))")
            }

            Section {
                ProRunButton("Propose settings") { await runTune() }
                    .disabled(total == 0)
                if let t = tune { tuneView(t) }
            } header: {
                Text("Tuner")
            } footer: {
                Text("The next optimiser settings for this brief, from the records near it.")
            }

            GMError(failure: failure)
            GMRawJSON(value: raw)
        }
        .formStyle(.grouped)
        .task { await list() }
    }

    // MARK: Views

    @ViewBuilder
    private func verdict(_ s: [String: Any]) -> some View {
        let v = s.obj("verdict") ?? [:]
        let passed = GMJSON.bool(v["passed"]) ?? false
        let notes = GMJSON.dicts(s["notes"])
        let failed = GMJSON.strings(v["failed"])
        Section("Verdict") {
            HStack(alignment: .firstTextBaseline) {
                GMMetric(label: "Score", value: GMFormat.n(v.num("score"), 2), tint: passed ? .green : .red)
                Label(passed ? "Passed" : "Failed", systemImage: passed ? "checkmark.seal.fill" : "xmark.seal.fill")
                    .font(.headline)
                    .foregroundStyle(passed ? .green : .red)
            }
            if !failed.isEmpty {
                Text("Failed: \(failed.joined(separator: ", "))").foregroundStyle(.red)
            }
            if !passed, let a = notes.first(where: { $0.str("category") == "aesthetics" }), GMJSON.bool(a["passed"]) == true {
                Label("The aesthetic judge passed, but it cannot rescue a failed physics or fabrication judge.", systemImage: "info.circle")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            GMMetricRow {
                ForEach(["physics", "manufacturing", "aesthetics"], id: \.self) { cat in
                    let (avg, ok, any) = Self.category(notes, cat)
                    GMMetric(label: LocalizedStringKey(Self.categoryTitle(cat)),
                             value: any ? GMFormat.n(avg, 2) : "n/a",
                             tint: !any ? .secondary : (ok ? .primary : .red))
                }
            }
        }
        Section("Judges") {
            ForEach(Array(notes.enumerated()), id: \.offset) { _, n in
                let applicable = GMJSON.bool(n["applicable"]) ?? true
                let ok = GMJSON.bool(n["passed"]) ?? false
                VStack(alignment: .leading, spacing: 3) {
                    HStack {
                        Image(systemName: !applicable ? "minus.circle" : (ok ? "checkmark.circle.fill" : "xmark.circle.fill"))
                            .foregroundStyle(!applicable ? Color.secondary : (ok ? Color.green : Color.red))
                        Text(Self.judgeTitle(n.str("judge") ?? ""))
                        Text(Self.categoryTitle(n.str("category") ?? "")).font(.caption).foregroundStyle(.secondary)
                        Spacer()
                        Text(applicable ? GMFormat.n(n.num("score"), 2) : "n/a").monospacedDigit().fontWeight(.semibold)
                    }
                    ForEach(GMJSON.strings(n["explanations"]), id: \.self) {
                        Text($0).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
        }
    }

    private func recordRow(_ i: Int, _ rec: [String: Any]) -> some View {
        let v = rec.obj("verdict") ?? [:]
        let r = rec.obj("result") ?? [:]
        let ok = GMJSON.bool(v["passed"]) ?? false
        return HStack {
            Image(systemName: ok ? "checkmark.circle.fill" : "xmark.circle.fill").foregroundStyle(ok ? .green : .red)
            VStack(alignment: .leading) {
                Text("Record \(i + 1)")
                Text("\(GMFormat.n(r.num("mass_g"), 1)) g, \(GMFormat.n(r.num("max_stress_mpa"), 0)) MPa, \(GMFormat.n(r.num("max_displacement_mm"), 2)) mm")
                    .font(.caption).foregroundStyle(.secondary).monospacedDigit()
            }
            Spacer()
            Text(GMFormat.n(v.num("score"), 2)).monospacedDigit().fontWeight(.semibold)
        }
    }

    @ViewBuilder
    private func tuneView(_ t: [String: Any]) -> some View {
        let s = t.obj("settings") ?? [:]
        GMMetricRow {
            GMMetric(label: "Predicted score", value: GMFormat.n(t.num("predicted"), 2))
            GMMetric(label: "Records used", value: "\(Int(t.num("used") ?? 0))")
        }
        if let why = t.str("rationale") { Text(why).font(.callout).foregroundStyle(.secondary) }
        LabeledContent("Volume fraction", value: GMFormat.n(s.num("volume_fraction"), 3))
        LabeledContent("Penalty", value: GMFormat.n(s.num("penal"), 2))
        LabeledContent("Filter radius", value: GMFormat.n(s.num("filter_radius_mm"), 2) + " mm")
        LabeledContent("Max beta", value: GMFormat.n(s.num("max_beta"), 2))
        LabeledContent("Iterations", value: "\(Int(s.num("iterations") ?? 0))")
    }

    // MARK: Data

    private static func category(_ notes: [[String: Any]], _ cat: String) -> (Double, Bool, Bool) {
        let ns = notes.filter { $0.str("category") == cat && (GMJSON.bool($0["applicable"]) ?? true) }
        guard !ns.isEmpty else { return (0, true, false) }
        let avg = ns.compactMap { $0.num("score") }.reduce(0, +) / Double(ns.count)
        let ok = ns.allSatisfy { GMJSON.bool($0["passed"]) ?? false }
        return (avg, ok, true)
    }

    private static func categoryTitle(_ c: String) -> String {
        switch c {
        case "physics": "Physics"
        case "manufacturing": "Fabrication"
        case "aesthetics": "Aesthetics"
        default: c
        }
    }

    private static func judgeTitle(_ j: String) -> String {
        switch j {
        case "stress_margin": "Stress margin"
        case "mass_target": "Mass target"
        case "deflection": "Deflection"
        case "min_wall": "Minimum wall"
        case "overhang": "Overhang"
        case "aesthetic": "Aesthetic"
        default: j.replacingOccurrences(of: "_", with: " ")
        }
    }

    private var brief: [String: Any] {
        var b: [String: Any] = ["mass_target_g": massTarget, "max_displacement_mm": maxDisplacement, "max_stress_mpa": maxStress]
        if minWall > 0 { b["min_wall_mm"] = minWall }
        return b
    }

    private var result: [String: Any] {
        var r: [String: Any] = ["mass_g": mass, "max_stress_mpa": stress, "max_displacement_mm": displacement,
                                "feasible": feasible, "converged": converged]
        if wall > 0 { r["min_wall_mm"] = wall }
        return r
    }

    private var judged: [String: Any] {
        var p: [String: Any] = ["brief": brief, "result": result, "session": Self.session]
        if useAesthetic { p["aesthetic"] = aesthetic }
        return p
    }

    private func handle(_ r: Result<Any, ProEngine.Failure>) -> [String: Any]? {
        switch r {
        case .success(let v):
            raw = v
            failure = nil
            return v as? [String: Any]
        case .failure(let f):
            failure = f
            return nil
        }
    }

    private func runScore() async {
        score = handle(await GMEngine.call("learn.score", judged))
    }

    private func add() async {
        if let r = handle(await GMEngine.call("learn.add", judged)) {
            if let rec = r.obj("record") { score = ["notes": rec["notes"] ?? [], "verdict": rec["verdict"] ?? [:]] }
            await list()
        }
    }

    private func list() async {
        if case .success(let v) = await GMEngine.call("learn.list", ["session": Self.session]), let d = v as? [String: Any] {
            records = GMJSON.dicts(d["records"])
            total = Int(d.num("total") ?? 0)
        }
    }

    private func reset() async {
        _ = await GMEngine.call("learn.reset", ["session": Self.session])
        tune = nil
        await list()
    }

    private func runTune() async {
        tune = handle(await GMEngine.call("learn.tune", ["brief": brief, "session": Self.session]))
    }
}
