import Foundation
import Observation
import simd

/// The Stress test study inside the Generate workspace: a finished part (a body of the design,
/// an STL file or the sample bracket), its printed material and build direction, fixtures and
/// load cases placed by tapping faces of the part (or the automatic setup), the run on the
/// engine's own thread, and its report with the part coloured by safety factor or von Mises.
@MainActor
@Observable
final class StressModel {
    /// Where the part comes from.
    enum Source: Hashable {
        case sample, body(String), file(String)
    }

    /// The field the part is coloured with: the engine's field ids (0 von Mises, 1 utilisation).
    enum Field: Int, CaseIterable, Identifiable, Sendable {
        case safety = 1, vonMises = 0
        var id: Int { rawValue }
        var title: String {
            switch self {
            case .safety: String(localized: "Safety factor")
            case .vonMises: String(localized: "Von Mises")
            }
        }
    }

    /// The build direction (layers lie normal to it).
    enum BuildAxis: String, CaseIterable, Identifiable {
        case x = "+X", y = "+Y", z = "+Z"
        var id: String { rawValue }
        var vector: [Double] {
            switch self {
            case .x: [1, 0, 0]
            case .y: [0, 1, 0]
            case .z: [0, 0, 1]
            }
        }
    }

    /// How finely the part is voxelised (solid voxels aimed for).
    enum Detail: String, CaseIterable, Identifiable {
        case draft, normal, fine
        var id: String { rawValue }
        var title: String {
            switch self {
            case .draft: String(localized: "Draft")
            case .normal: String(localized: "Normal")
            case .fine: String(localized: "Fine")
            }
        }
        var targetElements: Int {
            switch self {
            case .draft: 20_000
            case .normal: 80_000
            case .fine: 250_000
            }
        }
    }

    enum LoadKind: String, CaseIterable, Identifiable, Hashable {
        case force, pressure, torque
        var id: String { rawValue }
        var title: String {
            switch self {
            case .force: String(localized: "Force")
            case .pressure: String(localized: "Pressure")
            case .torque: String(localized: "Torque")
            }
        }
        var unit: String {
            switch self {
            case .force: "N"
            case .pressure: "MPa"
            case .torque: "N·mm"
            }
        }
        var symbol: String {
            switch self {
            case .force: "arrow.down"
            case .pressure: "arrow.down.to.line.compact"
            case .torque: "arrow.clockwise"
            }
        }
    }

    /// A force along the picked face's normal (pushing into it), or typed as x, y, z.
    enum Direction: String, CaseIterable, Identifiable, Hashable {
        case intoFace, typed
        var id: String { rawValue }
        var title: String {
            switch self {
            case .intoFace: String(localized: "Into face")
            case .typed: String(localized: "Typed")
            }
        }
    }

    /// A face of the part picked by a tap: the point, the face's triangles, normal and centre.
    struct FacePick: Hashable {
        var point: Vec3
        var normal: Vec3
        var center: Vec3
        var triangles: [Int]
    }

    struct Fixture: Identifiable, Hashable {
        var id = UUID()
        var name: String
        var face: FacePick?
    }

    struct Load: Identifiable, Hashable {
        var id = UUID()
        var name: String
        var kind = LoadKind.force
        var face: FacePick?
        /// N for a force, MPa for a pressure, N mm for a torque.
        var value = 50.0
        var direction = Direction.intoFace
        /// The force in N when typed.
        var typed = Vec3(0, 0, -50)

        /// The force vector applied, N.
        var force: Vec3 {
            switch direction {
            case .typed: typed
            case .intoFace: -(face?.normal ?? Vec3(0, 0, 1)) * value
            }
        }
    }

    struct LoadCase: Identifiable, Hashable {
        var id = UUID()
        var name: String
        var loads: [Load] = []
    }

    /// What the side panel shows.
    enum Pane: String, CaseIterable, Identifiable {
        case setup, report
        var id: String { rawValue }
        var title: String {
            switch self {
            case .setup: String(localized: "Setup")
            case .report: String(localized: "Report")
            }
        }
    }

    /// A fixture or a load, by identity.
    enum Item: Hashable {
        case fixture(UUID), load(UUID)
    }

    // MARK: Part

