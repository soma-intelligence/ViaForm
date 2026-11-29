import Foundation
import Observation
import simd

/// What the Fluid workspace is set up to run: a template of the engine (propeller bench,
/// external aero, channel, cooling) with the part, fluid, motion, grid, observers, run length and
/// backend the reader picked. Turned into one or two engine cases by `FluidModel.buildCases`.
struct FluidSetup: Equatable, Sendable {
    enum Template: String, CaseIterable, Identifiable, Sendable {
        case propellerBench = "propeller_bench"
        case externalAero = "external_aero"
        case channel
        case cooling
        var id: String { rawValue }

        var title: String {
            switch self {
            case .propellerBench: String(localized: "Propeller bench")
            case .externalAero: String(localized: "External aero")
            case .channel: String(localized: "Channel")
            case .cooling: String(localized: "Cooling")
            }
        }

        var symbol: String {
            switch self {
            case .propellerBench: "fan"
            case .externalAero: "wind"
            case .channel: "water.waves"
            case .cooling: "thermometer.medium"
            }
        }

        /// The template takes a part (a mesh or primitive body).
        var takesPart: Bool { self == .propellerBench || self == .externalAero }
    }

    /// Where the body's geometry comes from.
    enum Source: Equatable, Hashable, Sendable {
        /// The template's own body (a pitched-plate test rotor, a 50 mm sphere).
        case builtIn
        /// A body of the open design, by name.
        case body(String)
        /// An STL file on disk (copied into the app's caches when imported).
        case file(String)
    }

    enum FluidKind: String, CaseIterable, Identifiable, Sendable {
        case air, water, custom
        var id: String { rawValue }
        var title: String {
            switch self {
            case .air: String(localized: "Air")
            case .water: String(localized: "Water")
            case .custom: String(localized: "Custom")
            }
        }
    }

    enum Axis: String, CaseIterable, Identifiable, Sendable {
        case x, y, z
        var id: String { rawValue }
        var vector: [Double] { self == .x ? [1, 0, 0] : (self == .y ? [0, 1, 0] : [0, 0, 1]) }
        var title: String { rawValue.uppercased() }
    }

    enum Length: String, CaseIterable, Identifiable, Sendable {
        case auto, revolutions, seconds
        var id: String { rawValue }
        var title: String {
            switch self {
            case .auto: String(localized: "Auto")
            case .revolutions: String(localized: "Revolutions")
            case .seconds: String(localized: "Seconds")
            }
        }
    }

    enum Backend: String, CaseIterable, Identifiable, Sendable {
        case auto, gpu, cpu
        var id: String { rawValue }
        var title: String { self == .auto ? String(localized: "Auto") : rawValue.uppercased() }
    }

    enum ChannelKind: String, CaseIterable, Identifiable, Sendable {
        case plates, duct, pipe
        var id: String { rawValue }
        var title: String {
            switch self {
            case .plates: String(localized: "Plates")
            case .duct: String(localized: "Duct")
            case .pipe: String(localized: "Pipe")
            }
        }
    }

    /// The second propeller of a comparison.
    struct Prop: Equatable, Sendable {
        var name = "propeller B"
        var source: Source = .builtIn
        var rpm = 6000.0
        var blades = 3.0
    }

    var template: Template = .propellerBench
    var name = "propeller A"
    var source: Source = .builtIn
    var fluid: FluidKind = .air
    var temperatureC = 20.0
    var customRho = 1.2
    var customNu = 1.5e-5
    var customC = 343.0

    // Motion: a rotor's speed, axis and size, or the free stream of a tunnel.
    var rpm = 6000.0
    var axis: Axis = .z
    var diameter = 127.0
    var blades = 2.0
    var velocity = 10.0
    var direction: Axis = .x

    // Channel and cooling.
    var channelKind: ChannelKind = .plates
    var lengthMM = 200.0
    var heightMM = 20.0
    var meanVelocity = 0.05
    var blockC = 60.0
    var inletC = 25.0
    var coolingVelocity = 0.2

