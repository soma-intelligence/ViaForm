import Foundation

/// A finished (or cancelled) run as the engine answers it (docs/fluid/CASE.md, Results), read
/// into what the app shows: loads per body, the velocity slices, point probes and the far-field
/// noise per observer. The raw JSON stays in `raw` for export.
struct FluidResult: Sendable {
    struct Body: Sendable, Identifiable {
        let name: String
        let thrust: Double?
        let thrustStd: Double?
        let axisTorque: Double?
        let power: Double?
        let powerStd: Double?
        let rpm: Double?
        let force: SIMD3<Double>?
        let ct: Double?
        let cp: Double?
        let fm: Double?
        let tipMach: Double?
        let tipSpeed: Double?
        let diameter: Double?
        let blades: Int?
        let drag: Double?
        let lift: Double?
        let cd: Double?
        let cl: Double?
        let reynolds: Double?
        var id: String { name }
    }

    /// One plane probe slice: `dims` points, first axis fastest, NaN in solids.
    struct Slice: Sendable {
        let name: String
        let axis: String
        let at: Double
        let origin: SIMD3<Double>
        let spacing: Double
        let dims: (Int, Int)
        let axes: (Int, Int)
        /// Velocity magnitude per point, m/s (NaN in solids).
        let speed: [Float]
        let tS: Double

        var finiteCount: Int { speed.reduce(0) { $0 + ($1.isFinite ? 1 : 0) } }
        var maxSpeed: Float { speed.filter(\.isFinite).max() ?? 0 }
    }

    struct Tone: Sendable, Identifiable {
        let harmonic: Int
        let fHz: Double
        let splDb: Double
        let amplitudePa: Double
        let phase: Double
        var id: Int { harmonic }
    }

    struct Observer: Sendable, Identifiable {
        let name: String
        let position: SIMD3<Double>?
        let oaspl: Double?
        let dba: Double?
        let spectrumHz: [Double]
        let spectrumDb: [Double]
        let thirdHz: [Double]
        let thirdDb: [Double]
        let tones: [Tone]
        let loudnessSone: Double?
        let loudnessPhon: Double?
        let sharpness: Double?
        let tonality: Double?
        let annoyance: Double?
        /// The observer's pressure history, when the run kept signals.
        let signal: [Float]
        let signalDt: Double?
        let error: String?
        var id: String { name }
    }

    struct Point: Sendable, Identifiable {
        let name: String
        let position: SIMD3<Double>
        /// Last speed, m/s, when the probe recorded velocity.
        let speed: Double?
        var id: String { name + "\(position)" }
    }

    let name: String
    let steps: Int
    let timeS: Double
    let cancelled: Bool
    let converged: Bool?
    let residual: Double?
    let bodies: [Body]
    let slices: [Slice]
    let points: [Point]
    let observers: [Observer]
    let warnings: [FluidIssue]
    let pressureDrop: Double?
    let heatW: Double?
    let outletC: Double?
    let backend: String
    let wallS: Double?
    let caseHash: String
    let bladePassingHz: Double?
    /// The load series: time and, per body, thrust and power.
    let seriesT: [Double]
    let seriesThrust: [String: [Double]]
    let seriesPower: [String: [Double]]

