import SwiftUI

/// ISO 286 limits and fits, a GD&T model editor (datums, dimensions, frames, validation,
/// flatness on points) and a tolerance stack-up.
struct TolerancesScreen: View {
    enum Page: String, CaseIterable, Identifiable {
        case fits, model, stackup
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .fits: "ISO 286"
            case .model: "GD&T model"
            case .stackup: "Stack-up"
            }
        }
    }

    @State private var page: Page = .fits

    var body: some View {
        VStack(spacing: 0) {
            Picker("Page", selection: $page) {
                ForEach(Page.allCases) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding([.horizontal, .top])
            switch page {
            case .fits: FitsPage()
            case .model: GdtModelPage()
            case .stackup: StackupPage()
            }
        }
    }
}

// MARK: - ISO 286

private struct FitsPage: View {
    @State private var nominal = 20.0
    @State private var hole = "H7"
    @State private var shaft = "g6"
    @State private var limits: [String: Any]?
    @State private var fit: [String: Any]?
    @State private var call = MechCall()

    private static let holes = ["H6", "H7", "H8", "H9", "H11", "G7", "F8", "E9", "D10", "JS7", "K7", "M7", "N7", "P7"]
    private static let shafts = ["h6", "h7", "h9", "g6", "f7", "e8", "d9", "c11", "js6", "k6", "m6", "n6", "p6", "r6", "s6"]

