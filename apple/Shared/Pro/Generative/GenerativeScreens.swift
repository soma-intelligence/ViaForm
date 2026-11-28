import SwiftUI

/// Generative domain screens of Pro Lab: smoothing, surrogate model, learning store.
struct GenerativeToolScreen: View {
    let tool: ProTool

    var body: some View {
        switch tool {
        case .smoothing: SmoothingScreen()
        case .surrogate: SurrogateScreen()
        case .learning: LearningScreen()
        default: ProCommandList(prefixes: ["smooth.", "surrogate.", "learn."], tool: tool)
        }
    }
}

// MARK: - Smoothing

/// Builds a density grid (a sphere or the example block), smooths it with smooth.run and shows
/// the before and after metrics and the cost.
struct SmoothingScreen: View {
    enum Source: String, CaseIterable, Identifiable {
        case sphere, block
        var id: String { rawValue }
        var title: LocalizedStringKey { self == .sphere ? "Sphere" : "Example block" }
    }

    enum Method: String, CaseIterable, Identifiable {
        case taubin, surface
        var id: String { rawValue }
        var title: LocalizedStringKey { self == .taubin ? "Taubin" : "Fitted surface" }
    }

    @State private var source: Source = .sphere
    @State private var size = 16
    @State private var voxel = 1.0
    @State private var method: Method = .taubin
    @State private var passes = 12
    @State private var sigma = 1.0
    @State private var slice = 8
    @State private var reply: [String: Any]?
    @State private var raw: Any?
    @State private var failure: ProEngine.Failure?

    private var grid: (dims: [Int], values: [Double]) {
        switch source {
        case .block:
            var v = [Double](repeating: 0, count: 216)
            for k in 1..<5 { for j in 1..<5 { for i in 1..<5 { v[i + 6 * (j + 6 * k)] = 1 } } }
            return ([6, 6, 6], v)
        case .sphere:
            let n = size
            let c = Double(n - 1) / 2
            let r = Double(n) * 0.36
            var v = [Double](repeating: 0, count: n * n * n)
            for k in 0..<n {
                for j in 0..<n {
                    for i in 0..<n {
                        let d = ((Double(i) - c) * (Double(i) - c) + (Double(j) - c) * (Double(j) - c) + (Double(k) - c) * (Double(k) - c)).squareRoot()
                        v[i + n * (j + n * k)] = min(max(r + 0.5 - d, 0), 1)
                    }
                }
            }
            return ([n, n, n], v)
        }
    }

