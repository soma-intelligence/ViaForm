import Foundation
import Observation

/// Where a check's Fix goes.
enum MakeFix: Equatable {
    /// A pipeline stage and the object in it (a part, a component, a net, an artifact).
    case stage(Workspace, String?)
    /// The BOM panel, at a line.
    case bom(String?)
    /// The drawing mode, at a drawing.
    case drawing(String?)
}

/// The Make bundle of one project window: its settings (`make.json`), the last check or build
/// report, the last verify, and the job running now. Checks, builds and verifies run on a Rust
/// thread (`MakeEngine`); a build is also a `make.bundle` job of the pipeline, so it shows in
/// the jobs list. Only an error blocks a build; nothing is ordered automatically.
@MainActor
@Observable
final class MakeModel {
    static let notice = String(localized: "Nothing is ordered automatically")

    /// The settings shown and used by the next check or build; saved with the project.
    var settings = MakeSettings() {
        didSet { if settings != oldValue { settingsEdited = true } }
    }
    /// The settings changed since they were read or saved.
    private(set) var settingsEdited = false
    var report: MakeReport?
    var verify: MakeVerify?
    /// The job running now: what it does and how far it is.
    var running: (label: String, done: Int, total: Int)?
    var message: String?
    var messageIsError = false
    /// Where the next build writes; nil means `<project folder>/<stem> make`.
    var outputFolder: URL?
    /// The folder the last build wrote.
    private(set) var bundle: URL?
    /// The zip the last build wrote, when it wrote one.
    private(set) var zipFile: URL?
    /// The project file's modification date when the last report was made (stale detection).
    private(set) var reportStamp: Date?
    /// What the last finished job was.
    private(set) var lastMode: String?

    @ObservationIgnored weak var flow: FlowModel?
    /// The window's design (set by `of`): a check report's evidence goes to its compat model.
    @ObservationIgnored weak var compatDesign: DesignModel?
    @ObservationIgnored private var job: MakeJobHandle?
    @ObservationIgnored private var poller: Task<Void, Never>?
    @ObservationIgnored private var mode: String?
    @ObservationIgnored private var jobProject: URL?
    /// The project path the settings were read from.
    @ObservationIgnored private(set) var loadedFrom: String?

    init(flow: FlowModel? = nil) { self.flow = flow }

    /// The Make model of `design`'s window, made and registered on first use.
    static func of(_ design: DesignModel, flow: FlowModel? = nil) -> MakeModel {
        if let m = MakeFile.model(for: design) {
            if m.flow == nil { m.flow = flow }
            if m.compatDesign == nil { m.compatDesign = design }
            return m
        }
        let m = MakeModel(flow: flow)
        m.compatDesign = design
        MakeFile.register(m, design: design)
        return m
    }

    var errorCount: Int { report?.errors ?? 0 }
    var warningCount: Int { report?.warnings ?? 0 }
    /// Only errors block: true once a check found none.
    var canExport: Bool { report.map { $0.errors == 0 } ?? false }
    var isRunning: Bool { running != nil }
    /// Why Build is disabled, or nil when it is not.
    var buildBlockedReason: String? {
        if isRunning { return String(localized: "A Make job is running") }
        if errorCount > 0 { return errorCount == 1 ? String(localized: "Fix 1 error first") : String(localized: "Fix \(errorCount) errors first") }
        return nil
    }

    /// Why the project's `make.json` could not be read (a newer ViaForm's, a broken one). The
    /// file keeps it as it is through every save until another project is loaded.
    private(set) var readError: String?

    /// Reads the project's `make.json` when the window's project changed since the last read
    /// (`force`: read it again anyway, the project was reopened). What the last project had
    /// goes: its report, bundle, zip and the job still running, which reports nothing.
    func load(project: URL?, force: Bool = false) {
        let path = project?.path
        guard force || path != loadedFrom else { return }
        stopJob()
        loadedFrom = path
        report = nil
        verify = nil
        bundle = nil
        zipFile = nil
        outputFolder = nil
        reportStamp = nil
        lastMode = nil
        readError = nil
        say(nil)
        if let project, FileManager.default.fileExists(atPath: project.path) {
            switch MakeEngine.loadSettings(project) {
            case let .success(s): settings = s
            case let .failure(e):
                settings = MakeSettings()
                readError = e.message
                say(String(localized: "make.json could not be read (\(e.message)). It stays in the project as it is: settings changed here are not saved into it."), error: true)
            }
        } else {
            settings = MakeSettings()
        }
        settingsEdited = false
    }

