import Charts
import SwiftUI

/// Tap test: record a part ringing after taps (or a synthetic bar), identify its modes, then
/// calibrate the material's Young's modulus on a beam model.
struct RealTestLabScreen: View {
    @State private var wavURL: URL?
    @State private var sourceNote: String?
    @State private var busy: String?
    @State private var sourceFailure: String?
    @State private var identify: Result<Any, ProEngine.Failure>?
    @State private var calibration: Result<Any, ProEngine.Failure>?

    // Free-free beam, defaults match the synthetic 6061 bar.
    @State private var lengthMM = 100.0
    @State private var widthMM = 20.0
    @State private var thicknessMM = 5.0
    @State private var massG = 27.0
    @State private var nu = 0.33

    var body: some View {
        Form {
            sourceSection
            modesSections
            calibrationSections
        }
        .formStyle(.grouped)
    }

    // MARK: Source

    @ViewBuilder
    private var sourceButtons: some View {
        Button {
            Task { await recordTap() }
        } label: {
            Label(busy == "record" ? "Listening..." : "Record tap (2 s)", systemImage: "mic.fill")
                .lineLimit(1)
        }
        .buttonStyle(.borderedProminent)
        .disabled(busy != nil)

        Button {
            Task { await synthesize() }
        } label: {
            Label("Synthetic bar", systemImage: "waveform")
                .lineLimit(1)
        }
        .buttonStyle(.bordered)
        .disabled(busy != nil)

        if busy != nil { ProgressView().controlSize(.small) }
    }

    private var sourceSection: some View {
        Section {
            // Side by side when they fit, stacked on a phone so the labels never wrap.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) { sourceButtons }
                VStack(alignment: .leading, spacing: 10) { sourceButtons }
            }
            if let sourceNote {
                Label(sourceNote, systemImage: "waveform.circle").foregroundStyle(.secondary)
            }
            if let sourceFailure {
                Label(sourceFailure, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
            }
        } header: {
            Text("Recording")
        } footer: {
            Text("Hold the part loosely (free-free), tap it a few times with something hard and keep the microphone close. The synthetic bar is an aluminium bar 100 x 20 x 5 mm with known modes.")
        }
    }

    private func recordTap() async {
        busy = "record"
        sourceFailure = nil
        defer { busy = nil }
        let url = RealFiles.url("tap-\(Int(Date().timeIntervalSince1970)).wav")
        do {
            let rate = try await RealTapRecorder.record(seconds: 2, to: url)
            wavURL = url
            sourceNote = "Microphone, 2 s at \(Int(rate)) Hz"
            await runIdentify()
        } catch {
            sourceFailure = error.localizedDescription
        }
    }

    private func synthesize() async {
        busy = "synth"
        sourceFailure = nil
        defer { busy = nil }
        let url = RealFiles.url("synthetic-bar.wav")
        switch await RealEngine.run("test.synth", ["path": url.path]) {
        case .success(let v):
            let r = v as? [String: Any] ?? [:]
            wavURL = url
            sourceNote = "Synthetic bar, \(r.num("hits").map { Int($0) } ?? 5) taps, \(RealFormat.fixed(r.num("seconds"), 1)) s"
            await runIdentify()
        case .failure(let f):
            sourceFailure = f.message
        }
    }

    private func runIdentify() async {
        guard let wavURL else { return }
        calibration = nil
        identify = await RealEngine.run("test.identify", ["wav": wavURL.path])
    }

    // MARK: Modes

    private var identified: [String: Any]? {
        if case .success(let v)? = identify { return v as? [String: Any] }
        return nil
    }

    private var modes: [[String: Any]] { (identified?.arr("modes") ?? []).realObjects }