    // Domain and refinement: the template's automatic box; "auto" keeps its grid too.
    var autoGrid = true
    var cellsPerLength = 32.0
    var levels = 2.0

    // Far-field noise (propeller bench).
    var acoustics = true
    var observerDistance = 1.0
    var observerAngles: [Double] = [135, 90]

    var length: Length = .auto
    var revolutions = 4.0
    var seconds = 0.05
    var backend: Backend = .auto

    // Comparison (propeller bench only).
    var compare = false
    var propB = Prop()
    /// A sweep of rpm per propeller (several jobs), for the thrust slider.
    var sweep = false
    var sweepFactors: [Double] = [0.8, 0.9, 1.1, 1.2]
}

/// One engine job of the workspace: a case, its progress reports and its result.
@Observable
@MainActor
final class FluidRun: Identifiable {
    enum Role: Equatable { case a, b, sweep(prop: Int, rpm: Double) }
    enum State: String { case queued, running, cancelling, done, cancelled, failed }

    let id = UUID()
    let role: Role
    let label: String
    let caseJSON: [String: Any]
    var job: Int?
    var state: State = .queued
    var progress = FluidProgress()
    var history: [FluidProgress] = []
    var result: FluidResult?
    var error: String?

    init(role: Role, label: String, caseJSON: [String: Any]) {
        self.role = role
        self.label = label
        self.caseJSON = caseJSON
    }

    var over: Bool { state == .done || state == .cancelled || state == .failed }
    var rpm: Double? {
        ((caseJSON["bodies"] as? [[String: Any]])?.first?["motion"] as? [String: Any]).flatMap { FluidJSON.num($0["rpm"]) }
    }
}

/// The Fluid workspace (VF-49): set up a case from a template, validate and size it as it is
/// edited, run it as an engine job with live progress, and read loads, slices and far-field
/// noise; two propellers side by side with an optional rpm sweep. One per app: engine jobs live
/// in the engine's registry, not in a window.
@Observable
@MainActor
final class FluidModel {
    static let shared = FluidModel()

    /// The Simulate stage shows the fluid workspace instead of the flight (`--fluid`).
    var shown = ProcessInfo.processInfo.arguments.contains("--fluid")

    var setup = FluidSetup()
    private(set) var templates: [FluidTemplateInfo] = []

    // Checking, refreshed after each edit.
    private(set) var cases: [[String: Any]] = []
    private(set) var errors: [FluidIssue] = []
    private(set) var warnings: [FluidIssue] = []
    private(set) var estimates: [FluidEstimate] = []
    private(set) var validations: [FluidValidation] = []
    private(set) var checking = false
    private var checkGeneration = 0

    // Runs.
    private(set) var runs: [FluidRun] = []
    private var poller: Task<Void, Never>?
    var notice: String?
    var error: String?

    /// A result opened from disk or the bundled sample, shown when no run has one.
    var openedResult: FluidResult?
    var openedCase: [String: Any]?
    var openedNote: String?

    /// The pane of the side panel.
    enum Pane: String, CaseIterable, Identifiable {
        case setup, run, results
        var id: String { rawValue }
        var title: String {
            switch self {
            case .setup: String(localized: "Setup")
            case .run: String(localized: "Run")
            case .results: String(localized: "Results")
            }
        }
    }
    var pane: Pane = .setup
    /// The observer the acoustic panel shows, by index.
    var observer = 0
    /// The thrust the comparison slider reads, N.
    var thrustPick: Double = 0

    /// Bodies of the design read as inline meshes, by name.
    private var bodyMeshes: [String: [String: Any]] = [:]