    var body: some View {
        let g = grid
        Form {
            Section("Density grid") {
                Picker("Shape", selection: $source) {
                    ForEach(Source.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented)
                if source == .sphere {
                    Stepper("Grid \(size) × \(size) × \(size)", value: $size, in: 8...40, step: 2)
                    ProNumberField(label: "Voxel", value: $voxel, unit: "mm")
                }
                LabeledContent("Voxels", value: "\(g.values.count)")
            }

            Section {
                let k = min(slice, g.dims[2] - 1)
                GMHeatmap(nx: g.dims[0], ny: g.dims[1], values: Self.slice(g, k))
                    .frame(maxHeight: 240)
                    .frame(maxWidth: .infinity)
                Stepper("Slice z = \(k)", value: $slice, in: 0...max(g.dims[2] - 1, 0))
            } header: {
                Text("Input slice")
            } footer: {
                Text("Density 0 to 1 in the XY plane at the chosen layer.")
            }

            Section("Method") {
                Picker("Method", selection: $method) {
                    ForEach(Method.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented)
                if method == .taubin {
                    Stepper("Passes \(passes)", value: $passes, in: 0...200)
                } else {
                    ProNumberField(label: "Sigma", value: $sigma, unit: "voxels")
                }
                ProRunButton("Smooth") { await run(g) }
            }

            if let r = reply { results(r) }
            GMError(failure: failure)
            GMRawJSON(value: raw)
        }
        .formStyle(.grouped)
        .onChange(of: source) { slice = grid.dims[2] / 2 }
        .onChange(of: size) { slice = size / 2 }
    }

    @ViewBuilder
    private func results(_ r: [String: Any]) -> some View {
        let before = r.obj("before") ?? [:]
        let after = r.obj("after") ?? [:]
        let cost = r.obj("cost") ?? [:]
        Section("Cost") {
            GMMetricRow {
                GMMetric(label: "Max deviation", value: GMFormat.n(cost.num("max_deviation_mm"), 3), unit: "mm")
                GMMetric(label: "Mean deviation", value: GMFormat.n(cost.num("mean_deviation_mm"), 3), unit: "mm")
                GMMetric(label: "Volume change", value: GMFormat.pct(cost.num("volume_change_pct"), 2))
                GMMetric(label: "Area change", value: GMFormat.pct(cost.num("area_change_pct"), 2))
            }
            let tight = GMJSON.bool(cost["watertight"]) ?? false
            Label(tight ? "Watertight" : "Not watertight", systemImage: tight ? "checkmark.seal.fill" : "xmark.seal")
                .foregroundStyle(tight ? .green : .orange)
        }
        Section("Before and after") {
            Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 6) {
                GridRow {
                    Text("")
                    Text("Before").font(.caption).foregroundStyle(.secondary)
                    Text("After").font(.caption).foregroundStyle(.secondary)
                }
                row("Volume", "mm³", before.num("volume_mm3"), after.num("volume_mm3"), 1)
                row("Area", "mm²", before.num("area_mm2"), after.num("area_mm2"), 1)
                row("Mass", "g", before.num("mass_g"), after.num("mass_g"), 3)
                row("Min wall", "mm", before.num("min_thickness_mm"), after.num("min_thickness_mm"), 2)
                row("Mean quality", "", before.obj("quality")?.num("mean"), after.obj("quality")?.num("mean"), 3)
                row("Min quality", "", before.obj("quality")?.num("min"), after.obj("quality")?.num("min"), 3)
                row("Triangles", "", before.num("triangles"), after.num("triangles"), 0)
            }
            .monospacedDigit()
        }
    }

    private func row(_ label: LocalizedStringKey, _ unit: String, _ a: Double?, _ b: Double?, _ digits: Int) -> some View {
        GridRow {
            Text(label)
            Text(GMFormat.n(a, digits) + (unit.isEmpty ? "" : " \(unit)"))
            Text(GMFormat.n(b, digits) + (unit.isEmpty ? "" : " \(unit)")).fontWeight(.semibold)
        }
    }

    private static func slice(_ g: (dims: [Int], values: [Double]), _ k: Int) -> [Double] {
        let nx = g.dims[0], ny = g.dims[1]
        let start = nx * ny * k
        guard start + nx * ny <= g.values.count else { return [] }
        return Array(g.values[start..<(start + nx * ny)])
    }

    private func run(_ g: (dims: [Int], values: [Double])) async {
        let methodParams: [String: Any] = method == .taubin
            ? ["kind": "taubin", "passes": passes]
            : ["kind": "surface", "sigma_voxels": sigma]
        let params: [String: Any] = [
            "grid": ["dims": g.dims, "voxel_mm": source == .block ? 2.0 : max(voxel, 0.01), "values": g.values],
            "method": methodParams,
        ]
        let result = await GMEngine.call("smooth.run", params)
        switch result {
        case .success(let v):
            reply = v as? [String: Any]
            raw = v
            failure = nil
        case .failure(let f):
            failure = f
        }
    }
}

// MARK: - Surrogate

/// Writes a synthetic store, trains the surrogate on it and predicts a cantilever of the same
/// family: scalars with their trust and the predicted density field.
struct SurrogateScreen: View {
    @State private var count = 24
    @State private var nelx = 32
    @State private var nely = 16
    @State private var iterations = 30
    @State private var volume = 0.4
    @State private var force = 100.0
    @State private var synthReply: [String: Any]?
    @State private var trainReply: [String: Any]?
    @State private var predictReply: [String: Any]?
    @State private var predictSeconds: Double?
    @State private var raw: Any?
    @State private var failure: ProEngine.Failure?