    private(set) var source = Source.sample
    /// The window's design, set by `ProjectFiles.register`: a finished study's evidence goes to its compat model.
    @ObservationIgnored weak var compatDesign: DesignModel?
    private(set) var sourceName = String(localized: "Sample bracket")
    private(set) var mesh: StudyMesh?
    /// Bumped when the part changes: the scene rebuilds it and frames it.
    private(set) var meshVersion = 0
    private(set) var bounds: (Vec3, Vec3) = (.zero, .zero)

    // MARK: Setup

    let materials: [StressMaterial]
    var material = "PETG"
    var build = BuildAxis.z
    var safetyTarget = 2.0
    var detail = Detail.normal
    var automatic = false
    /// The automatic setup's actuator and press forces, N.
    var actuatorForce = 60.0
    var pressForce = 20.0
    var fixtures: [Fixture] = []
    var cases: [LoadCase] = [LoadCase(name: String(localized: "Case 1"))]
    /// The case whose loads are edited and drawn in full colour.
    var activeCase = 0
    /// What the next tap on the part places.
    var placing: Item?
    var selected: Item?
    /// Degrees a picked face grows over (normals within this of the tapped one).
    var faceAngle = 25.0
    /// Voxel edge in mm instead of the detail's element count (self tests, screenshots).
    @ObservationIgnored var voxelOverride: Double?

    // MARK: Run

    var pane = Pane.setup
    private(set) var running = false
    private(set) var stopping = false
    private(set) var startedAt: Date?
    /// The design revision the running study started from (VF-42 evidence).
    @ObservationIgnored private var evidenceRevision: Int?
    private(set) var progress: StressJob.Progress?
    private(set) var error: String?
    private(set) var notice: String?
    private(set) var report: StressReport?
    /// The request the shown report came from (an edit since makes it stale).
    private(set) var ranRequest: String?
    var field = Field.safety { didSet { if field != oldValue { showField() } } }
    /// The case the part is coloured for; nil for the worst over the cases.
    var shownCase: Int? { didSet { if shownCase != oldValue { showField() } } }
    /// Show the result on the part (else the setup). One switch owns this: the panel's
    /// Setup / Report, so the stage never repeats it.
    var showResult: Bool {
        get { pane == .report && report != nil }
        set { pane = newValue ? .report : .setup }
    }
    /// The Stress test tip shows only before the first run: never while one runs or over a result.
    var showsIntro: Bool { !running && report == nil }
    /// The coloured part, and its range.
    private(set) var preview: PreviewMesh?
    private(set) var previewRange: ClosedRange<Double> = 0...1
    private(set) var previewVersion = 0
    @ObservationIgnored private var job: StressJob?
    @ObservationIgnored private var resultJob: StressJob?
    @ObservationIgnored private var fields: [String: StudyMesh] = [:]
    @ObservationIgnored private var runID = 0

    init() {
        materials = StressEngine.materials()
        if let first = materials.first, !materials.contains(where: { $0.name == material }) { material = first.name }
        useSample()
    }

    // MARK: Part sources

    func useSample() {
        guard let m = StressEngine.sample("bracket") else { error = String(localized: "The sample part did not load."); return }
        setPart(m, source: .sample, name: String(localized: "Sample bracket"))
    }

    /// Body `name` of the design, as the scene draws it.
    func useBody(_ name: String, scene: SceneData) {
        guard let m = StressEngine.body(name, in: scene) else { error = String(localized: "\(name) has no surface to test."); return }
        setPart(m, source: .body(name), name: name)
    }

