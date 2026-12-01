import Foundation
import SceneKit
import SwiftUI

/// The Fluid workspace for `--selftest`: the engine's templates, the case the model builds and
/// its validate and estimate round trip (with the compressibility warning of a fast rotor), the
/// prop5 comparison preset, a tiny run that starts, reports progress and is cancelled, and the
/// results view, 3D slice and Listen sound built from the stored small result. Seconds, not
/// minutes: the tiny case is a 40 mm rotor on 6 cells per diameter.
@MainActor
enum FluidSelfTest {
    static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []

        // Templates.
        let t = FluidEngine.templates()
        let names = Set(t.map(\.name))
        out.append((names.isSuperset(of: ["propeller_bench", "external_aero", "channel", "cooling"]),
                    "fluid templates load (\(t.map(\.name).joined(separator: ", ")))"))

        // The model's case, validated and estimated through the bridge.
        let m = FluidModel()
        var s = FluidSetup()
        s.rpm = 9000
        m.setup = s
        switch m.buildCases(m.setup) {
        case .success(let cs):
            let c = cs.first ?? [:]
            let planes = (c["probes"] as? [[String: Any]] ?? []).filter { ($0["type"] as? String) == "plane" }
            out.append((cs.count == 1 && !planes.isEmpty, "fluid propeller case built with a mid-plane slice (\(planes.count) plane)"))
            let v = FluidEngine.validate(c)
            let e = FluidEngine.estimate(c)
            if case .success(let vv) = v, case .success(let ee) = e {
                out.append((vv.ok && vv.errors.isEmpty && ee.cells > 0 && ee.wallCPU > 0 && ee.memoryCPU > 0,
                            "fluid validate and estimate round trip (\(ee.cells) cells, CPU \(readableDuration(ee.wallCPU)), \(FluidText.gb(ee.memoryCPU)), backend \(ee.backend))"))
            } else {
                out.append((false, "fluid validate and estimate round trip (\(v), \(e))"))
            }
        case .failure(let f):
            out.append((false, "fluid propeller case built (\(f.message))"))
        }