    private var folder: URL { GMFiles.folder("surrogate") }
    private var store: String { folder.appendingPathComponent("store-\(nelx)x\(nely)").path }
    private var model: String { folder.appendingPathComponent("model-\(nelx)x\(nely).json").path }

    var body: some View {
        Form {
            Section {
                Stepper("Examples \(count)", value: $count, in: 4...200, step: 4)
                Stepper("Plate \(nelx) × \(nely) mm", value: $nelx, in: 8...64, step: 8)
                    .onChange(of: nelx) { nely = max(4, nelx / 2) }
                Stepper("Optimiser iterations \(iterations)", value: $iterations, in: 5...120, step: 5)
                ProRunButton("Write synthetic store") { await synth() }
                if let s = synthReply {
                    LabeledContent("Records", value: "\(Int(s.num("records") ?? 0))")
                }
            } header: {
                Text("1. Synthetic data")
            } footer: {
                Text("2D cantilever plates solved by a small SIMP, written as real learn records.")
            }

            Section("2. Train") {
                ProRunButton("Train surrogate") { await train() }
                    .disabled(synthReply == nil)
                if let t = trainReply { trainSummary(t) }
            }

            Section {
                ProNumberField(label: "Volume share", value: $volume)
                ProNumberField(label: "Tip load", value: $force, unit: "N")
                ProRunButton("Predict") { await predict() }
                    .disabled(trainReply == nil)
            } header: {
                Text("3. Predict")
            } footer: {
                Text("Clamped left edge, load down at the bottom-right corner. Physics stays authoritative.")
            }

            if let p = predictReply { prediction(p) }
            GMError(failure: failure)
            GMRawJSON(value: raw)
        }
        .formStyle(.grouped)
    }

    @ViewBuilder
    private func trainSummary(_ t: [String: Any]) -> some View {
        let report = t.obj("report") ?? [:]
        let field = report.obj("field") ?? [:]
        GMMetricRow {
            GMMetric(label: "Train / validation", value: "\(Int(t.num("train") ?? 0)) / \(Int(t.num("validation") ?? 0))")
            GMMetric(label: "Field IoU", value: GMFormat.n(field.num("model_iou"), 2))
            GMMetric(label: "Training time", value: GMFormat.n(t.num("seconds"), 2), unit: "s")
        }
        ForEach(Array(GMJSON.dicts(report["scalar"]).enumerated()), id: \.offset) { _, s in
            LabeledContent(s.str("target") ?? "") {
                Text("model \(GMFormat.pct((s.num("model_rel_error") ?? 0) * 100, 0)), nearest \(GMFormat.pct((s.num("nearest_rel_error") ?? 0) * 100, 0))")
                    .monospacedDigit()
            }
        }
    }

