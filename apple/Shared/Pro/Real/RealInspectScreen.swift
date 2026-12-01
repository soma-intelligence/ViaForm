import SwiftUI

/// Inspection loop: machine profile, witness part, check, scan import, scale, alignment,
/// deviation, caliper readings, verdict, report, then the compensation the printer needs.
struct RealInspectScreen: View {
    private static let session = "pro-inspect"
    private static let profileID = "pro-profile"
    private static let checkID = "pro-check"
    private static let part = "witness-m"

    private struct Step: Identifiable {
        let id: String
        let title: LocalizedStringKey
        let command: String
    }

    private let steps: [Step] = [
        Step(id: "profile", title: "Machine profile", command: "inspect.compensate.profile.new"),
        Step(id: "witness", title: "Witness part", command: "inspect.compensate.artifact.generate"),
        Step(id: "check", title: "New check", command: "inspect.check.new"),
        Step(id: "import", title: "Import the scan", command: "inspect.scan.import"),
        Step(id: "scale", title: "Solve the scale", command: "inspect.scale.solve"),
        Step(id: "align", title: "Align to the model", command: "inspect.align"),
        Step(id: "deviation", title: "Deviation map", command: "inspect.deviation"),
        Step(id: "feature", title: "Fit the top face", command: "inspect.feature.fit"),
        Step(id: "measures", title: "Caliper readings", command: "inspect.measure.add x3"),
        Step(id: "judge", title: "Judge", command: "inspect.judge"),
        Step(id: "report", title: "Report", command: "inspect.report"),
        Step(id: "record", title: "Inspection record", command: "inspect.record"),
        Step(id: "compfit", title: "Fit the compensation", command: "inspect.compensate.profile.fit"),
        Step(id: "preview", title: "Preview the compensation", command: "inspect.compensate.preview"),
    ]

    @State private var flow = RealFlow()
    @State private var runningAll = false
    @State private var importing = false
    @State private var scanFile: URL?

    @State private var vendor = "Bambu Lab"
    @State private var model = "A1"
    @State private var material = "PETG"
    @State private var lx = 100.05
    @State private var wy = 16.70
    @State private var tz = 4.02
    @State private var uncertainty = 0.01

    private var witnessURL: URL { RealFiles.url("witness-inspect.obj") }

    var body: some View {
        Form {
            setupSection
            readingsSection
            stepsSection
            verdictSection
            compensationSection
            rawSection
        }
        .formStyle(.grouped)
        .fileImporter(isPresented: $importing, allowedContentTypes: RealScanScreen.meshTypes) { result in
            if case .success(let picked) = result { copyScan(picked) }
        }
    }

    // MARK: Setup