    @ViewBuilder private var modesSections: some View {
        if case .failure(let f)? = identify {
            Section("Modes") { RealFailureLabel(failure: f) }
        }
        if let r = identified {
            let q = r.obj("quality") ?? [:]
            Section("Modes") {
                RealStats {
                    RealStat(label: "Quality", value: (q.str("grade") ?? "n/a").capitalized)
                    RealStat(label: "Taps kept", value: "\(Int(q.num("hits_kept") ?? 0))")
                    RealStat(label: "Lowest SNR", value: RealFormat.fixed(q.num("min_snr_db"), 1), unit: "dB")
                }
                ForEach(Array(modes.enumerated()), id: \.offset) { _, m in
                    HStack(alignment: .firstTextBaseline) {
                        Text("Mode \(Int(m.num("order") ?? 0))").foregroundStyle(.secondary)
                        Spacer()
                        VStack(alignment: .trailing, spacing: 2) {
                            Text("\(RealFormat.fixed(m.num("f_hz"), 1)) Hz")
                                .font(.title3.weight(.semibold).monospacedDigit())
                            Text("zeta \(RealFormat.sig(m.num("zeta"), 3)), +/- \(RealFormat.sig(m.num("sigma_hz"), 2)) Hz")
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                if modes.isEmpty {
                    Text("No mode found. Tap harder or closer to the microphone.").foregroundStyle(.secondary)
                }
                ForEach((r.arr("warnings") ?? []).compactMap { $0 as? String }, id: \.self) { w in
                    Label(w, systemImage: "exclamationmark.triangle").foregroundStyle(.orange).font(.callout)
                }
            }
            if !modes.isEmpty || spectrum(r) != nil {
                Section("Spectrum") {
                    spectrumChart(r).frame(height: 180)
                }
            }
            Section { RealRawReply(value: r) }
        }
    }

    /// A spectrum when the reply carries one ({f_hz: [], db: []}), else nil.
    private func spectrum(_ r: [String: Any]) -> [(f: Double, db: Double)]? {
        guard let s = r.obj("spectrum") else { return nil }
        let f = (s.arr("f_hz") ?? []).realDoubles
        let db = (s.arr("db") ?? s.arr("magnitude_db") ?? []).realDoubles
        guard !f.isEmpty, f.count == db.count else { return nil }
        return zip(f, db).map { (f: $0, db: $1) }
    }

    @ViewBuilder private func spectrumChart(_ r: [String: Any]) -> some View {
        if let s = spectrum(r) {
            Chart(Array(s.enumerated()), id: \.offset) { _, p in
                LineMark(x: .value("Frequency", p.f), y: .value("Level", p.db))
            }
            .chartXAxisLabel("Hz")
            .chartYAxisLabel("dB")
        } else {
            // Identified modes as lines at their frequency, height = SNR.
            Chart(Array(modes.enumerated()), id: \.offset) { _, m in
                BarMark(x: .value("Frequency", m.num("f_hz") ?? 0),
                        yStart: .value("SNR", 0),
                        yEnd: .value("SNR", m.num("snr_db") ?? 0),
                        width: .fixed(3))
                    .annotation(position: .top) {
                        Text("\(RealFormat.fixed(m.num("f_hz"), 0))").font(.caption2.monospacedDigit())
                    }
            }
            .chartXAxisLabel("Hz")
            .chartYAxisLabel("SNR (dB)")
        }
    }

    // MARK: Calibration

    @ViewBuilder private var calibrationSections: some View {
        if !modes.isEmpty {
            Section {
                ProNumberField(label: "Length", value: $lengthMM, unit: "mm")
                ProNumberField(label: "Width", value: $widthMM, unit: "mm")
                ProNumberField(label: "Thickness", value: $thicknessMM, unit: "mm")
                ProNumberField(label: "Mass", value: $massG, unit: "g")
                ProNumberField(label: "Poisson ratio", value: $nu)
                ProRunButton("Calibrate") { await calibrate() }
            } header: {
                Text("Beam")
            } footer: {
                Text("Free-free rectangular beam. The fit adjusts Young's modulus until the beam model rings at the measured frequencies.")
            }
            calibrationResult
        }
    }

    @ViewBuilder private var calibrationResult: some View {
        switch calibration {
        case .none:
            EmptyView()
        case .failure(let f)?:
            Section("Calibrated material") { RealFailureLabel(failure: f) }
        case .success(let v)?:
            let r = v as? [String: Any] ?? [:]
            let params = (r.arr("params") ?? []).realObjects
            let e = params.first { $0.str("name") == "e_gpa" } ?? [:]
            let g = params.first { $0.str("name") == "g_gpa" }
            let ci = (e.arr("interval95") ?? []).realDoubles
            Section("Calibrated material") {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Young's modulus").font(.caption).foregroundStyle(.secondary)
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(RealFormat.fixed(e.num("value"), 2))
                            .font(.system(size: 40, weight: .semibold).monospacedDigit())
                        Text("GPa").font(.title3).foregroundStyle(.secondary)
                        Text("+/- \(RealFormat.sig(e.num("sigma"), 2))").foregroundStyle(.secondary)
                    }
                }
                .padding(.vertical, 4)
                if ci.count == 2 {
                    LabeledContent("95 % interval", value: "\(RealFormat.fixed(ci[0], 2)) to \(RealFormat.fixed(ci[1], 2)) GPa")
                }
                if let g {
                    LabeledContent("Shear modulus", value: "\(RealFormat.fixed(g.num("value"), 2)) GPa")
                }
                if let astm = r.obj("astm_e1876") {
                    LabeledContent("ASTM E1876 check",
                                   value: "\(RealFormat.fixed(astm.num("e_gpa"), 2)) GPa (\(RealFormat.fixed(astm.num("delta_pct"), 2)) %)")
                }
                RealStats {
                    RealStat(label: "Error before", value: RealFormat.fixed(r.num("rms_pct_before"), 2), unit: "%")
                    RealStat(label: "Error after", value: RealFormat.fixed(r.num("rms_pct_after"), 4), unit: "%")
                    RealStat(label: "Converged", value: (r["converged"] as? Bool) == true ? "Yes" : "No")
                }
                if let model = r.str("model") {
                    Text(model).font(.caption).foregroundStyle(.secondary)
                }
                RealRawReply(value: v)
            }
        }
    }

    private func calibrate() async {
        let measured: [[String: Any]] = modes.compactMap { m in
            guard let order = m.num("order"), let f = m.num("f_hz") else { return nil }
            return ["order": Int(order), "f_hz": f, "sigma_hz": max(m.num("sigma_hz") ?? 0.5, 0.01)]
        }
        let params: [String: Any] = [
            "model": ["type": "beam", "support": "free", "length_mm": lengthMM, "width_mm": widthMM,
                      "thickness_mm": thicknessMM, "mass_g": massG, "nu": nu],
            "params": [["name": "e_gpa", "initial": 10]],
            "modes": measured,
        ]
        calibration = await RealEngine.run("test.calibrate", params)
    }
}