    /// The settings were written into the project at `path`.
    func settingsSaved(to path: String) {
        loadedFrom = path
        settingsEdited = false
    }

    /// The project moved to `path` without these settings written (kept or edited meanwhile).
    func moved(to path: String) { loadedFrom = path }

    /// Stops the running job without a report: its handle is cancelled and freed off the main
    /// actor (freeing waits for the job's thread).
    private func stopJob() {
        poller?.cancel()
        poller = nil
        running = nil
        mode = nil
        jobProject = nil
        guard let old = job else { return }
        job = nil
        Task.detached { old.cancel() }
    }

    /// `<project folder>/<stem> make`.
    static func defaultOutput(for project: URL) -> URL {
        project.deletingLastPathComponent().appendingPathComponent("\(project.deletingPathExtension().lastPathComponent) make", isDirectory: true)
    }

    func output(for project: URL) -> URL { outputFolder ?? Self.defaultOutput(for: project) }

    /// Today in the user's calendar day, written `yyyy-MM-dd` (ISO 8601, Gregorian).
    static func builtOn(_ date: Date = Date()) -> String {
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = .current
        f.dateFormat = "yyyy-MM-dd"
        return f.string(from: date)
    }

    /// The report is older than the project file on disk.
    func isStale(project: URL?) -> Bool {
        guard let project, let stamp = reportStamp else { return report == nil }
        return (Self.modified(project) ?? .distantPast) > stamp
    }

