import SwiftUI

/// Measurement records (viaform.measure/1): start from an example of a kind, edit it, validate
/// it, and convert units.
struct RealMeasureScreen: View {
    enum Kind: String, CaseIterable, Identifiable {
        case deflection_test, modal_test, scan, inspection, sensor_stream
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .deflection_test: "Deflection test"
            case .modal_test: "Modal test"
            case .scan: "Scan"
            case .inspection: "Inspection"
            case .sensor_stream: "Sensor stream"
            }
        }
        var symbol: String {
            switch self {
            case .deflection_test: "arrow.down.to.line"
            case .modal_test: "waveform.path.ecg"
            case .scan: "cube.transparent"
            case .inspection: "checkmark.seal"
            case .sensor_stream: "sensor"
            }
        }
    }

    @State private var kind: Kind = .deflection_test
    @State private var recordText = ""
    @State private var loadFailure: ProEngine.Failure?
    @State private var validation: Result<Any, ProEngine.Failure>?

    var body: some View {
        Form {
            Section {
                Picker("Kind", selection: $kind) {
                    ForEach(Kind.allCases) { k in Label(k.title, systemImage: k.symbol).tag(k) }
                }
            } header: {
                Text("Record")
            } footer: {
                Text("Every real measurement is a viaform.measure/1 record: what was measured, how, with which instrument and uncertainty, and whether it may be shared.")
            }

            Section("Example") {
                if let loadFailure { RealFailureLabel(failure: loadFailure) }
                TextEditor(text: $recordText)
                    .font(.caption.monospaced())
                    .frame(minHeight: 200, maxHeight: 360)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                HStack {
                    ProRunButton("Validate") { await validate() }
                    Button("Reload example") { Task { await loadExample() } }
                        .buttonStyle(.bordered)
                }
            }

            validationSection

            RealUnitConverter()
        }
        .formStyle(.grouped)
        .task(id: kind) { await loadExample() }
    }

    @ViewBuilder private var validationSection: some View {
        switch validation {
        case .none:
            EmptyView()
        case .failure(let f)?:
            Section("Validation") { RealFailureLabel(failure: f) }
        case .success(let v)?:
            let r = v as? [String: Any] ?? [:]
            let valid = (r["valid"] as? Bool) ?? false
            let errors = (r.arr("errors") ?? []).realObjects
            Section("Validation") {
                Label(valid ? "Valid record" : "\(errors.count) problem(s)",
                      systemImage: valid ? "checkmark.seal.fill" : "xmark.seal.fill")
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(valid ? .green : .red)
                LabeledContent("Kind", value: r.str("kind") ?? "n/a")
                LabeledContent("Fingerprint") {
                    Text(RealFormat.shortHash(r.str("fingerprint"))).font(.body.monospaced()).textSelection(.enabled)
                }
                LabeledContent("Shared with the model") {
                    Text((r["shareable"] as? Bool) == true ? "Yes" : "No, local only")
                }
                ForEach(Array(errors.enumerated()), id: \.offset) { _, e in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(e.str("path") ?? "").font(.caption.monospaced()).foregroundStyle(.secondary)
                        Text(e.str("message") ?? "").foregroundStyle(.red)
                    }
                }
                RealRawReply(value: v)
            }
        }
    }

    private func loadExample() async {
        validation = nil
        switch await RealEngine.run("measure.example", ["kind": kind.rawValue]) {
        case .success(let v):
            loadFailure = nil
            recordText = ProEngine.pretty(v)
        case .failure(let f):
            loadFailure = f
        }
    }

    private func validate() async {
        guard let obj = try? JSONSerialization.jsonObject(with: Data(recordText.utf8)) as? [String: Any] else {
            validation = .failure(ProEngine.Failure(code: "bad_json", message: "The record is not a valid JSON object."))
            return
        }
        validation = await RealEngine.run("measure.validate", ["record": obj])
    }
}

/// Unit conversion between units of one quantity (measure.units.convert).
struct RealUnitConverter: View {
    enum Quantity: String, CaseIterable, Identifiable {
        case length, force, pressure, temperature, mass, time
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .length: "Length"
            case .force: "Force"
            case .pressure: "Pressure"
            case .temperature: "Temperature"
            case .mass: "Mass"
            case .time: "Time"
            }
        }
        var units: [String] {
            switch self {
            case .length: ["mm", "cm", "m", "um", "in"]
            case .force: ["N", "kN", "lbf"]
            case .pressure: ["Pa", "kPa", "MPa", "GPa"]
            case .temperature: ["degC", "degF", "K"]
            case .mass: ["g", "kg"]
            case .time: ["s", "ms"]
            }
        }
    }

    @State private var quantity: Quantity = .length
    @State private var value: Double = 1
    @State private var from = "in"
    @State private var to = "mm"
    @State private var delta = false
    @State private var result: Result<Any, ProEngine.Failure>?

    var body: some View {
        Section("Unit converter") {
            Picker("Quantity", selection: $quantity) {
                ForEach(Quantity.allCases) { Text($0.title).tag($0) }
            }
            .onChange(of: quantity) { _, q in
                from = q.units[0]
                to = q.units.count > 1 ? q.units[1] : q.units[0]
                result = nil
            }
            ProNumberField(label: "Value", value: $value)
            Picker("From", selection: $from) {
                ForEach(quantity.units, id: \.self) { Text($0).tag($0) }
            }
            Picker("To", selection: $to) {
                ForEach(quantity.units, id: \.self) { Text($0).tag($0) }
            }
            if quantity == .temperature {
                Toggle("Temperature difference", isOn: $delta)
            }
            ProRunButton("Convert") {
                result = await RealEngine.run("measure.units.convert",
                                              ["value": value, "from": from, "to": to, "delta": delta])
            }
            switch result {
            case .none:
                EmptyView()
            case .failure(let f)?:
                RealFailureLabel(failure: f)
            case .success(let v)?:
                let r = v as? [String: Any] ?? [:]
                RealStat(label: "Result", value: RealFormat.sig(r.num("value"), 6), unit: r.str("unit") ?? to)
            }
        }
    }
}