    nonisolated init?(_ r: [String: Any]) {
        guard r["bodies"] != nil || r["steps"] != nil else { return nil }
        name = r["name"] as? String ?? ""
        steps = FluidJSON.int(r["steps"]) ?? 0
        timeS = FluidJSON.num(r["time_s"]) ?? 0
        cancelled = r["cancelled"] as? Bool ?? false
        converged = r["converged"] as? Bool
        residual = FluidJSON.num(r["residual"])
        bodies = (r["bodies"] as? [[String: Any]] ?? []).map { b in
            let rotor = b["rotor"] as? [String: Any] ?? [:]
            return Body(name: b["name"] as? String ?? "",
                        thrust: FluidJSON.mean(b["thrust_n"]), thrustStd: FluidJSON.std(b["thrust_n"]),
                        axisTorque: FluidJSON.mean(b["axis_torque_nm"]),
                        power: FluidJSON.mean(b["power_w"]), powerStd: FluidJSON.std(b["power_w"]),
                        rpm: FluidJSON.num(b["rpm"]), force: FluidJSON.vec3(b["force_n"]),
                        ct: FluidJSON.num(rotor["ct"]), cp: FluidJSON.num(rotor["cp"]), fm: FluidJSON.num(rotor["fm"]),
                        tipMach: FluidJSON.num(rotor["tip_mach"]), tipSpeed: FluidJSON.num(rotor["tip_speed_ms"]),
                        diameter: FluidJSON.num(rotor["diameter"]), blades: FluidJSON.int(rotor["blades"]),
                        drag: FluidJSON.mean(b["drag_n"]), lift: FluidJSON.mean(b["lift_n"]),
                        cd: FluidJSON.mean(b["cd"]), cl: FluidJSON.mean(b["cl"]), reynolds: FluidJSON.num(b["reynolds"]))
        }
        var slices: [Slice] = [], points: [Point] = []
        for p in r["probes"] as? [[String: Any]] ?? [] {
            let pname = p["name"] as? String ?? ""
            if let ss = p["slices"] as? [[String: Any]] {
                for s in ss { if let sl = Self.slice(s, name: pname) { slices.append(sl) } }
            } else if let pts = p["points"] as? [Any] {
                let qs = p["quantities"] as? [String] ?? []
                let per = FluidJSON.int(p["values_per_point"]) ?? 0
                let data = FluidJSON.floats(p["data"])
                let positions = pts.compactMap(FluidJSON.vec3)
                let vel = qs.firstIndex(of: "velocity").map { i in qs[..<i].reduce(0) { $0 + ($1 == "velocity" ? 3 : 1) } }
                let lastRow = per > 0 && positions.count > 0 ? data.count / (per * positions.count) - 1 : -1
                for (k, pos) in positions.enumerated() {
                    var speed: Double?
                    if let vel, lastRow >= 0 {
                        let o = (lastRow * positions.count + k) * per + vel
                        if o + 2 < data.count {
                            let v = SIMD3<Double>(Double(data[o]), Double(data[o + 1]), Double(data[o + 2]))
                            speed = (v * v).sum().squareRoot()
                        }
                    }
                    points.append(Point(name: positions.count > 1 ? "\(pname) \(k + 1)" : pname, position: pos, speed: speed))
                }
            }
        }
        self.slices = slices
        self.points = points
        let ac = r["acoustics"] as? [String: Any]
        observers = (ac?["observers"] as? [[String: Any]] ?? []).map(Self.observer)
        bladePassingHz = (ac?["observers"] as? [[String: Any]])?.lazy.compactMap { FluidJSON.num($0["blade_passing_hz"]) }.first
            ?? FluidJSON.num((r["summary"] as? [String: Any])?["blade_passing_hz"])
        warnings = (r["warnings"] as? [Any] ?? []).compactMap(FluidIssue.init)
        pressureDrop = FluidJSON.num((r["faces"] as? [String: Any])?["pressure_drop_pa"])
        let th = r["thermal"] as? [String: Any]
        heatW = FluidJSON.mean(th?["heat_w"])
        outletC = FluidJSON.num(th?["outlet_mean_c"])
        let prov = r["provenance"] as? [String: Any] ?? [:]
        backend = prov["backend"] as? String ?? ""
        wallS = FluidJSON.num(prov["wall_s"])
        caseHash = prov["case_hash"] as? String ?? ""
        let series = r["series"] as? [String: Any] ?? [:]
        seriesT = FluidJSON.nums(series["t_s"])
        var th2: [String: [Double]] = [:], pw: [String: [Double]] = [:]
        for b in series["bodies"] as? [[String: Any]] ?? [] {
            let n = b["name"] as? String ?? ""
            let t = FluidJSON.nums(b["thrust_n"])
            th2[n] = t.isEmpty ? ((b["force_n"] as? [Any])?.compactMap { FluidJSON.vec3($0)?.z } ?? []) : t
            pw[n] = FluidJSON.nums(b["power_w"])
        }
        seriesThrust = th2
        seriesPower = pw
    }

    nonisolated private static func slice(_ s: [String: Any], name: String) -> Slice? {
        let dims = (s["dims"] as? [Any] ?? []).compactMap(FluidJSON.int)
        guard dims.count == 2, let origin = FluidJSON.vec3(s["origin"]), let sp = FluidJSON.num(s["spacing"]) else { return nil }
        let names = (s["axes"] as? [String] ?? ["x", "z"]).map { ["x": 0, "y": 1, "z": 2][$0] ?? 0 }
        let v = FluidJSON.floats(s["velocity"])
        let n = dims[0] * dims[1]
        var speed = [Float](repeating: .nan, count: n)
        if v.count >= 3 * n {
            for i in 0..<n {
                let a = v[3 * i], b = v[3 * i + 1], c = v[3 * i + 2]
                speed[i] = (a * a + b * b + c * c).squareRoot()
            }
        } else {
            return nil
        }
        return Slice(name: name, axis: s["axis"] as? String ?? "y", at: FluidJSON.num(s["at"]) ?? 0, origin: origin, spacing: sp,
                     dims: (dims[0], dims[1]), axes: (names.first ?? 0, names.count > 1 ? names[1] : 2), speed: speed,
                     tS: FluidJSON.num(s["t_s"]) ?? 0)
    }