    private static func modified(_ url: URL) -> Date? {
        (try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date
    }

    /// The renders a build takes: the render store's folder of the project
    /// (`<project>-data/renders`, `RenderStore.projectFolder`), nil when there is none.
    static func rendersFolder(for project: URL) -> URL? {
        guard let dir = RenderStore.projectFolder(project.path) else { return nil }
        return FileManager.default.fileExists(atPath: dir.path) ? dir : nil
    }

    private func params(_ project: URL, zip: Bool = false) -> [String: Any] {
        var s = settings
        if zip { s.outputs.zip = true }
        var p: [String: Any] = ["project": project.path, "built_on": Self.builtOn(), "settings": s.json,
                                "out": output(for: project).path]
        if let r = Self.rendersFolder(for: project) { p["renders"] = r.path }
        return p
    }

    // MARK: Actions

    /// Runs the checks on the saved project (writes nothing).
    func runChecks(project: URL?) {
        guard let project else { say(String(localized: "Save the project to run the Make checks"), error: true); return }
        start("check", params(project), project: project)
    }

    /// Builds the bundle. When the project is unsaved, edited or its Make settings changed, it
    /// is saved first (the button reads "Save and Build" then); a cancelled save builds nothing.
    /// `zip` also writes the bundle as a zip for this build only (the iPad's Export).
    func build(project: URL?, edited: Bool, zip: Bool = false, save: @MainActor () async -> URL?) async {
        guard !isRunning else { return }
        var url = project
        if url == nil || edited || settingsEdited {
            guard let saved = await save() else { say(String(localized: "The project was not saved, so nothing was built"), error: true); return }
            url = saved
        }
        guard let url else { return }
        start("build", params(url, zip: zip), project: url)
    }

    /// The Build button's title.
    func buildTitle(project: URL?, edited: Bool) -> String {
        project == nil || edited || settingsEdited ? String(localized: "Save and Build") : String(localized: "Build")
    }

    /// Rebuilds the bundle at `dir` from the project inside it and compares every file.
    func verifyBundle(_ dir: URL) {
        // The bridge reads the project and settings from the bundle; `project` only fills the request.
        start("verify", ["bundle": dir.path, "project": dir.path, "built_on": Self.builtOn()], project: nil)
    }

    /// Stops the running job (Command-period); a stopped build leaves no folder.
    func stop() {
        job?.cancel()
    }

    /// Where `check`'s Fix goes, or nil when it has no target.
    static func destination(_ check: MakeCheck) -> MakeFix? {
        guard let t = check.target else { return nil }
        switch t.stage {
        case "bom": return .bom(t.object)
        case "drawing": return .drawing(t.object)
        default: return Workspace(stage: t.stage).map { .stage($0, t.object) }
        }
    }

    func open(_ check: MakeCheck, go: (MakeFix) -> Void) {
        if let d = Self.destination(check) { go(d) }
    }

    /// Waits for the running job to end (the self tests).
    func waitIdle() async {
        while running != nil || poller != nil { try? await Task.sleep(nanoseconds: 20_000_000) }
    }

    // MARK: Job plumbing

    private func say(_ text: String?, error: Bool = false) {
        message = text
        messageIsError = error
    }

    private func start(_ mode: String, _ params: [String: Any], project: URL?) {
        guard job == nil else { return }
        let handle: MakeJobHandle
        do {
            handle = try MakeEngine.start(mode, params, flow: mode == "build" ? flow?.pipelineHandle : nil)
        } catch {
            say(error.localizedDescription, error: true)
            return
        }
        job = handle
        self.mode = mode
        jobProject = project
        say(nil)
        running = (String(localized: "Starting"), 0, 0)
        // The pipeline now has a make.bundle job: the jobs list reads it and ticks it.
        if mode == "build", flow?.pipelineHandle != nil { flow?.sendCommand(["op": "state"]) }
        poller = Task { [weak self] in
            while let self, !Task.isCancelled {
                let s = handle.poll()
                if s.state == "running" {
                    self.running = (s.label, s.done, s.total)
                    try? await Task.sleep(nanoseconds: 100_000_000)
                    continue
                }
                self.finish(handle, state: s)
                return
            }
        }
    }

    /// A check report as evidence for every part and board item (VF-42): fail when any check is an
    /// error. The numbers are the error and warning counts.
    func recordEvidence(_ r: MakeReport) {
        guard let design = compatDesign else { return }
        let compat = CompatModel.of(design)
        let ids = compat.items.filter { $0.kind == "part" || $0.kind == "board" }.map(\.id)
        guard !ids.isEmpty else { return }
        let failed = r.checks.contains { $0.severity == .error }
        let entry: [String: Any] = ["check": "make.check", "items": ids, "result": failed ? "fail" : "pass",
                                    "numbers": ["errors": r.errors, "warnings": r.warnings]]
        // The checks read the saved project: the evidence names the versions the file records.
        Task { await compat.addEvidence([entry], quiet: true, tested: .file) }
    }

    private func finish(_ handle: MakeJobHandle, state: MakeJobHandle.Status) {
        defer {
            job = nil
            poller = nil
            running = nil
            lastMode = mode
        }
        let mode = self.mode ?? ""
        do {
            let data = try handle.finish()
            let decoder = JSONDecoder()
            if mode == "verify" {
                let v = try decoder.decode(MakeVerify.self, from: data)
                verify = v
                say(v.same && v.entries_match ? String(localized: "The bundle is the same as a rebuild from its project")
                    : String(localized: "The bundle differs from a rebuild from its project"), error: !(v.same && v.entries_match))
                return
            }
            let r = try decoder.decode(MakeReport.self, from: data)
            report = r
            recordEvidence(r)
            if let p = jobProject { reportStamp = Self.modified(p) }
            if mode == "build" {
                if let dir = r.dir {
                    bundle = URL(fileURLWithPath: dir, isDirectory: true)
                    zipFile = r.zip.map { URL(fileURLWithPath: $0) }
                    say(String(localized: "Bundle written: \(r.files.count) files"))
                } else {
                    say(r.errors == 1 ? String(localized: "1 error blocks the bundle") : String(localized: "\(r.errors) errors block the bundle"), error: true)
                }
            }
        } catch let e as MakeError where e.code == "cancelled" {
            say(String(localized: "Stopped. Nothing was written."))
        } catch {
            say(error.localizedDescription, error: true)
        }
    }
}