    @ViewBuilder
    private func prediction(_ p: [String: Any]) -> some View {
        let refused = GMJSON.bool(p["refused"]) ?? false
        let scalars = p.obj("scalars") ?? [:]
        Section("Prediction") {
            if refused {
                Label("Refused: outside the training domain", systemImage: "hand.raised.fill").foregroundStyle(.orange)
            }
            GMMetricRow {
                GMMetric(label: "Mass", value: GMFormat.n(scalars.obj("mass_g")?.num("value"), 3), unit: "g")
                GMMetric(label: "Compliance", value: GMFormat.n(scalars.obj("compliance_nmm")?.num("value"), 1), unit: "N·mm")
                GMMetric(label: "Max stress", value: GMFormat.n(scalars.obj("max_stress_mpa")?.num("value"), 0), unit: "MPa")
                GMMetric(label: "Time", value: GMFormat.n((predictSeconds ?? 0) * 1000, 0), unit: "ms")
            }
            ForEach([("mass_g", "Mass", "g"), ("compliance_nmm", "Compliance", "N·mm"), ("max_stress_mpa", "Max stress", "MPa")], id: \.0) { k, title, unit in
                if let e = scalars.obj(k) {
                    LabeledContent(title, value: "\(GMFormat.sig(e.num("low"))) to \(GMFormat.sig(e.num("high"))) \(unit) (2σ)")
                        .monospacedDigit()
                }
            }
            trust("Scalar trust", p.obj("scalar_trust"))
            trust("Field trust", p.obj("field_trust"))
        }
        if let density = p.obj("field")?.obj("density") {
            let dims = GMJSON.doubles(density["dims"]).map { Int($0) }
            let values = GMJSON.doubles(density["values"])
            if dims.count == 3 {
                Section("Predicted density") {
                    GMHeatmap(nx: dims[0], ny: dims[1], values: Array(values.prefix(dims[0] * dims[1])))
                        .frame(maxHeight: 260)
                        .frame(maxWidth: .infinity)
                }
            }
        }
    }

    @ViewBuilder
    private func trust(_ title: LocalizedStringKey, _ t: [String: Any]?) -> some View {
        if let t {
            let ok = GMJSON.bool(t["in_domain"]) ?? false
            LabeledContent {
                Text("\(GMFormat.pct((t.num("confidence") ?? 0) * 100, 0)) confidence")
                    .foregroundStyle(ok ? Color.primary : Color.orange)
                    .monospacedDigit()
            } label: {
                Label(title, systemImage: ok ? "checkmark.circle" : "exclamationmark.circle")
            }
            ForEach(GMJSON.strings(t["reasons"]), id: \.self) { Text($0).font(.caption).foregroundStyle(.secondary) }
        }
    }

    private func handle(_ result: Result<Any, ProEngine.Failure>) -> [String: Any]? {
        switch result {
        case .success(let v):
            raw = v
            failure = nil
            return v as? [String: Any]
        case .failure(let f):
            failure = f
            return nil
        }
    }

    private func synth() async {
        try? FileManager.default.removeItem(atPath: store)
        let r = await GMEngine.call("surrogate.synth", ["dir": store, "count": count, "nelx": nelx, "nely": nely, "iterations": iterations])
        synthReply = handle(r)
        trainReply = nil
        predictReply = nil
    }

    private func train() async {
        trainReply = handle(await GMEngine.call("surrogate.train", ["store": store, "out": model]))
        predictReply = nil
    }

    private func predict() async {
        let x = Double(nelx), y = Double(nely)
        let problem: [String: Any] = [
            "min": [0, 0, 0], "max": [x, y, 1], "voxel_mm": 1,
            "supports": [["region": ["min": [0, 0, 0], "max": [0, y, 1]]]],
            "loads": [["region": ["min": [x, 0, 0], "max": [x, 0, 1]], "force_n": [0, -force, 0]]],
            "volume_target": min(max(volume, 0.05), 1),
        ]
        // The synthetic store's optimiser settings, so the scalars stay in their domain.
        let settings: [String: Any] = [
            "volume_fraction": volume, "penal": 3.0, "filter_radius_mm": 1.5, "max_beta": 0.0, "tolerance": 0.0,
            "iterations": iterations, "robust_delta": NSNull(),
            "mma": ["asyinit": 0.5, "asyincr": 1.2, "asydecr": 0.7, "move_limit": 0.2], "variants": 1, "seed": 1,
        ]
        let t0 = Date()
        let r = await GMEngine.call("surrogate.predict", ["model": model, "problem": problem, "settings": settings])
        predictSeconds = Date().timeIntervalSince(t0)
        predictReply = handle(r)
    }
}