    init() {
        templates = FluidEngine.templates()
        let args = ProcessInfo.processInfo.arguments
        if args.contains("--fluid-example=prop5") { loadProp5Example() }
        if args.contains("--fluid-sample-result") {
            let sample = FluidResult.bundledSample()
            openedResult = sample?.result
            openedCase = sample?.caseJSON
            openedNote = String(localized: "Stored sample: 60 mm two-blade test rotor, 12,000 rpm, 16 cells per diameter.")
            pane = .results
        }
        refresh()
    }

    // MARK: Parts

    /// The part's display name.
    func sourceName(_ s: FluidSetup.Source) -> String {
        switch s {
        case .builtIn: setup.template == .externalAero ? String(localized: "Built-in sphere") : String(localized: "Built-in test rotor")
        case .body(let n): n
        case .file(let p): URL(fileURLWithPath: p).lastPathComponent
        }
    }

    /// Takes a body of the open design as the part (or the second propeller with `forB`).
    func useBody(_ name: String, scene: SceneData, forB: Bool = false) {
        guard let m = StressEngine.body(name, in: scene) else {
            error = String(localized: "The body \(name) has no triangles.")
            return
        }
        bodyMeshes[name] = Self.inline(m)
        if forB { setup.propB.source = .body(name) } else { setup.source = .body(name) }
        if !forB, setup.template == .propellerBench { fitRotor(m) }
    }