    var body: some View {
        Form {
            Section("Feature") {
                ProNumberField(label: "Nominal size", value: $nominal, unit: "mm")
                Picker("Hole", selection: $hole) { ForEach(Self.holes, id: \.self) { Text($0) } }
                Picker("Shaft", selection: $shaft) { ForEach(Self.shafts, id: \.self) { Text($0) } }
                HStack {
                    ProRunButton("Fit \(hole)/\(shaft)") {
                        fit = await call.run("gdt.iso286.fit", ["nominal_mm": nominal, "fit": "\(hole)/\(shaft)"])
                    }
                    Button("Hole limits only") {
                        Task { limits = await call.run("gdt.iso286.limits", ["nominal_mm": nominal, "class": hole]) }
                    }
                    .buttonStyle(.bordered)
                }
            }
            if let f = fit {
                let type = f.str("fit_type") ?? ""
                Section("Fit") {
                    HStack {
                        Text(type.capitalized).font(.title3.weight(.semibold))
                        Spacer()
                        Text((f.str("system") ?? "").replacingOccurrences(of: "_", with: " ")).foregroundStyle(.secondary)
                    }
                    GMMetricRow {
                        let lo = (f.num("min_clearance_mm") ?? 0) * 1000
                        let hi = (f.num("max_clearance_mm") ?? 0) * 1000
                        GMMetric(label: lo < 0 ? "Max interference" : "Min clearance", value: GMFormat.n(abs(lo), 0), unit: "µm")
                        GMMetric(label: hi < 0 ? "Min interference" : "Max clearance", value: GMFormat.n(abs(hi), 0), unit: "µm")
                    }
                    Text("Clearance is the smallest hole minus the largest shaft; a negative value is interference.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let h = f.obj("hole") { limitsSection("Hole", h) }
                if let s = f.obj("shaft") { limitsSection("Shaft", s) }
            }
            if let l = limits { limitsSection("Limits", l) }
            GMError(failure: call.failure)
            GMRawJSON(value: call.raw)
        }
        .formStyle(.grouped)
    }

    private func limitsSection(_ title: LocalizedStringKey, _ l: [String: Any]) -> some View {
        Section {
            GMMetricRow {
                GMMetric(label: "Max", value: GMFormat.n(l.num("max_mm"), 3), unit: "mm")
                GMMetric(label: "Min", value: GMFormat.n(l.num("min_mm"), 3), unit: "mm")
                GMMetric(label: "Upper", value: GMFormat.n(l.num("upper_um"), 0), unit: "µm")
                GMMetric(label: "Lower", value: GMFormat.n(l.num("lower_um"), 0), unit: "µm")
            }
            LabeledContent("IT grade width", value: GMFormat.n(l.num("it_um"), 0) + " µm")
        } header: {
            Text(title) + Text(" \(l.str("class") ?? "")")
        }
    }
}

// MARK: - GD&T model

private struct GdtModelPage: View {
    private static let session = "pro-lab-gdt"
    private static let entities = ["plane", "cylinder", "sphere", "cone", "width", "line", "circle", "point"]
    private static let symbols = ["straightness", "flatness", "circularity", "cylindricity", "line_profile", "surface_profile",
                                  "angularity", "perpendicularity", "parallelism", "position", "circular_runout", "total_runout"]
    private static let kinds = ["diameter", "radius", "length", "width", "depth", "angle"]

    @State private var standard = "asme_y14_5_2018"
    @State private var model: [String: Any]?
    @State private var report: [String: Any]?
    @State private var call = MechCall()

    // Datum form
    @State private var datumLabel = "A"
    @State private var datumTarget = "face:bottom"
    @State private var datumEntity = "plane"
    // Dimension form
    @State private var dimId = "d1"
    @State private var dimTarget = "hole:1"
    @State private var dimKind = "diameter"
    @State private var dimNominal = 10.0
    @State private var dimClass = "H7"
    // Frame form
    @State private var frameId = "f1"
    @State private var frameTarget = "face:top"
    @State private var frameEntity = "plane"
    @State private var frameSymbol = "flatness"
    @State private var frameTol = 0.05
    @State private var frameDatums = ""
    // Evaluate
    @State private var pointsText = "0 0 0\n10 0 0.01\n0 10 -0.01\n10 10 0.005\n5 5 0.002"
    @State private var evaluation: [String: Any]?

    var body: some View {
        Form {
            Section("Model") {
                Picker("Standard", selection: $standard) {
                    Text("ASME Y14.5-2018").tag("asme_y14_5_2018")
                    Text("ISO 1101:2017").tag("iso_1101_2017")
                }
                HStack {
                    ProRunButton("New model") {
                        _ = await call.run("gdt.model.new", ["standard": standard, "name": "part", "session": Self.session])
                        await refresh()
                    }
                    Button("Validate") { Task { report = await call.run("gdt.validate", ["session": Self.session]) } }
                        .buttonStyle(.bordered)
                        .disabled(model == nil)
                }
                if let r = report { validation(r) }
            }

            if let m = model {
                Section("Datums") {
                    ForEach(Array(GMJSON.dicts(m["datums"]).enumerated()), id: \.offset) { _, d in
                        let label = d.str("label") ?? ""
                        row(label, (d.obj("target")?.str("persistent_name") ?? ""), id: label)
                    }
                    textRow("Label", $datumLabel)
                    textRow("Target", $datumTarget)
                    Picker("Entity", selection: $datumEntity) { ForEach(Self.entities, id: \.self) { Text($0) } }
                    addButton("Add Datum") { await addDatum() }
                }
                Section("Dimensions") {
                    ForEach(Array(GMJSON.dicts(m["dimensions"]).enumerated()), id: \.offset) { _, d in
                        let id = d.str("id") ?? ""
                        row(id, "\(d.str("kind") ?? "") \(GMFormat.n(d.num("nominal"), 3)) \(d.obj("tolerance")?.str("class") ?? "")", id: id)
                    }
                    textRow("Id", $dimId)
                    textRow("Target", $dimTarget)
                    Picker("Kind", selection: $dimKind) { ForEach(Self.kinds, id: \.self) { Text($0) } }
                    ProNumberField(label: "Nominal", value: $dimNominal, unit: "mm")
                    textRow("ISO class", $dimClass)
                    addButton("Add Dimension") { await addDimension() }
                }
                Section("Feature control frames") {
                    ForEach(Array(GMJSON.dicts(m["frames"]).enumerated()), id: \.offset) { _, f in
                        let id = f.str("id") ?? ""
                        let datums = GMJSON.dicts(f["datums"]).map { GMJSON.strings($0["labels"]).joined(separator: "-") }
                        row(id, "\(f.str("symbol") ?? "") \(GMFormat.n(f.num("tolerance_mm"), 3)) mm \(datums.joined(separator: "|"))", id: id)
                    }
                    textRow("Id", $frameId)
                    textRow("Target", $frameTarget)
                    Picker("Entity", selection: $frameEntity) { ForEach(Self.entities, id: \.self) { Text($0) } }
                    Picker("Symbol", selection: $frameSymbol) {
                        ForEach(Self.symbols, id: \.self) { Text($0.replacingOccurrences(of: "_", with: " ")) }
                    }
                    ProNumberField(label: "Zone", value: $frameTol, unit: "mm")
                    textRow("Datums", $frameDatums, prompt: "A B C")
                    addButton("Add Frame") { await addFrame() }
                }
                Section {
                    TextEditor(text: $pointsText)
                        .font(.system(.callout, design: .monospaced))
                        .frame(minHeight: 100)
                    ProRunButton("Evaluate \(frameId)") { await evaluate() }
                    if let e = evaluation { evaluationView(e) }
                } header: {
                    Text("Evaluate on measured points")
                } footer: {
                    Text("One point per line, x y z in mm. Flatness uses a minimum zone fit.")
                }
            }

            GMError(failure: call.failure)
            GMRawJSON(value: call.raw)
        }
        .formStyle(.grouped)
        .scrollDismissesKeyboard(.interactively)
        .task { await refresh() }
    }

    /// One labelled text field per row: several controls in one Form row all fire on a tap.
    private func textRow(_ label: LocalizedStringKey, _ text: Binding<String>, prompt: String? = nil) -> some View {
        LabeledContent(label) {
            TextField(label, text: text, prompt: prompt.map { Text($0) })
                .multilineTextAlignment(.trailing)
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                #endif
        }
    }

    private func addButton(_ title: LocalizedStringKey, action: @escaping @MainActor () async -> Void) -> some View {
        Button(title, systemImage: "plus.circle") { Task { await action() } }
            .buttonStyle(.borderless)
    }

    private func row(_ title: String, _ detail: String, id: String) -> some View {
        HStack {
            Text(title).font(.body.monospaced().weight(.semibold))
            Text(detail).foregroundStyle(.secondary)
            Spacer()
            Button("Remove", systemImage: "minus.circle", role: .destructive) {
                Task {
                    report = await call.run("gdt.remove", ["id": id, "session": Self.session])
                    await refresh()
                }
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
        }
    }

    @ViewBuilder
    private func validation(_ r: [String: Any]) -> some View {
        let valid = GMJSON.bool(r["valid"]) ?? false
        Label(valid ? "Valid" : "\(Int(r.num("errors") ?? 0)) errors, \(Int(r.num("warnings") ?? 0)) warnings",
              systemImage: valid ? "checkmark.seal.fill" : "exclamationmark.triangle.fill")
            .foregroundStyle(valid ? .green : .orange)
        ForEach(Array(GMJSON.dicts(r["issues"]).enumerated()), id: \.offset) { _, i in
            VStack(alignment: .leading) {
                Text(i.str("message") ?? "").font(.callout)
                Text("\(i.str("severity") ?? "") \(i.str("code") ?? "") at \(i.str("path") ?? "")").font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder
    private func evaluationView(_ e: [String: Any]) -> some View {
        let verdict = e.str("verdict") ?? ""
        let ok = verdict == "conforming"
        GMMetricRow {
            GMMetric(label: "Measured", value: GMFormat.n((e.num("value_mm") ?? 0) * 1000, 1), unit: "µm")
            GMMetric(label: "Allowed", value: GMFormat.n((e.num("allowed_mm") ?? e.num("tolerance_mm") ?? 0) * 1000, 0), unit: "µm")
            GMMetric(label: "Points", value: "\(Int(e.num("points") ?? 0))")
        }
        Label(verdict.replacingOccurrences(of: "_", with: " ").capitalized, systemImage: ok ? "checkmark.seal.fill" : "xmark.seal.fill")
            .foregroundStyle(ok ? .green : .red)
        if let note = e.str("note") { Text(note).font(.caption).foregroundStyle(.secondary) }
        ForEach(GMJSON.strings(e["warnings"]), id: \.self) { Text($0).font(.caption).foregroundStyle(.orange) }
    }

    private func refresh() async {
        if case .success(let v) = await GMEngine.call("gdt.model.get", ["session": Self.session]) {
            model = v as? [String: Any]
        } else {
            model = nil
        }
    }

    private func addDatum() async {
        report = await call.run("gdt.datum.add", ["label": datumLabel, "session": Self.session,
                                                  "target": ["persistent_name": datumTarget, "entity": datumEntity]])
        await refresh()
    }

    private func addDimension() async {
        let internalFeature = dimTarget.hasPrefix("hole") || dimTarget.hasPrefix("bore") || dimTarget.hasPrefix("slot")
        let reply = await call.run("gdt.dimension.add", [
            "id": dimId, "kind": dimKind, "nominal": dimNominal, "session": Self.session,
            "target": ["persistent_name": dimTarget, "entity": dimKind == "diameter" || dimKind == "radius" ? "cylinder" : "width",
                       "internal": internalFeature],
            "tolerance": ["type": "fit", "class": dimClass],
        ])
        report = reply?.obj("report") ?? reply
        await refresh()
    }

    private func addFrame() async {
        let datums: [[String: Any]] = frameDatums.split(whereSeparator: { " ,|".contains($0) }).map { ["labels": [String($0)]] }
        report = await call.run("gdt.frame.add", ["session": Self.session, "frame": [
            "id": frameId, "symbol": frameSymbol, "tolerance_mm": frameTol, "datums": datums,
            "target": ["persistent_name": frameTarget, "entity": frameEntity],
        ]])
        await refresh()
    }

    private func evaluate() async {
        let pts: [[Double]] = pointsText.split(whereSeparator: \.isNewline).map { GMJSON.parseList(String($0)) }.filter { $0.count == 3 }
        evaluation = await call.run("gdt.evaluate", ["frame_id": frameId, "points": pts, "session": Self.session])
    }
}

// MARK: - Stack-up

private struct StackupPage: View {
    struct Link: Identifiable {
        let id = UUID()
        var name: String
        var nominal: Double
        var upper: Double
        var lower: Double
        var sensitivity: Double
    }

    @State private var links: [Link] = [
        Link(name: "housing", nominal: 50, upper: 0.1, lower: -0.1, sensitivity: 1),
        Link(name: "shaft", nominal: 49.8, upper: 0.05, lower: -0.05, sensitivity: -1),
    ]
    @State private var lsl = 0.05
    @State private var usl = 0.5
    @State private var monteCarlo = true
    @State private var analysis: [String: Any]?
    @State private var call = MechCall()

    var body: some View {
        Form {
            Section {
                ForEach($links) { $l in
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            TextField("Name", text: $l.name).font(.body.weight(.semibold))
                            Picker("", selection: $l.sensitivity) {
                                Text("+1").tag(1.0)
                                Text("−1").tag(-1.0)
                            }
                            .pickerStyle(.segmented)
                            .labelsHidden()
                            .frame(width: 100)
                        }
                        HStack(spacing: 12) {
                            field("Nominal", $l.nominal)
                            field("+", $l.upper)
                            field("−", $l.lower)
                        }
                    }
                }
                .onDelete { links.remove(atOffsets: $0) }
                Button("Add contributor", systemImage: "plus") {
                    links.append(Link(name: "link\(links.count + 1)", nominal: 10, upper: 0.05, lower: -0.05, sensitivity: 1))
                }
            } header: {
                Text("Contributors")
            } footer: {
                Text("Sensitivity +1 adds to the gap, −1 subtracts. Deviations in mm.")
            }

            Section("Limits") {
                ProNumberField(label: "Lower limit", value: $lsl, unit: "mm")
                ProNumberField(label: "Upper limit", value: $usl, unit: "mm")
                Toggle("Monte Carlo", isOn: $monteCarlo)
                ProRunButton("Analyze") { await analyze() }
                    .disabled(links.isEmpty)
            }

            if let a = analysis { results(a) }
            GMError(failure: call.failure)
            GMRawJSON(value: call.raw)
        }
        .formStyle(.grouped)
    }

    private func field(_ label: LocalizedStringKey, _ v: Binding<Double>) -> some View {
        HStack(spacing: 4) {
            Text(label).foregroundStyle(.secondary).lineLimit(1).fixedSize()
            TextField("", value: v, format: .number)
                .multilineTextAlignment(.trailing)
                #if os(iOS)
                .keyboardType(.numbersAndPunctuation)
                #endif
        }
    }

    @ViewBuilder
    private func results(_ a: [String: Any]) -> some View {
        let wc = a.obj("worst_case") ?? [:]
        let rss = a.obj("rss") ?? [:]
        let mc = a.obj("monte_carlo")
        let sigma = rss.num("sigma_mm") ?? 0
        let mean = rss.num("mean_mm") ?? a.num("nominal_mm") ?? 0
        let cp = sigma > 0 ? (usl - lsl) / (6 * sigma) : nil
        let cpk = sigma > 0 ? min(usl - mean, mean - lsl) / (3 * sigma) : nil
        Section("Result") {
            GMMetricRow {
                GMMetric(label: "Nominal gap", value: GMFormat.n(a.num("nominal_mm"), 3), unit: "mm")
                GMMetric(label: "Cp", value: GMFormat.n(cp, 2))
                GMMetric(label: "Cpk", value: GMFormat.n(cpk, 2), tint: (cpk ?? 0) >= 1.33 ? .green : ((cpk ?? 0) >= 1 ? .orange : .red))
            }
        }
        Section("Worst case") {
            let within = GMJSON.bool(wc["within_limits"]) ?? false
            GMMetricRow {
                GMMetric(label: "Min", value: GMFormat.n(wc.num("min_mm"), 3), unit: "mm")
                GMMetric(label: "Max", value: GMFormat.n(wc.num("max_mm"), 3), unit: "mm")
                GMMetric(label: "± range", value: GMFormat.n(wc.num("half_range_mm"), 3), unit: "mm")
            }
            Label(within ? "Within limits" : "Outside limits", systemImage: within ? "checkmark.circle.fill" : "xmark.circle.fill")
                .foregroundStyle(within ? .green : .red)
        }
        Section("RSS (\(GMFormat.n(rss.num("z"), 0))σ)") {
            GMMetricRow {
                GMMetric(label: "Min", value: GMFormat.n(rss.num("min_mm"), 3), unit: "mm")
                GMMetric(label: "Max", value: GMFormat.n(rss.num("max_mm"), 3), unit: "mm")
                GMMetric(label: "σ", value: GMFormat.n(sigma * 1000, 1), unit: "µm")
                GMMetric(label: "Out of spec", value: GMFormat.sig(rss.num("nonconforming_ppm")), unit: "ppm")
            }
        }
        if let mc {
            Section("Monte Carlo (\(Int(mc.num("samples") ?? 0)) samples)") {
                GMMetricRow {
                    GMMetric(label: "Mean", value: GMFormat.n(mc.num("mean_mm"), 3), unit: "mm")
                    GMMetric(label: "σ", value: GMFormat.n((mc.num("sigma_mm") ?? 0) * 1000, 1), unit: "µm")
                    GMMetric(label: "Out of spec", value: GMFormat.sig(mc.num("nonconforming_ppm")), unit: "ppm")
                }
            }
        }
        Section("Contributions") {
            ForEach(Array(GMJSON.dicts(a["contributions"]).enumerated()), id: \.offset) { _, c in
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text(c.str("id") ?? "")
                        Spacer()
                        Text("RSS \(GMFormat.pct(c.num("rss_pct"), 0)), worst \(GMFormat.pct(c.num("worst_case_pct"), 0))")
                            .monospacedDigit().foregroundStyle(.secondary)
                    }
                    ProgressView(value: min(max((c.num("rss_pct") ?? 0) / 100, 0), 1))
                }
            }
        }
    }

    private func analyze() async {
        let contributors: [[String: Any]] = links.map {
            ["id": $0.name, "nominal": $0.nominal, "upper": $0.upper, "lower": $0.lower,
             "variable": ["type": "linear", "sensitivity": $0.sensitivity]]
        }
        analysis = await call.run("gdt.stackup.quick", [
            "contributors": contributors, "lsl_mm": lsl, "usl_mm": usl,
            "methods": monteCarlo ? ["worst_case", "rss", "monte_carlo"] : ["worst_case", "rss"],
        ])
    }
}