    func useFile(_ url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let m = try StressEngine.readSTL(url)
            setPart(m, source: .file(url.lastPathComponent), name: url.deletingPathExtension().lastPathComponent)
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func setPart(_ m: StudyMesh, source: Source, name: String) {
        cancelRun()
        mesh = m
        self.source = source
        sourceName = name
        bounds = StressEngine.bounds(m)
        meshVersion += 1
        // Faces belong to the old part.
        fixtures = []
        cases = [LoadCase(name: String(localized: "Case 1"))]
        activeCase = 0
        placing = nil
        selected = nil
        clearResult()
        error = nil
        notice = nil
    }

    /// The sample's own setup: held at its far end, pushed down on its top by 50 N.
    func loadSampleSetup() {
        guard source == .sample, let mesh else { return }
        var f = Fixture(name: String(localized: "Fixture 1"))
        f.face = face(in: mesh, at: Vec3(40, 8, 3))
        var l = Load(name: String(localized: "Load 1"))
        l.face = face(in: mesh, at: Vec3(14, 8, 6))
        l.value = 50
        fixtures = [f]
        cases = [LoadCase(name: String(localized: "Case 1"), loads: [l])]
        activeCase = 0
        placing = nil
        selected = nil
    }

    // MARK: Editing

    func addFixture() {
        let f = Fixture(name: String(localized: "Fixture \(fixtures.count + 1)"))
        fixtures.append(f)
        placing = .fixture(f.id)
        selected = .fixture(f.id)
    }

    func addLoad(_ kind: LoadKind = .force) {
        if cases.isEmpty { cases = [LoadCase(name: String(localized: "Case 1"))] }
        let c = min(max(activeCase, 0), cases.count - 1)
        let n = cases.reduce(0) { $0 + $1.loads.count } + 1
        var l = Load(name: String(localized: "Load \(n)"), kind: kind)
        switch kind {
        case .force: l.value = 50
        case .pressure: l.value = 1
        case .torque: l.value = 500
        }
        cases[c].loads.append(l)
        activeCase = c
        placing = .load(l.id)
        selected = .load(l.id)
    }

    func addCase() {
        cases.append(LoadCase(name: String(localized: "Case \(cases.count + 1)")))
        activeCase = cases.count - 1
    }

    func removeCase(_ index: Int) {
        guard cases.indices.contains(index), cases.count > 1 else { return }
        cases.remove(at: index)
        activeCase = min(activeCase, cases.count - 1)
    }

    func remove(_ item: Item) {
        switch item {
        case .fixture(let id): fixtures.removeAll { $0.id == id }
        case .load(let id): for i in cases.indices { cases[i].loads.removeAll { $0.id == id } }
        }
        if placing == item { placing = nil }
        if selected == item { selected = nil }
    }

    /// Arms a tap to (re)place `item` on a face.
    func place(_ item: Item) {
        placing = item
        selected = item
    }

    func name(of item: Item) -> String {
        switch item {
        case .fixture(let id): fixtures.first { $0.id == id }?.name ?? ""
        case .load(let id): cases.lazy.flatMap(\.loads).first { $0.id == id }?.name ?? ""
        }
    }

    /// The face picked at `point` on the part.
    func face(in mesh: StudyMesh, at point: Vec3) -> FacePick? {
        let tris = StressEngine.pickFace(mesh, at: point, angle: faceAngle)
        guard !tris.isEmpty else { return nil }
        let frame = StressEngine.faceFrame(mesh, triangles: tris)
        return FacePick(point: point, normal: frame.normal, center: frame.center, triangles: tris)
    }

    /// A tap on the part at `point` (world mm), on triangle `triangle` of the part's mesh: places
    /// the armed fixture or load on that face, else picks the item whose face holds it.
    func tap(at point: Vec3?, triangle: Int?) {
        guard let mesh else { return }
        guard let point else {
            if placing == nil { selected = nil }
            return
        }
        if let item = placing {
            guard let f = face(in: mesh, at: point) else {
                notice = String(localized: "No face there. Tap the part.")
                return
            }
            switch item {
            case .fixture(let id):
                if let i = fixtures.firstIndex(where: { $0.id == id }) { fixtures[i].face = f }
            case .load(let id):
                for c in cases.indices {
                    if let i = cases[c].loads.firstIndex(where: { $0.id == id }) { cases[c].loads[i].face = f; activeCase = c }
                }
            }
            placing = nil
            selected = item
            notice = nil
            showResult = false
            return
        }
        guard let t = triangle else { selected = nil; return }
        if let l = cases[safe: activeCase]?.loads.first(where: { $0.face?.triangles.contains(t) == true }) { selected = .load(l.id); return }
        if let f = fixtures.first(where: { $0.face?.triangles.contains(t) == true }) { selected = .fixture(f.id); return }
        for c in cases.indices {
            if let l = cases[c].loads.first(where: { $0.face?.triangles.contains(t) == true }) { selected = .load(l.id); activeCase = c; return }
        }
        selected = nil
    }

    // MARK: Request

    /// Why the test cannot run, or nil.
    var readiness: String? {
        if mesh == nil { return String(localized: "Pick a part to test.") }
        if automatic { return nil }
        if !fixtures.contains(where: { $0.face != nil }) { return String(localized: "Add a fixture and tap the face it holds.") }
        if !cases.contains(where: { $0.loads.contains { $0.face != nil } }) { return String(localized: "Add a load and tap the face it acts on.") }
        return nil
    }

    var readinessLine: String {
        readiness ?? (automatic ? String(localized: "Ready: fixtures and loads are inferred from the part.")
                      : Self.readyLine(fixtures: fixtures.filter { $0.face != nil }.count, cases: cases.count))
    }

    private static func readyLine(fixtures f: Int, cases c: Int) -> String {
        let fx = f == 1 ? String(localized: "1 fixture") : String(localized: "\(f) fixtures")
        let cs = c == 1 ? String(localized: "1 load case") : String(localized: "\(c) load cases")
        return String(localized: "Ready: \(fx), \(cs).")
    }

    private static func json(_ v: Vec3) -> [Double] { [v.x, v.y, v.z] }

    private func target(_ f: FacePick) -> [String: Any] {
        ["kind": "faces", "seeds": [Self.json(f.point)], "angle": faceAngle]
    }

    /// The engine's request for the current setup (the mesh goes beside it).
    func requestJSON() throws -> String {
        var setup: [String: Any]
        if automatic {
            setup = ["mode": "auto", "params": ["actuator_force": actuatorForce, "press_force": pressForce]]
        } else {
            let fx: [[String: Any]] = fixtures.compactMap { f in
                f.face.map { ["name": f.name, "target": target($0)] }
            }
            let cs: [[String: Any]] = cases.compactMap { c in
                let loads: [[String: Any]] = c.loads.compactMap { l in
                    guard let face = l.face else { return nil }
                    switch l.kind {
                    case .force: return ["type": "force", "target": target(face), "force": Self.json(l.force)]
                    case .pressure: return ["type": "pressure", "target": target(face), "pressure": l.value]
                    case .torque: return ["type": "torque", "target": target(face), "center": Self.json(face.center), "axis": Self.json(face.normal), "moment": l.value]
                    }
                }
                return loads.isEmpty ? nil : ["name": c.name, "loads": loads]
            }
            setup = ["mode": "cases", "fixtures": fx, "cases": cs]
        }
        var options: [String: Any] = ["build": build.vector, "safety_target": safetyTarget]
        if let v = voxelOverride { options["voxel"] = v } else { options["target_elements"] = detail.targetElements }
        let name = sourceName.isEmpty ? "part" : sourceName
        let req: [String: Any] = ["name": name, "material": material, "setup": setup, "options": options]
        return String(decoding: try JSONSerialization.data(withJSONObject: req, options: [.sortedKeys]), as: UTF8.self)
    }

    /// The setup changed since the shown report.
    var stale: Bool {
        guard report != nil, let ran = ranRequest else { return false }
        return (try? requestJSON()) != ran
    }

    // MARK: Running

    func run() {
        guard !running, readiness == nil, let mesh else { return }
        let text: String
        do { text = try requestJSON() } catch { self.error = error.localizedDescription; return }
        let job: StressJob
        do { job = try StressJob(mesh: mesh, request: text) } catch { self.error = error.localizedDescription; return }
        runID += 1
        let id = runID
        self.job = job
        error = nil
        notice = nil
        placing = nil
        running = true
        stopping = false
        startedAt = Date()
        evidenceRevision = compatDesign?.snapshot.revision
        progress = nil
        Task { [weak self] in
            while let self, self.runID == id, self.running {
                let p = job.progress
                self.progress = p
                if !p.running { break }
                try? await Task.sleep(for: .milliseconds(120))
            }
            await self?.finish(job, request: text, id: id)
        }
    }

    /// Asks the run to stop after its current solve.
    func stop() {
        guard running, let job else { return }
        stopping = true
        job.cancel()
    }

    private func cancelRun() {
        job?.cancel()
        job = nil
        runID += 1
        running = false
        stopping = false
    }

    private func finish(_ job: StressJob, request: String, id: Int) async {
        let f = field, c = shownCase
        let result: Result<(StressReport, StudyMesh?), EngineError> = await Task.detached(priority: .userInitiated) {
            do {
                let r = try job.report()
                return .success((r, job.field(case: c, field: f.rawValue)))
            } catch {
                return .failure(EngineError(message: error.localizedDescription))
            }
        }.value
        guard id == runID else { return }
        running = false
        self.job = nil
        switch result {
        case .success(let (r, m)):
            apply(r, field: m, case: c, as: f, job: job, request: request)
            recordEvidence(r)
        case .failure(let e):
            if stopping || e.message.contains("cancel") {
                notice = String(localized: "Stopped. Run again for a result.")
            } else {
                error = e.message
            }
        }
        stopping = false
    }

    /// A finished study of a design body as evidence for that body's item (VF-42): pass when the
    /// minimum safety factor reaches the study's target. No item for the body, no evidence.
    /// The body is read again when the evidence is added, so a design edited while the study ran
    /// records nothing: the study did not run on that version.
    func recordEvidence(_ r: StressReport) {
        guard let design = compatDesign, case .body(let name) = source, design.snapshot.revision == evidenceRevision else { return }
        let compat = CompatModel.of(design)
        guard let item = compat.partItem(named: name), r.minSafetyFactor.isFinite else { return }
        let entry: [String: Any] = ["check": "fea.stress", "items": [item],
                                    "result": r.minSafetyFactor >= r.safetyTarget ? "pass" : "fail",
                                    "numbers": ["min_safety_factor": r.minSafetyFactor]]
        Task { await compat.addEvidence([entry], quiet: true) }
    }

    /// Shows a finished run: its report and the part coloured by the field `m` read for case
    /// `c` (nil: the worst) and field `f`.
    func apply(_ r: StressReport, field m: StudyMesh?, case c: Int?, as f: Field, job: StressJob, request: String) {
        resultJob = job
        fields = [:]
        if let m { fields[key(c, f)] = m }
        report = r
        ranRequest = request
        if let shown = shownCase, !r.cases.indices.contains(shown) { shownCase = nil }
        pane = .report
        rebuildPreview()
        showField()
    }

    private func clearResult() {
        report = nil
        ranRequest = nil
        resultJob = nil
        fields = [:]
        preview = nil
        shownCase = nil
        previewVersion += 1
    }

    private func key(_ c: Int?, _ f: Field) -> String { "\(c ?? -1)/\(f.rawValue)" }

    /// Colours the part for the current field and case, fetching the field when not yet read.
    private func showField() {
        guard report != nil else { return }
        if fields[key(shownCase, field)] != nil { rebuildPreview(); return }
        guard let job = resultJob else { return }
        let f = field, c = shownCase, id = runID
        Task { [weak self] in
            let m = await Task.detached(priority: .userInitiated) { job.field(case: c, field: f.rawValue) }.value
            guard let self, self.runID == id, let m else { return }
            self.fields[self.key(c, f)] = m
            if self.field == f, self.shownCase == c { self.rebuildPreview() }
        }
    }

    /// The field mesh shown now, if read.
    var shownField: StudyMesh? { fields[key(shownCase, field)] }

    private func rebuildPreview() {
        guard let m = shownField else { preview = nil; previewVersion += 1; return }
        let built = Self.preview(m, field: field, yield: materials.first { $0.name == material }?.yieldXY)
        preview = built.mesh
        previewRange = built.range
        previewVersion += 1
    }

    /// The part coloured by a field: utilisation over 0...1 (safety factor infinity to 1), von
    /// Mises over 0 to its peak. Answers the geometry and the range its colours span.
    static func preview(_ m: StudyMesh, field: Field, yield: Double?) -> (mesh: PreviewMesh, range: ClosedRange<Double>) {
        let values = m.stress.count == m.vertexCount ? m.stress : []
        let peak = Double(values.filter(\.isFinite).max() ?? 0)
        let top: Double = field == .safety ? 1 : max(peak, 1e-6)
        return (surface(m, values: values, top: Float(top)), 0...top)
    }

    /// The plain part, in a neutral colour.
    static func plain(_ m: StudyMesh) -> PreviewMesh { surface(m, values: [], top: 1) }

    private static func surface(_ m: StudyMesh, values: [Float], top: Float) -> PreviewMesh {
        let n = m.vertexCount
        var out = PreviewMesh()
        var normals = [SIMD3<Float>](repeating: .zero, count: n)
        var tris: [UInt32] = []
        tris.reserveCapacity(m.indices.count)
        for t in stride(from: 0, to: m.indices.count - 2, by: 3) {
            let a = m.indices[t], b = m.indices[t + 1], c = m.indices[t + 2]
            guard Int(a) < n, Int(b) < n, Int(c) < n else { continue }
            tris += [a, b, c]
        }
        func at(_ i: UInt32) -> SIMD3<Float> { let k = Int(i) * 3; return SIMD3(m.positions[k], m.positions[k + 1], m.positions[k + 2]) }
        for t in stride(from: 0, to: tris.count, by: 3) {
            let f = simd_cross(at(tris[t + 1]) - at(tris[t]), at(tris[t + 2]) - at(tris[t]))
            normals[Int(tris[t])] += f
            normals[Int(tris[t + 1])] += f
            normals[Int(tris[t + 2])] += f
        }
        var packed = [Float](repeating: 0, count: 3 * n)
        var lo = SIMD3<Float>(repeating: .greatestFiniteMagnitude), hi = -lo
        for i in 0..<n {
            let l = simd_length(normals[i])
            let u = l > 0 ? normals[i] / l : SIMD3(0, 0, 1)
            packed[3 * i] = u.x; packed[3 * i + 1] = u.y; packed[3 * i + 2] = u.z
            let p = at(UInt32(i))
            lo = simd_min(lo, p); hi = simd_max(hi, p)
        }
        let colored = values.count == n && n > 0
        let plain = SIMD3<Float>(0.74, 0.77, 0.80)
        var colors = [Float](repeating: 1, count: 4 * n)
        var peak: Float = 0
        for i in 0..<n {
            var c = plain
            if colored {
                let v = values[i]
                if v.isFinite { peak = max(peak, v) }
                c = StressColors.rgb(v / max(top, 1e-9))
            }
            colors[4 * i] = c.x; colors[4 * i + 1] = c.y; colors[4 * i + 2] = c.z
        }
        out.positions = m.positions.withUnsafeBufferPointer { Data(buffer: $0) }
        out.normals = packed.withUnsafeBufferPointer { Data(buffer: $0) }
        out.colors = colors.withUnsafeBufferPointer { Data(buffer: $0) }
        out.indices = tris.withUnsafeBufferPointer { Data(buffer: $0) }
        out.vertexCount = n
        out.triangleCount = tris.count / 3
        out.min = n > 0 ? lo : .zero
        out.max = n > 0 ? hi : .zero
        out.peakStress = peak
        out.coloredByStress = colored
        return out
    }

    // MARK: Reading the result

    /// The figures of the case shown (the governing one for the worst).
    var shownResult: StressCaseResult? {
        guard let r = report else { return nil }
        if let c = shownCase { return r.cases[safe: c] }
        return r.governingIndex.flatMap { r.cases[safe: $0] } ?? r.cases.first
    }

    /// Writes the report files into `dir`.
    func export(to dir: URL) -> [String] {
        guard let job = resultJob else { return [] }
        do {
            let paths = try job.write(to: dir)
            notice = String(localized: "Report written to \(dir.lastPathComponent)")
            return paths
        } catch {
            self.error = error.localizedDescription
            return []
        }
    }

    func clearError() { error = nil }
    func clearNotice() { notice = nil }

    /// "Voxelising", "Solving case 2 of 3", ...
    static func describe(_ p: StressJob.Progress) -> String {
        switch p.stage {
        case "voxelising": String(localized: "Voxelising the part")
        case "solving": p.cases > 1 ? String(localized: "Solving case \(p.caseIndex + 1) of \(p.cases)") : String(localized: "Solving")
        case "mapping": String(localized: "Mapping the fields")
        case "done": String(localized: "Done")
        default: String(localized: "Starting")
        }
    }
}