        // A fast rotor: the compressibility warning reaches the model's inline list.
        var fast = FluidSetup()
        fast.rpm = 32_000
        m.setup = fast
        m.refresh()
        let deadline = Date().addingTimeInterval(20)
        while m.checking && Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        let comp = m.warnings.first { $0.code == "compressibility" }
        out.append((comp != nil && m.errors.isEmpty && m.readiness == nil,
                    "fluid tip Mach above 0.3 shows the compressibility warning inline (\(comp?.message ?? m.warnings.map(\.code).joined(separator: ",")))"))
        // A bad value: an inline error with its code, and Run off.
        var bad = FluidSetup()
        bad.template = .channel
        bad.heightMM = -5
        m.setup = bad
        m.refresh()
        let d2 = Date().addingTimeInterval(20)
        while m.checking && Date() < d2 { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        out.append((!m.errors.isEmpty && m.readiness != nil, "fluid bad channel height is an inline error that disables Run (\(m.errors.first.map { "\($0.code): \($0.message)" } ?? "none"))"))

        // The prop5 study preset: two cases on identical boxes.
        m.loadProp5Example()
        if case .success(let cs) = m.buildCases(m.setup), cs.count == 2 {
            let ra = ((cs[0]["bodies"] as? [[String: Any]])?.first?["motion"] as? [String: Any]).flatMap { FluidJSON.num($0["rpm"]) }
            let rb = ((cs[1]["bodies"] as? [[String: Any]])?.first?["motion"] as? [String: Any]).flatMap { FluidJSON.num($0["rpm"]) }
            let meshes = FluidModel.prop5Paths() != nil
            let size = { (c: [String: Any]) in FluidJSON.text((c["domain"] as? [String: Any])?["size"] ?? []) }
            var valid = "not validated"
            if meshes, case .success(let v) = FluidEngine.validate(cs[1]) {
                valid = v.ok ? "B valid" : "B invalid: \(v.errors.first?.message ?? "")"
            }
            out.append((ra == 10_917 && rb == 14_233 && size(cs[0]) == size(cs[1]) && (!meshes || valid == "B valid"),
                        "fluid prop5 vs 51466 preset: two cases at 10,917 and 14,233 rpm on identical boxes (meshes \(meshes ? "bundled" : "missing"), \(valid))"))
        } else {
            out.append((false, "fluid prop5 vs 51466 preset builds two cases"))
        }

        // A tiny run: starts, reports progress, is cancelled and keeps its result.
        var tiny = FluidSetup()
        tiny.diameter = 40
        tiny.autoGrid = false
        tiny.cellsPerLength = 6
        tiny.levels = 0
        tiny.acoustics = false
        tiny.length = .revolutions
        tiny.revolutions = 40
        tiny.backend = .cpu
        if case .success(let cs) = m.buildCases(tiny), let c = cs.first, case .success(let job) = FluidEngine.start(c) {
            var since = 0, steps = 0, reports = 0
            let until = Date().addingTimeInterval(30)
            while Date() < until {
                if case .success(let p) = FluidEngine.poll(job, since: since) {
                    since = p.next
                    reports += p.history.count
                    steps = p.progress?.step ?? steps
                    if steps > 0 || p.over { break }
                }
                Thread.sleep(forTimeInterval: 0.05)
            }
            FluidEngine.cancel(job)
            var state = ""
            while Date() < until {
                if case .success(let p) = FluidEngine.poll(job, since: since) { state = p.state; if p.over { break } }
                Thread.sleep(forTimeInterval: 0.05)
            }
            let res = FluidEngine.result(job)
            var kept = false
            if case .success(let r) = res { kept = r?.cancelled == true }
            FluidEngine.drop(job)
            out.append((steps > 0 && reports > 0 && state == "cancelled" && kept,
                        "fluid tiny run starts, progresses (step \(steps), \(reports) reports) and is cancelled (state \(state), result kept: \(kept))"))
        } else {
            out.append((false, "fluid tiny run starts"))
        }

        // The stored small result: loads, slice, acoustics, the 3D scene and the panels.
        guard let sample = FluidResult.bundledSample(), let c = sample.caseJSON else {
            out.append((false, "fluid stored sample result loads"))
            return out
        }
        let r = sample.result
        let slice = r.slices.first
        out.append((r.main?.thrust != nil && r.main?.power != nil && r.main?.ct != nil && slice != nil && (slice?.finiteCount ?? 0) > 100 && (slice?.maxSpeed ?? 0) > 0,
                    "fluid stored result reads loads and a slice (thrust \(r.main?.thrust.map { VFFormat.significant($0, digits: 3) } ?? "none") N, slice \(slice.map { "\($0.dims.0) x \($0.dims.1)" } ?? "none"), peak \(VFFormat.number(Double(slice?.maxSpeed ?? 0), digits: 1)) m/s)"))
        let o = r.observers.first
        out.append((o?.dba != nil && (o?.spectrumHz.count ?? 0) > 10 && o?.tones.isEmpty == false && o?.loudnessSone != nil && (o?.signal.count ?? 0) > 100,
                    "fluid stored result reads acoustics (\(r.observers.count) observers, \(o.map { VFFormat.number($0.dba ?? .nan, digits: 1) } ?? "-") dBA, \(o?.tones.count ?? 0) tones, \(o?.signal.count ?? 0) signal samples)"))
        let scene = FluidScene(theme: ViaFormTheme(mode: .light, systemIsDark: false, highContrast: false).viewportTheme)
        scene.update([FluidScene.Group(caseJSON: c, result: r)], key: "selftest")
        let root = scene.base.root
        let sliceNode = root.childNode(withName: FluidScene.sliceName, recursively: true)
        let bodyNode = root.childNode(withName: FluidScene.bodyName, recursively: true)
        let spinning = bodyNode?.childNodes.first?.hasActions == true
        out.append((sliceNode?.geometry?.firstMaterial?.diffuse.contents != nil && bodyNode != nil && spinning,
                    "fluid scene shows the spinning rotor and the textured velocity slice"))
        // Comparison: the same result twice gives zero deltas; a sweep interpolates.
        let rows = FluidCompare.rows(r, r)
        let sweep = FluidSweep([.init(rpm: 8000, thrust: 1, power: 10, dba: 70), .init(rpm: 12000, thrust: 3, power: 40, dba: 80)])
        let mid = sweep.at(thrust: 2)
        out.append((rows.first?.percent == 0 && mid.map { abs($0.rpm - 10_000) < 1e-9 && abs($0.power - 25) < 1e-9 && abs(($0.dba ?? 0) - 75) < 1e-9 } == true && sweep.at(thrust: 4) == nil,
                    "fluid comparison deltas and thrust sweep interpolation"))
        // Listen: the computed signal, resampled; and the synthesis when only spectra exist.
        if let o {
            let (snd, src) = FluidAudio.samples(o, seconds: 0.5)
            let peak = snd.reduce(0) { max($0, abs($1)) }
            var spectral = o
            spectral = FluidResult.Observer(name: o.name, position: o.position, oaspl: o.oaspl, dba: o.dba, spectrumHz: o.spectrumHz, spectrumDb: o.spectrumDb,
                                            thirdHz: o.thirdHz, thirdDb: o.thirdDb, tones: o.tones, loudnessSone: o.loudnessSone, loudnessPhon: o.loudnessPhon,
                                            sharpness: o.sharpness, tonality: o.tonality, annoyance: o.annoyance, signal: [], signalDt: nil, error: nil)
            let (syn, src2) = FluidAudio.samples(spectral, seconds: 0.2)
            let peak2 = syn.reduce(0) { max($0, abs($1)) }
            var isSignal = false
            if case .signal = src { isSignal = true }
            out.append((snd.count == 22_050 && abs(peak - 0.5) < 0.01 && isSignal && src2 == .synthesis && abs(peak2 - 0.5) < 0.01,
                        "fluid Listen plays the FW-H signal, or synthesises from tones and bands without one"))
        }
        // The results panel renders from the stored result.
        m.openedResult = r
        m.openedCase = c
        let panel = FluidResultsPane(model: m).viaFormTheme().frame(width: 360, height: 900)
        let renderer = ImageRenderer(content: panel)
        let image = renderer.cgImage
        out.append(((image?.width ?? 0) > 100 && (image?.height ?? 0) > 100, "fluid results panel renders from the stored result (\(image?.width ?? 0) x \(image?.height ?? 0))"))
        return out
    }
}