    /// Takes an STL file: copied into the app's caches so the engine can read it later.
    func useFile(_ url: URL, forB: Bool = false) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let dir = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("Fluid", isDirectory: true)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let dest = dir.appendingPathComponent(url.lastPathComponent)
            if dest.standardizedFileURL != url.standardizedFileURL {
                try? FileManager.default.removeItem(at: dest)
                try FileManager.default.copyItem(at: url, to: dest)
            }
            let mesh = try StressEngine.readSTL(dest)
            if forB { setup.propB.source = .file(dest.path) } else { setup.source = .file(dest.path) }
            if !forB, setup.template == .propellerBench { fitRotor(mesh) }
        } catch {
            self.error = String(localized: "Could not read \(url.lastPathComponent): \(error.localizedDescription)")
        }
    }

    /// The rotor's diameter from the mesh: twice the largest distance from the axis.
    private func fitRotor(_ m: StudyMesh) {
        let a = setup.axis == .x ? 0 : (setup.axis == .y ? 1 : 2)
        var r = 0.0
        for v in 0..<m.vertexCount {
            var p = [Double(m.positions[3 * v]), Double(m.positions[3 * v + 1]), Double(m.positions[3 * v + 2])]
            p[a] = 0
            r = max(r, (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).squareRoot())
        }
        if r > 0 { setup.diameter = (2 * r * 10).rounded() / 10 }
    }

    nonisolated static func inline(_ m: StudyMesh) -> [String: Any] {
        var v: [[Double]] = [], t: [[Int]] = []
        v.reserveCapacity(m.vertexCount)
        for i in 0..<m.vertexCount { v.append([Double(m.positions[3 * i]), Double(m.positions[3 * i + 1]), Double(m.positions[3 * i + 2])]) }
        for i in stride(from: 0, to: m.indices.count - 2, by: 3) { t.append([Int(m.indices[i]), Int(m.indices[i + 1]), Int(m.indices[i + 2])]) }
        return ["vertices": v, "triangles": t]
    }

    private func meshRef(_ s: FluidSetup.Source) -> [String: Any]? {
        switch s {
        case .builtIn: nil
        case .body(let n): bodyMeshes[n]
        case .file(let p): ["path": p]
        }
    }

    // MARK: The prop5 study

    /// The two propellers of the prop5 study (docs/generative/prop5), bundled under SourceData.
    static func prop5Paths() -> (prop5: String, baseline: String)? {
        guard let root = SourceTree.root?.appendingPathComponent("docs/generative/prop5") else { return nil }
        let a = root.appendingPathComponent("prop5.stl").path, b = root.appendingPathComponent("baseline51466.stl").path
        guard FileManager.default.fileExists(atPath: a), FileManager.default.fileExists(atPath: b) else { return nil }
        return (a, b)
    }

    /// prop5 (4 blades, 131.8 mm) at its hover rpm of 10,917 against the identified Gemfan 51466
    /// (3 blades) at 14,233 rpm, side by side on the propeller bench.
    func loadProp5Example() {
        var s = FluidSetup()
        s.template = .propellerBench
        s.name = "prop5"
        s.diameter = 131.8
        s.blades = 4
        s.rpm = 10_917
        s.axis = .z
        s.compare = true
        s.propB = FluidSetup.Prop(name: "Gemfan 51466", source: .builtIn, rpm: 14_233, blades: 3)
        if let p = Self.prop5Paths() {
            s.source = .file(p.prop5)
            s.propB.source = .file(p.baseline)
            notice = nil
        } else {
            notice = String(localized: "The prop5 meshes are not in this build (docs/generative/prop5 is generated); the built-in test rotors stand in.")
        }
        setup = s
        pane = .setup
    }

    // MARK: Cases

    /// The template parameters of the setup, plus the overrides of a comparison.
    func templateParams(_ s: FluidSetup) -> [String: Any] {
        var p: [String: Any] = ["fluid": fluidValue(s), "name": s.name]
        if s.template != .cooling { p["backend"] = s.backend.rawValue }
        switch s.template {
        case .propellerBench:
            p["rpm"] = s.rpm
            p["diameter_mm"] = s.diameter
            p["blades"] = Int(s.blades.rounded())
            p["axis"] = s.axis.vector
            p["acoustics"] = s.acoustics
            p["observer_distance_m"] = s.observerDistance
            p["observer_angles_deg"] = s.observerAngles
            if !s.autoGrid {
                p["cells_per_diameter"] = s.cellsPerLength
                p["levels"] = Int(s.levels.rounded())
            }
            if s.length == .revolutions { p["revolutions"] = s.revolutions }
            if let m = meshRef(s.source) { p["mesh"] = m }
            if s.compare {
                var a: [String: Any] = ["name": s.name, "rpm": s.rpm, "blades": Int(s.blades.rounded())]
                var b: [String: Any] = ["name": s.propB.name, "rpm": s.propB.rpm, "blades": Int(s.propB.blades.rounded())]
                if let m = meshRef(s.source) { a["mesh"] = m }
                if let m = meshRef(s.propB.source) { b["mesh"] = m }
                p["compare"] = [a, b]
            }
        case .externalAero:
            p["velocity"] = s.velocity
            p["direction"] = s.direction.vector
            if !s.autoGrid {
                p["cells_per_length"] = s.cellsPerLength
                p["refine"] = s.levels >= 1
            }
            if let m = meshRef(s.source) { p["geometry"] = ["type": "mesh", "mesh": m] }
        case .channel:
            p["kind"] = s.channelKind.rawValue
            p["length_mm"] = s.lengthMM
            p["height_mm"] = s.heightMM
            p["mean_velocity"] = s.meanVelocity
            if !s.autoGrid { p["cells_across"] = s.cellsPerLength }
        case .cooling:
            p["block_c"] = s.blockC
            p["inlet_c"] = s.inletC
            p["velocity"] = s.coolingVelocity
            if !s.autoGrid { p["cells_per_block"] = s.cellsPerLength }
        }
        return p
    }

    private func fluidValue(_ s: FluidSetup) -> Any {
        switch s.fluid {
        case .air: s.temperatureC == 20 ? "air" : ["preset": "air", "temperature_c": s.temperatureC] as [String: Any]
        case .water: s.temperatureC == 20 ? "water" : ["preset": "water", "temperature_c": s.temperatureC] as [String: Any]
        case .custom: ["rho": s.customRho, "nu": s.customNu, "c": s.customC] as [String: Any]
        }
    }

    /// The setup as engine cases: one, or two for a comparison. Each gets a mid-plane velocity
    /// slice through the body (the templates add one only for external aero), the backend and
    /// the run length in seconds when asked.
    func buildCases(_ s: FluidSetup) -> Result<[[String: Any]], FluidEngine.Failure> {
        FluidEngine.template(s.template.rawValue, params: templateParams(s)).map { out in
            let list = (out["cases"] as? [[String: Any]]) ?? [out]
            return list.map { Self.patch($0, s) }
        }
    }

    nonisolated static func patch(_ c0: [String: Any], _ s: FluidSetup) -> [String: Any] {
        var c = c0
        var run = c["run"] as? [String: Any] ?? [:]
        run["backend"] = s.backend.rawValue
        if s.length == .seconds {
            run["duration"] = ["seconds": s.seconds]
            run["averaging"] = ["last_fraction": 0.5]
        } else if s.length == .revolutions, s.template != .propellerBench {
            // Tunnels and channels count flow-throughs; the field takes that meaning there.
            run["duration"] = ["flow_throughs": s.revolutions]
        }
        c["run"] = run
        var probes = c["probes"] as? [[String: Any]] ?? []
        if !probes.contains(where: { ($0["type"] as? String) == "plane" }), s.template != .channel {
            // The plane holding the rotor axis (or the stream), through the origin.
            let along = s.template == .propellerBench ? s.axis : s.direction
            let normal = along == .y ? "x" : "y"
            probes.append(["type": "plane", "name": "mid plane", "axis": normal, "at": 0.0, "quantities": ["velocity"]])
            c["probes"] = probes
        }
        return c
    }

    // MARK: Checking

    /// Rebuilds the cases from the setup and checks them off the main thread (validate, then
    /// estimate); a newer edit drops an older answer.
    func refresh() {
        checkGeneration += 1
        let gen = checkGeneration
        let s = setup
        checking = true
        switch buildCases(s) {
        case .failure(let f):
            cases = []
            errors = [FluidIssue(code: f.code, message: f.message)]
            warnings = []
            estimates = []
            validations = []
            checking = false
        case .success(let built):
            cases = built
            let labels = built.count > 1 ? [s.name, s.propB.name] : [""]
            let box = FluidCases(built)
            Task.detached(priority: .userInitiated) {
                let built = box.cases
                var errs: [FluidIssue] = [], warns: [FluidIssue] = [], ests: [FluidEstimate] = [], vals: [FluidValidation] = []
                for (i, c) in built.enumerated() {
                    let tag = labels[safe: i].flatMap { $0.isEmpty ? nil : $0 }
                    func tagged(_ x: FluidIssue) -> FluidIssue {
                        FluidIssue(code: x.code, message: tag.map { "\($0): \(x.message)" } ?? x.message, path: x.path)
                    }
                    switch FluidEngine.validate(c) {
                    case .success(let v):
                        vals.append(v)
                        errs += v.errors.map(tagged)
                        warns += v.warnings.map(tagged)
                        if v.ok, case .success(let e) = FluidEngine.estimate(c) {
                            ests.append(e)
                            warns += e.warnings.filter { w in !v.warnings.contains { $0.code == w.code } }.map(tagged)
                        }
                    case .failure(let f):
                        errs.append(tagged(FluidIssue(code: f.code, message: f.message)))
                    }
                }
                await MainActor.run { [errs, warns, ests, vals] in
                    guard gen == self.checkGeneration else { return }
                    self.errors = errs
                    self.warnings = warns
                    self.estimates = ests
                    self.validations = vals
                    self.checking = false
                }
            }
        }
    }

    /// Why Run is off, or nil when the case can run.
    var readiness: String? {
        if running { return String(localized: "A run is in progress.") }
        if cases.isEmpty { return errors.first?.message ?? String(localized: "No case yet.") }
        if let e = errors.first { return e.message }
        if checking && estimates.isEmpty { return String(localized: "Checking the case…") }
        return nil
    }

    /// Cells, memory and wall time over every case of the setup.
    var totals: (cells: Int, memCPU: Double, memGPU: Double, wallCPU: Double, wallGPU: Double?)? {
        guard !estimates.isEmpty else { return nil }
        let gpu: Double? = estimates.allSatisfy { $0.wallGPU != nil } ? estimates.reduce(0) { $0 + ($1.wallGPU ?? 0) } : nil
        let n = Double(sweepRuns)
        return (estimates.reduce(0) { $0 + $1.cells }, estimates.map(\.memoryCPU).max() ?? 0, estimates.map(\.memoryGPU).max() ?? 0,
                estimates.reduce(0) { $0 + $1.wallCPU } * n, gpu.map { $0 * n })
    }

    /// How many runs each case makes: one, or one per swept rpm plus the hover point.
    private var sweepRuns: Int { setup.compare && setup.sweep ? setup.sweepFactors.count + 1 : 1 }

    // MARK: Runs

    var running: Bool { runs.contains { !$0.over } }
    var activeRun: FluidRun? { runs.first { $0.state == .running || $0.state == .cancelling } ?? runs.first { !$0.over } }
    var runA: FluidRun? { runs.first { $0.role == .a } }
    var runB: FluidRun? { runs.first { $0.role == .b } }

    /// The result the views show first: the latest A run, else the opened one.
    var resultA: FluidResult? { runA?.result ?? openedResult }
    var resultB: FluidResult? { runB?.result }
    var comparing: Bool { resultB != nil || (runB != nil) }

    /// Starts the setup: one job per case (and per swept rpm), run one after another.
    func run() {
        guard readiness == nil else { return }
        cancelAll(drop: true)
        runs = []
        error = nil
        openedResult = nil
        openedCase = nil
        openedNote = nil
        let s = setup
        for (i, c) in cases.enumerated() {
            let label = cases.count > 1 ? (i == 0 ? s.name : s.propB.name) : (s.name.isEmpty ? s.template.title : s.name)
            runs.append(FluidRun(role: i == 0 ? .a : .b, label: label, caseJSON: c))
        }
        if s.compare && s.sweep {
            for (i, base) in [(0, s.rpm), (1, s.propB.rpm)] {
                for f in s.sweepFactors {
                    var t = s
                    t.compare = false
                    t.sweep = false
                    if i == 0 { t.rpm = base * f } else {
                        t.name = s.propB.name
                        t.rpm = base * f
                        t.blades = s.propB.blades
                        t.source = s.propB.source
                    }
                    if case .success(let cs) = buildCases(t), let c = cs.first {
                        runs.append(FluidRun(role: .sweep(prop: i, rpm: t.rpm), label: "\(t.name) \(Int(t.rpm.rounded())) rpm", caseJSON: c))
                    }
                }
            }
        }
        pane = .run
        startNext()
    }

    private func startNext() {
        guard let r = runs.first(where: { $0.state == .queued }) else { return finishedAll() }
        let c = r.caseJSON
        switch FluidEngine.start(c) {
        case .success(let job):
            r.job = job
            r.state = .running
            poll(r)
        case .failure(let f):
            r.state = .failed
            r.error = f.message
            error = f.message
            startNext()
        }
    }

    private func poll(_ r: FluidRun) {
        poller?.cancel()
        poller = Task { [weak self] in
            guard let job = r.job else { return }
            var since = 0
            while !Task.isCancelled {
                let from = since
                let p = await Task.detached { FluidEngine.poll(job, since: from) }.value
                guard let self else { return }
                switch p {
                case .success(let q):
                    since = q.next
                    r.history += q.history
                    if let pr = q.progress { r.progress = pr }
                    if q.state == "cancelling" { r.state = .cancelling }
                    if q.over {
                        let res = await Task.detached { FluidEngine.result(job) }.value
                        switch res {
                        case .success(let out): r.result = out
                        case .failure(let f): r.error = f.message
                        }
                        r.state = q.state == "done" ? .done : (q.state == "cancelled" ? .cancelled : .failed)
                        if r.error == nil, q.state == "failed" { r.error = q.error ?? String(localized: "The run failed.") }
                        if let e = r.error { self.error = e }
                        FluidEngine.drop(job)
                        if r.state == .cancelled {
                            self.cancelQueued()
                            self.finishedAll()
                        } else {
                            self.startNext()
                        }
                        return
                    }
                case .failure(let f):
                    r.state = .failed
                    r.error = f.message
                    self.error = f.message
                    self.startNext()
                    return
                }
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
    }

    private func finishedAll() {
        if runs.contains(where: { $0.result != nil }) { pane = .results }
        if let r = sweepA?.thrustRange ?? sweepB?.thrustRange { thrustPick = (r.lowerBound + r.upperBound) / 2 }
    }

    /// Cancel: the running job stops at its next report and keeps what it computed; queued
    /// runs are dropped.
    func cancel() {
        if let r = activeRun, let j = r.job {
            r.state = .cancelling
            FluidEngine.cancel(j)
        }
        cancelQueued()
    }

    private func cancelQueued() {
        for r in runs where r.state == .queued { r.state = .cancelled }
    }

    private func cancelAll(drop: Bool) {
        poller?.cancel()
        for r in runs where !r.over {
            if let j = r.job { FluidEngine.cancel(j); if drop { FluidEngine.drop(j) } }
            r.state = .cancelled
        }
    }

    // MARK: Sweep

    private func sweep(_ prop: Int) -> FluidSweep? {
        var pts: [FluidSweep.Point] = []
        for r in runs {
            let include: Bool
            switch r.role {
            case .a: include = prop == 0
            case .b: include = prop == 1
            case .sweep(let p, _): include = p == prop
            }
            guard include, let res = r.result, !res.cancelled, let m = res.main, let t = m.thrust, let pw = m.power else { continue }
            pts.append(.init(rpm: m.rpm ?? r.rpm ?? .nan, thrust: t, power: pw, dba: res.loudest?.dba))
        }
        return pts.count >= 2 ? FluidSweep(pts) : nil
    }

    var sweepA: FluidSweep? { sweep(0) }
    var sweepB: FluidSweep? { sweep(1) }

    /// The thrust range both sweeps cover.
    var commonThrust: ClosedRange<Double>? {
        guard let a = sweepA?.thrustRange, let b = sweepB?.thrustRange else { return nil }
        let lo = max(a.lowerBound, b.lowerBound), hi = min(a.upperBound, b.upperBound)
        return hi > lo ? lo...hi : nil
    }

    // MARK: Results

    /// A result file (the JSON of `result`) opened from disk.
    func openResult(_ url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let d = try? Data(contentsOf: url), let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
              let r = FluidResult((o["result"] as? [String: Any]) ?? o) else {
            error = String(localized: "\(url.lastPathComponent) is not a fluid result.")
            return
        }
        runs = []
        openedResult = r
        openedCase = o["case"] as? [String: Any]
        openedNote = url.lastPathComponent
        pane = .results
    }

    /// The live load series of the active (or last) run: time and thrust of its first body.
    var liveSeries: [(t: Double, thrust: Double, power: Double)] {
        guard let r = activeRun ?? runs.last(where: { !$0.history.isEmpty }) else { return [] }
        return r.history.compactMap { p in
            guard let l = p.loads.values.first, let t = l.thrust else { return nil }
            return (p.timeS, t, l.power ?? .nan)
        }
    }

    func clearError() { error = nil }
}

/// Cases (plain JSON values) handed to the checking task.
struct FluidCases: @unchecked Sendable {
    let cases: [[String: Any]]
    init(_ c: [[String: Any]]) { cases = c }
}