    private var setupSection: some View {
        Section {
            LabeledContent("Vendor") {
                TextField("Machine vendor", text: $vendor).multilineTextAlignment(.trailing)
            }
            LabeledContent("Model") {
                TextField("Machine model", text: $model).multilineTextAlignment(.trailing)
            }
            LabeledContent("Material") {
                TextField("Material", text: $material).multilineTextAlignment(.trailing)
            }
            LabeledContent("Scan") {
                Text(scanFile?.lastPathComponent ?? "The witness mesh")
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            HStack {
                Button("Choose Scan...", systemImage: "folder") { importing = true }
                Spacer()
                if scanFile != nil {
                    Button("Use Witness", systemImage: "arrow.uturn.backward") { scanFile = nil }
                }
            }
            .buttonStyle(.borderless)
        } header: {
            Text("Setup")
        } footer: {
            Text("Print the witness part, scan it, read three dimensions with a caliper, and the loop tells you whether the print conforms and how to scale the next one. Without a real scan the witness mesh stands in.")
        }
    }

    private func copyScan(_ picked: URL) {
        let scoped = picked.startAccessingSecurityScopedResource()
        defer { if scoped { picked.stopAccessingSecurityScopedResource() } }
        let ext = picked.pathExtension.lowercased()
        let dest = RealFiles.url("inspect-scan.\(ext == "stl" ? "obj" : ext)")
        do {
            try? FileManager.default.removeItem(at: dest)
            if ext == "stl" {
                try RealMeshFiles.stlToOBJ(Data(contentsOf: picked)).write(to: dest, options: .atomic)
            } else {
                try FileManager.default.copyItem(at: picked, to: dest)
            }
            scanFile = dest
        } catch {
            flow.record("import", .failure(ProEngine.Failure(code: "file", message: error.localizedDescription)))
        }
    }

    // MARK: Readings

    private func nominal(_ id: String) -> Double? {
        let chars = (flow.value("witness")?.arr("characteristics") ?? []).realObjects
        return chars.first { $0.str("id") == id }?.num("nominal_mm")
    }

    private var readingsSection: some View {
        Section {
            reading("LX", "Plate length", $lx)
            reading("WY", "Plate width", $wy)
            reading("TZ", "Plate thickness", $tz)
            ProNumberField(label: "Caliper uncertainty", value: $uncertainty, unit: "mm")
        } header: {
            Text("Caliper readings")
        } footer: {
            Text("Standard uncertainty of one reading. The verdict uses the expanded interval (k = 2) against the profile tolerance.")
        }
    }

    private func reading(_ id: String, _ label: LocalizedStringKey, _ value: Binding<Double>) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            ProNumberField(label: label, value: value, unit: "mm")
            if let n = nominal(id) {
                Text("\(id), nominal \(RealFormat.fixed(n, 3)) mm").font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    // MARK: Steps

    private var stepsSection: some View {
        Section {
            ForEach(Array(steps.enumerated()), id: \.element.id) { i, step in
                RealStepRow(index: i + 1, title: step.title, command: step.command,
                            summary: flow.value(step.id).map { summary(step.id, $0) },
                            failure: flow.failure(step.id),
                            isDone: flow.done(step.id),
                            isRunning: flow.running == step.id || (step.id == "measures" && flow.running?.hasPrefix("m-") == true),
                            isEnabled: true) {
                    await run(step.id)
                }
            }
        } header: {
            HStack {
                Text("Flow")
                Spacer()
                Button("Start over") { Task { await startOver() } }
                    .disabled(runningAll || flow.running != nil)
                    .textCase(nil)
                    .buttonStyle(.borderless)
                Button(runningAll ? "Running..." : "Run all") { Task { await runAll() } }
                    .disabled(runningAll || flow.running != nil)
                    .textCase(nil)
                    .buttonStyle(.borderless)
            }
        }
    }

    private func startOver() async {
        _ = await RealEngine.run("inspect.reset", ["session": Self.session])
        flow.clear()
    }

    private func runAll() async {
        runningAll = true
        defer { runningAll = false }
        for step in steps where !flow.done(step.id) {
            await run(step.id)
            if flow.failure(step.id) != nil { break }
        }
    }

    private func run(_ key: String) async {
        if key == "measures" {
            await runMeasures()
            return
        }
        guard let step = steps.first(where: { $0.id == key }) else { return }
        var p = params(key)
        p["session"] = Self.session
        await flow.run(key, step.command, p)
    }

    private func runMeasures() async {
        var replies: [Any] = []
        let readings: [(String, Double)] = [("LX", lx), ("WY", wy), ("TZ", tz)]
        for (id, value) in readings {
            let p: [String: Any] = [
                "session": Self.session, "check_id": Self.checkID, "characteristic": id,
                "value_mm": value, "uncertainty_mm": uncertainty,
                "instrument": ["id": "caliper-1", "kind": "manual_entry"],
            ]
            guard let v = await flow.run("m-\(id)", "inspect.measure.add", p) else {
                if let f = flow.failure("m-\(id)") { flow.record("measures", .failure(f)) }
                return
            }
            replies.append(v)
        }
        flow.record("measures", .success(replies))
    }

    private func params(_ key: String) -> [String: Any] {
        let check = ["check_id": Self.checkID]
        switch key {
        case "profile":
            return ["id": Self.profileID, "machine": ["vendor": vendor, "model": model], "material": ["family": material]]
        case "witness":
            return ["profile_id": Self.profileID, "size": "m", "path": witnessURL.path]
        case "check":
            return ["part": Self.part, "revision": "r1", "profile_id": Self.profileID, "check_id": Self.checkID]
        case "import":
            return ["check_id": Self.checkID, "path": (scanFile ?? witnessURL).path, "source": "external"]
        case "scale":
            return ["check_id": Self.checkID, "method": "known_length", "known_length_mm": 100,
                    "scan_points": [[-50, 0, 0], [50, 0, 0]]]
        case "feature":
            return ["check_id": Self.checkID, "face": "top", "kind": "plane"]
        case "judge":
            return ["check_id": Self.checkID, "tolerances": "profile_default"]
        case "record":
            return ["check_id": Self.checkID, "share": false]
        case "compfit":
            return ["profile_id": Self.profileID, "checks": [Self.checkID], "model": "scale"]
        case "preview":
            return ["profile_id": Self.profileID, "part": Self.part]
        default:
            return check
        }
    }

    private func summary(_ key: String, _ v: [String: Any]) -> String {
        switch key {
        case "profile":
            let m = v.obj("machine") ?? [:]
            return "\(m.str("vendor") ?? "") \(m.str("model") ?? ""), \(v.obj("material")?.str("family") ?? ""), tolerance +/- \(RealFormat.fixed(v.num("default_tolerance_mm"), 2)) mm"
        case "witness":
            let size = v.obj("bbox_mm")?.arr("size")
            return "\(RealFormat.vector(size)) mm, \((v.arr("characteristics") ?? []).count) characteristics"
        case "check":
            return "\(Int(v.num("vertices") ?? 0)) vertices, \((v.arr("regions") ?? []).count) regions, \((v.arr("characteristics") ?? []).count) characteristics"
        case "import":
            return "\(Int(v.num("vertices") ?? 0)) vertices, scanner uncertainty \(RealFormat.fixed(v.num("u_mm"), 3)) mm"
        case "scale":
            let ok = (v["accepted"] as? Bool) == true
            return "\(ok ? "Accepted" : "Rejected"), factor \(RealFormat.fixed(v.num("factor"), 5)), +/- \(RealFormat.sig(v.num("u_mm_per_100mm"), 2)) mm per 100 mm"
        case "align":
            return "RMS \(RealFormat.fixed(v.num("rms_mm"), 3)) mm, rotation \(RealFormat.fixed(v.num("rotation_deg"), 2)) deg, \(Int(v.num("points") ?? 0)) points"
        case "deviation":
            let s = v.obj("stats") ?? [:]
            return "RMS \(RealFormat.fixed(s.num("rms_mm"), 3)), p95 \(RealFormat.fixed(s.num("p95_abs_mm"), 3)), max \(RealFormat.fixed(s.num("max_mm"), 3)) mm"
        case "feature":
            return "\(v.str("kind") ?? "plane"), form \(RealFormat.fixed(v.num("form_mm"), 3)) mm on \(Int(v.num("points") ?? 0)) points"
        case "judge":
            return "Verdict: \(verdictText(v.str("verdict")))"
        case "report":
            let r = v.obj("report") ?? [:]
            return "Report \(r.str("created_utc") ?? "ready")"
        case "record":
            return "Record \(RealFormat.shortHash(v.str("fingerprint")))"
        case "compfit":
            let s = (v.obj("slicer")?.arr("scale") ?? []).realDoubles
            return "Slicer scale \(s.map { RealFormat.fixed($0, 4) }.joined(separator: " / "))"
        case "preview":
            return "Compensated size \(RealFormat.vector(v.obj("compensated_bbox_mm")?.arr("size"), 2)) mm"
        default:
            return ""
        }
    }

    /// The measures step stores a list, not an object.
    private var measureReplies: [[String: Any]] {
        if case .success(let v)? = flow.results["measures"] { return (v as? [Any] ?? []).realObjects }
        return []
    }

    private func verdictText(_ v: String?) -> String {
        switch v {
        case "conforming": "Conforming"
        case "nonconforming", "non_conforming": "Not conforming"
        case let s?: s.replacingOccurrences(of: "_", with: " ").capitalized
        case nil: "n/a"
        }
    }

    // MARK: Results

    @ViewBuilder private var verdictSection: some View {
        if !measureReplies.isEmpty && flow.value("judge") == nil {
            Section("Readings") {
                ForEach(Array(measureReplies.enumerated()), id: \.offset) { _, m in
                    LabeledContent(m.str("characteristic") ?? "") {
                        Text("\(RealFormat.fixed(m.num("measured_mm"), 3)) mm (\(signed(m.num("error_mm"))) mm)")
                            .monospacedDigit()
                    }
                }
            }
        }
        if let j = flow.value("judge") {
            let verdict = j.str("verdict")
            let ok = verdict == "conforming"
            Section("Verdict") {
                Label(verdictText(verdict), systemImage: ok ? "checkmark.seal.fill" : "xmark.seal.fill")
                    .font(.title.weight(.semibold))
                    .foregroundStyle(ok ? .green : .red)
                    .padding(.vertical, 4)
                ForEach(Array((j.arr("characteristics") ?? []).realObjects.enumerated()), id: \.offset) { _, c in
                    let cOK = c.str("verdict") == "conforming"
                    HStack(alignment: .firstTextBaseline) {
                        Image(systemName: cOK ? "checkmark.circle.fill" : "xmark.circle.fill")
                            .foregroundStyle(cOK ? .green : .red)
                        Text(c.str("id") ?? "").font(.body.monospaced())
                        Spacer()
                        VStack(alignment: .trailing, spacing: 2) {
                            Text("\(RealFormat.fixed(c.num("measured"), 3)) mm").font(.title3.weight(.semibold).monospacedDigit())
                            Text("nominal \(RealFormat.fixed(c.num("nominal"), 3)), limits \(signed(c.num("lower"))) / \(signed(c.num("upper")))")
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                if let rule = j.str("decision_rule") {
                    Text("Decision rule: \(rule)").font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }

    @ViewBuilder private var compensationSection: some View {
        if let fit = flow.value("compfit") {
            let s = (fit.obj("slicer")?.arr("scale") ?? []).realDoubles
            let before = fit.obj("error_before_mm") ?? [:]
            Section {
                if s.count == 3 {
                    RealStats {
                        RealStat(label: "Scale X", value: RealFormat.fixed(s[0] * 100, 2), unit: "%")
                        RealStat(label: "Scale Y", value: RealFormat.fixed(s[1] * 100, 2), unit: "%")
                        RealStat(label: "Scale Z", value: RealFormat.fixed(s[2] * 100, 2), unit: "%")
                    }
                }
                LabeledContent("Error before", value: "max \(RealFormat.fixed(before.num("max"), 3)) mm, mean \(RealFormat.fixed(before.num("mean"), 3)) mm")
                LabeledContent("Expected after", value: "\(RealFormat.fixed(fit.num("expected_error_after_mm"), 3)) mm")
                if let p = flow.value("preview") {
                    let pred = p.obj("predicted_without_compensation_mm") ?? [:]
                    LabeledContent("Without compensation", value: "max \(RealFormat.fixed(pred.num("max_abs"), 3)) mm")
                    LabeledContent("Compensated part", value: "\(RealFormat.vector(p.obj("compensated_bbox_mm")?.arr("size"), 2)) mm")
                }
            } header: {
                Text("Compensation")
            } footer: {
                Text("Enter these scale factors in the slicer for the next print of this machine and material.")
            }
        }
    }

    @ViewBuilder private var rawSection: some View {
        let replies = steps.compactMap { s -> (String, Any)? in
            guard case .success(let v)? = flow.results[s.id] else { return nil }
            return (s.command, v)
        }
        if !replies.isEmpty {
            Section {
                DisclosureGroup("Raw replies") {
                    ForEach(replies, id: \.0) { command, value in
                        RealRawReply(value: value, title: LocalizedStringKey(command))
                    }
                }
            }
        }
    }

    private func signed(_ x: Double?) -> String {
        guard let x else { return "n/a" }
        return (x >= 0 ? "+" : "") + RealFormat.fixed(x, 3)
    }
}