    nonisolated private static func observer(_ o: [String: Any]) -> Observer {
        let sp = o["spectrum"] as? [String: Any] ?? [:]
        let to = o["third_octaves"] as? [String: Any] ?? [:]
        let ps = o["psychoacoustics"] as? [String: Any] ?? [:]
        let sig = o["signal"] as? [String: Any]
        return Observer(
            name: o["name"] as? String ?? "",
            position: FluidJSON.vec3(o["position"]),
            oaspl: FluidJSON.num(o["oaspl_db"]), dba: FluidJSON.num(o["dba"]),
            spectrumHz: FluidJSON.nums(sp["f_hz"]), spectrumDb: FluidJSON.nums(sp["level_db"]),
            thirdHz: FluidJSON.nums(to["centre_hz"]), thirdDb: FluidJSON.nums(to["level_db"]),
            tones: (o["tones"] as? [[String: Any]] ?? []).map { t in
                Tone(harmonic: FluidJSON.int(t["harmonic"]) ?? 0, fHz: FluidJSON.num(t["f_hz"]) ?? 0, splDb: FluidJSON.num(t["spl_db"]) ?? .nan,
                     amplitudePa: FluidJSON.num(t["amplitude_pa"]) ?? 0, phase: FluidJSON.num(t["phase_rad"]) ?? 0)
            },
            loudnessSone: FluidJSON.num(ps["loudness_sone"]), loudnessPhon: FluidJSON.num(ps["loudness_phon"]),
            sharpness: FluidJSON.num(ps["sharpness_acum"]), tonality: FluidJSON.num(ps["tonality_tu"]),
            annoyance: FluidJSON.num(ps["annoyance"]),
            signal: FluidJSON.floats(sig?["pressure_pa"]), signalDt: FluidJSON.num(sig?["dt_s"]),
            error: o["error"] as? String)
    }

    /// The first body with loads (the rotor of a bench).
    var main: Body? { bodies.first }
    /// The loudest observer by dB(A).
    var loudest: Observer? { observers.filter { $0.dba != nil }.max { ($0.dba ?? 0) < ($1.dba ?? 0) } ?? observers.first }

    /// The stored small result the self test and the `--fluid-sample-result` launch flag show
    /// (a 60 mm two-blade test rotor at 12,000 rpm, 16 cells per diameter, 3 revolutions, run
    /// with the engine of 2026-11-29), with the case it came from.
    nonisolated static func bundledSample() -> (caseJSON: [String: Any]?, result: FluidResult)? {
        guard let url = Bundle.main.url(forResource: "FluidSampleResult", withExtension: "json"),
              let d = try? Data(contentsOf: url),
              let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
              let r = FluidResult((o["result"] as? [String: Any]) ?? o) else { return nil }
        return (o["case"] as? [String: Any], r)
    }
}

/// Deltas of B against A for the comparison table.
enum FluidCompare {
    struct Row: Identifiable, Equatable {
        let label: String
        let unit: String
        let a: Double?
        let b: Double?
        var id: String { label }
        var delta: Double? { (a != nil && b != nil) ? b! - a! : nil }
        var percent: Double? { (a != nil && b != nil && abs(a!) > 1e-12) ? (b! - a!) / abs(a!) * 100 : nil }
    }

    static func rows(_ a: FluidResult?, _ b: FluidResult?) -> [Row] {
        let ma = a?.main, mb = b?.main
        return [
            Row(label: String(localized: "Thrust"), unit: "N", a: ma?.thrust, b: mb?.thrust),
            Row(label: String(localized: "Shaft power"), unit: "W", a: ma?.power, b: mb?.power),
            Row(label: String(localized: "Torque"), unit: "N m", a: ma?.axisTorque.map { -$0 }, b: mb?.axisTorque.map { -$0 }),
            Row(label: String(localized: "Figure of merit"), unit: "", a: ma?.fm, b: mb?.fm),
            Row(label: String(localized: "Loudest observer"), unit: "dBA", a: a?.loudest?.dba, b: b?.loudest?.dba),
            Row(label: String(localized: "Loudness"), unit: "sone", a: a?.loudest?.loudnessSone, b: b?.loudest?.loudnessSone),
        ]
    }
}

/// An rpm sweep of one propeller read as curves of thrust: power and dB(A) at any thrust inside
/// the swept range, by linear interpolation between the runs (the facade has no sweep op; the
/// app runs one job per rpm, `FluidModel.startSweep`).
struct FluidSweep: Equatable, Sendable {
    struct Point: Equatable, Sendable {
        let rpm: Double
        let thrust: Double
        let power: Double
        let dba: Double?
    }

    var points: [Point]

    init(_ points: [Point]) { self.points = points.filter { $0.thrust.isFinite && $0.power.isFinite }.sorted { $0.thrust < $1.thrust } }

    var thrustRange: ClosedRange<Double>? {
        guard let lo = points.first?.thrust, let hi = points.last?.thrust, hi > lo else { return nil }
        return lo...hi
    }

    /// rpm, power and dB(A) at thrust `t`, nil outside the swept range.
    func at(thrust t: Double) -> (rpm: Double, power: Double, dba: Double?)? {
        guard let r = thrustRange, r.contains(t) else { return nil }
        for (a, b) in zip(points, points.dropFirst()) where t >= a.thrust && t <= b.thrust {
            let f = b.thrust > a.thrust ? (t - a.thrust) / (b.thrust - a.thrust) : 0
            let dba: Double? = (a.dba != nil && b.dba != nil) ? a.dba! + f * (b.dba! - a.dba!) : nil
            return (a.rpm + f * (b.rpm - a.rpm), a.power + f * (b.power - a.power), dba)
        }
        return nil
    }
}
