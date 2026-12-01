import Foundation

/// `--selftest` checks of the Make bundle (track A, lot A5): on a temporary project of two
/// boxes, saved through `ProjectFiles`, the checks run, only errors block Build, the bundle is
/// written with its manifest and verifies, and `make.json` survives a save.
@MainActor
enum MakeSelfTest {
    static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-make-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let design = DesignModel()
        let pcb = PCBModel(sample: false)
        let bom = BomModel()
        let flow = FlowModel(service: RustFlow(), autosave: nil)
        let c = ProjectFiles.Context(design: design, pcb: pcb, bom: bom, flow: flow)
        ProjectFiles.register(c)
        design.run("solid.box", ["length": 20, "width": 20, "height": 10, "corner": [0, 0, 0], "body_name": "Base"])
        design.run("solid.box", ["length": 10, "width": 10, "height": 30, "corner": [40, 0, 0], "body_name": "Post"])
        let url = dir.appendingPathComponent("Make Test.viaform")
        let saved = wait { await ProjectFiles.save(url, in: c) }
        let m = MakeModel.of(design, flow: flow)
        m.load(project: url)

        m.runChecks(project: url)
        wait { await m.waitIdle() }
        out.append((saved && m.report != nil && m.lastMode == "check",
                    "A5 make checks run on the saved project (\(m.report?.checks.count ?? -1) checks) \(m.message ?? "")"))

        var tiny = m.settings
        tiny.bedMM = [5, 5, 5]
        m.settings = tiny
        m.runChecks(project: url)
        wait { await m.waitIdle() }
        let bedError = m.report?.checks.contains { $0.checkID == "print.bed_fit" && $0.severity == .error } ?? false
        out.append((bedError && !m.canExport && m.buildBlockedReason != nil,
                    "A5 a part larger than the bed is an error and Build is disabled (\(m.buildBlockedReason ?? "enabled"))"))

        var normal = m.settings
        normal.bedMM = [256, 256, 256]
        m.settings = normal
        m.runChecks(project: url)
        wait { await m.waitIdle() }
        out.append((m.warningCount > 0 && m.canExport && m.buildBlockedReason == nil,
                    "A5 a warning does not disable Build (\(m.warningCount) warnings, \(m.errorCount) errors)"))
        let warnings = m.report?.checks.filter { $0.severity != .info } ?? []
        out.append((!warnings.isEmpty && warnings.allSatisfy { !$0.hint.isEmpty }, "A5 every warning has a fix hint"))

        // The settings changed since the last save: Build saves first, then builds.
        let title = m.buildTitle(project: url, edited: ProjectFiles.isEdited(c))
        wait {
            await m.build(project: url, edited: ProjectFiles.isEdited(c)) {
                await ProjectFiles.save(url, in: c) ? url : nil
            }
            await m.waitIdle()
        }
        let bundle = m.bundle
        let manifest = bundle.map { FileManager.default.fileExists(atPath: $0.appendingPathComponent("manifest.json").path) } ?? false
        out.append((manifest && title == String(localized: "Save and Build") && bundle?.lastPathComponent == "Make Test make",
                    "A5 the bundle is written with a manifest (\(bundle?.lastPathComponent ?? "none"), \(m.report?.files.count ?? 0) files, title \(title)) \(m.message ?? "")"))

        if let bundle {
            m.verifyBundle(bundle)
            wait { await m.waitIdle() }
        }
        out.append((m.verify?.same == true && m.verify?.entries_match == true,
                    "A5 verify finds the bundle the same \(m.verify.map { "differing \($0.differing), missing \($0.missing), extra \($0.extra)" } ?? m.message ?? "")"))

        var named = m.settings
        named.printer = "Self Test Printer"
        named.parts["Post"] = MakePartSettings(process: "buy")
        m.settings = named
        let resaved = wait { await ProjectFiles.save(url, in: c) }
        let back = MakeEngine.readSettings(url)
        out.append((resaved && back.printer == "Self Test Printer" && back.parts["Post"]?.process == "buy" && !m.settingsEdited,
                    "A5 make.json survives a project save (printer \(back.printer))"))

        out.append((MakeModel.notice == String(localized: "Nothing is ordered automatically"),
                    "A5 the notice reads Nothing is ordered automatically"))

        // A report with one error, as the engine writes it.
        let blocked = MakeModel()
        blocked.report = try? JSONDecoder().decode(MakeReport.self, from: Data(Self.oneError.utf8))
        let boardCheck = blocked.report?.checks.first

        #if os(macOS)
        out.append((MakeWorkspaceMac.panels == ["SETUP", "CHECK", "PACKAGE", "ACTIONS", "EXPORT"],
                    "A5 Mac Make ribbon lists SETUP, CHECK, PACKAGE, ACTIONS, EXPORT"))
        out.append((!blocked.canExport && blocked.buildBlockedReason == String(localized: "Fix 1 error first"),
                    "A5 Build is disabled with the reason while errors exist (\(blocked.buildBlockedReason ?? "enabled"))"))
        out.append((MakeWorkspaceMac.footer == MakeModel.notice, "A5 the notice is shown on the Make workspace"))
        var opened: Workspace?
        let actions = StageActions(model: design, pcb: pcb, flow: flow, sim: SimModel(), generate: GenerateModel(), open: { opened = $0 })
        if let boardCheck { blocked.open(boardCheck) { MakeWorkspaceMac.route($0, actions: actions, design: design) } }
        out.append((opened == .electronics, "A5 Fix on a board check opens Electronics (\(opened?.rawValue ?? "nothing"))"))
        #endif

        #if os(iOS)
        out.append((TouchMake.tools.map(\.title) == [String(localized: "Package"), String(localized: "Checks"), String(localized: "Print Settings"), String(localized: "Verify")],
                    "A5 iPad Make tools are Package, Checks, Print Settings, Verify"))
        out.append((!blocked.canExport && blocked.buildBlockedReason == String(localized: "Fix 1 error first"),
                    "A5 Export is disabled with the reason while errors exist (\(blocked.buildBlockedReason ?? "enabled"))"))
        out.append((TouchMake.chip == MakeModel.notice, "A5 the notice chip is shown"))
        m.outputFolder = dir.appendingPathComponent("ipad bundle", isDirectory: true)
        wait {
            await m.build(project: url, edited: ProjectFiles.isEdited(c), zip: true) { await ProjectFiles.save(url, in: c) ? url : nil }
            await m.waitIdle()
        }
        let zip = m.zipFile.map { FileManager.default.fileExists(atPath: $0.path) } ?? false
        out.append((zip && m.zipFile?.pathExtension == "zip", "A5 Export writes a zip (\(m.zipFile?.lastPathComponent ?? m.message ?? "none"))"))
        #endif
        out += saveChecks()
        return out
    }

    /// The project save and open (review of track A): one save or open at a time per window,
    /// the whole file moved into place at once with every entry it did not write kept, and the
    /// Make settings, job and zip of one project never reaching another.
    static func saveChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        #if os(macOS)
        let fm = FileManager.default
        let dir = fm.temporaryDirectory.appendingPathComponent("viaform-save-\(UUID().uuidString)", isDirectory: true)
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: dir) }
        let design = DesignModel()
        let pcb = PCBModel(sample: false)
        let flow = FlowModel(service: RustFlow(), autosave: nil)
        let c = ProjectFiles.Context(design: design, pcb: pcb, bom: BomModel(), flow: flow)
        ProjectFiles.register(c)
        let m = MakeModel.of(design, flow: flow)
        design.run("solid.box", ["length": 20, "width": 20, "height": 10, "corner": [0, 0, 0], "body_name": "Base"])
        let a = dir.appendingPathComponent("A.viaform")
        let saved = wait { await ProjectFiles.save(a, in: c) }

        // An entry a newer ViaForm wrote stays through a save.
        let thing = Data("from a newer ViaForm".utf8)
        zipPut(a, "future/thing.bin", thing)
        design.run("solid.box", ["length": 5, "width": 5, "height": 5, "corner": [40, 0, 0], "body_name": "More"])
        let resaved = wait { await ProjectFiles.save(a, in: c) }
        out.append((saved && resaved && entry(a, "future/thing.bin") == thing && entry(a, "flow.json") != nil,
                    "save keeps the entries it does not write (\(entries(a).joined(separator: ", ")))"))

        // A save that fails partway (Make settings the engine refuses) leaves the file as it was.
        m.load(project: a)
        let before = try? Data(contentsOf: a)
        let good = m.settings
        var bad = good
        bad.nozzleMM = 99
        m.settings = bad
        design.run("solid.box", ["length": 5, "width": 5, "height": 5, "corner": [80, 0, 0], "body_name": "Third"])
        let failed = wait { await ProjectFiles.save(a, in: c) }
        let leftovers = ((try? fm.contentsOfDirectory(atPath: dir.path)) ?? []).filter { $0 != "A.viaform" && $0 != "A.viaform-data" }  // the data folder holds the versions of the earlier saves (VF-42)
        out.append((!failed && before != nil && (try? Data(contentsOf: a)) == before && leftovers.isEmpty,
                    "a save that fails partway leaves the project as it was (left: \(leftovers.joined(separator: ", ")))"))
        m.settings = good

        // Two saves and an open asked for at once run one after the other, and the open reads
        // what the last save wrote.
        ProjectFiles.trace = []
        design.run("solid.box", ["length": 5, "width": 5, "height": 5, "corner": [120, 0, 0], "body_name": "Fourth"])
        let opened: Bool = wait {
            let s1 = Task { await ProjectFiles.save(a, in: c) }
            let s2 = Task { await ProjectFiles.save(a, in: c) }
            let o = Task { await ProjectFiles.open(a, in: c) }
            let first = await s1.value
            let second = await s2.value
            let reopened = await o.value
            return first && second && reopened
        }
        let trace = ProjectFiles.trace ?? []
        ProjectFiles.trace = nil
        let paired = trace.count == 6 && stride(from: 0, to: trace.count, by: 2).allSatisfy { i in
            trace[i].hasSuffix(".begin") && trace[i + 1] == trace[i].replacingOccurrences(of: ".begin", with: ".end")
        }
        out.append((opened && paired && design.snapshot.bodies.contains { $0.name == "Fourth" },
                    "overlapping saves and an open run one at a time (\(trace.joined(separator: " ")))"))

        // Make settings typed on A never reach B: not through New, not through Open.
        m.load(project: a)
        var named = m.settings
        named.printer = "A printer"
        m.settings = named
        _ = wait { await ProjectFiles.save(a, in: c) }
        ProjectFiles.newDesign(design, in: c)
        design.run("solid.box", ["length": 8, "width": 8, "height": 8, "corner": [0, 0, 0], "body_name": "Bee"])
        let b = dir.appendingPathComponent("B.viaform")
        _ = wait { await ProjectFiles.save(b, in: c) }
        let afterNew = MakeEngine.readSettings(b).printer
        _ = wait { await ProjectFiles.open(a, in: c) }
        _ = wait { await ProjectFiles.open(b, in: c) }
        design.run("solid.box", ["length": 4, "width": 4, "height": 4, "corner": [20, 0, 0], "body_name": "Bee 2"])
        _ = wait { await ProjectFiles.save(b, in: c) }
        let afterOpen = MakeEngine.readSettings(b).printer
        out.append((MakeEngine.readSettings(a).printer == "A printer" && afterNew != "A printer" && afterOpen != "A printer",
                    "the Make settings of one project are never saved into another (after New \(afterNew), after Open \(afterOpen))"))

        // A make.json from a newer ViaForm is said so and written back as it was.
        let future = Data(#"{"format":"viaform-make-settings","version":99,"printer":"Future Printer"}"#.utf8)
        zipPut(b, "make.json", future)
        _ = wait { await ProjectFiles.open(b, in: c) }
        m.load(project: b)
        let said = m.messageIsError && (m.message ?? "").contains("make.json")
        design.run("solid.box", ["length": 3, "width": 3, "height": 3, "corner": [40, 0, 0], "body_name": "Bee 3"])
        _ = wait { await ProjectFiles.save(b, in: c) }
        out.append((said && entry(b, "make.json") == future,
                    "a make.json that cannot be read is kept through a save and said so (\(m.message ?? "no message"))"))

        // Another project drops the last build's zip and stops the running job.
        _ = wait { await ProjectFiles.open(a, in: c) }
        m.load(project: a)
        wait {
            await m.build(project: a, edited: ProjectFiles.isEdited(c), zip: true) { await ProjectFiles.save(a, in: c) ? a : nil }
            await m.waitIdle()
        }
        let hadZip = m.zipFile != nil
        m.load(project: b)
        out.append((hadZip && m.zipFile == nil && m.bundle == nil, "another project drops the last build's zip (had one: \(hadZip))"))
        m.load(project: a)
        m.runChecks(project: a)
        let started = m.isRunning
        m.load(project: b)
        wait { await m.waitIdle() }
        out.append((started && m.report == nil && !m.isRunning, "a job running when the project changes reports nothing into the new one"))

        // The renders a build takes are the render store's folder.
        let renders = URL(fileURLWithPath: a.path + "-data", isDirectory: true).appendingPathComponent("renders", isDirectory: true)
        try? fm.createDirectory(at: renders, withIntermediateDirectories: true)
        try? fm.createDirectory(at: dir.appendingPathComponent("A renders", isDirectory: true), withIntermediateDirectories: true)
        out.append((MakeModel.rendersFolder(for: a)?.standardizedFileURL.path == renders.standardizedFileURL.path,
                    "a build takes the renders from <project>-data/renders (\(MakeModel.rendersFolder(for: a)?.path ?? "none"))"))
        #endif
        return out
    }

    #if os(macOS)
    /// Puts `data` into the zip at `file` as `name` (replacing it), with /usr/bin/zip.
    private static func zipPut(_ file: URL, _ name: String, _ data: Data) {
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-zip-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tmp) }
        let target = tmp.appendingPathComponent(name)
        try? FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? data.write(to: target)
        _ = run("/usr/bin/zip", ["-q", file.path, name], in: tmp)
    }

    private static func entries(_ file: URL) -> [String] {
        String(decoding: run("/usr/bin/unzip", ["-Z1", file.path]), as: UTF8.self).split(separator: "\n").map(String.init)
    }

    private static func entry(_ file: URL, _ name: String) -> Data? {
        entries(file).contains(name) ? run("/usr/bin/unzip", ["-p", file.path, name]) : nil
    }

    private static func run(_ tool: String, _ args: [String], in dir: URL? = nil) -> Data {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: tool)
        p.arguments = args
        if let dir { p.currentDirectoryURL = dir }
        let pipe = Pipe()
        p.standardOutput = pipe
        p.standardError = FileHandle.nullDevice
        guard (try? p.run()) != nil else { return Data() }
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        return data
    }
    #endif

    private static let oneError = """
    {"checks":[{"id":"board.unrouted","area":"board","severity":"error","title":"Unrouted connections","detail":"2 connections are not routed","hint":"Route the board, then run Check","target":{"stage":"electronics","object":null}}],
     "errors":1,"warnings":0,"coverage":null,"parts":[],"files":[],"dir":null,"zip":null,"manifest_sha256":null}
    """

    @discardableResult
    static func wait<T>(_ work: @escaping @MainActor () async -> T) -> T {
        var result: T?
        Task { @MainActor in result = await work() }
        let deadline = Date().addingTimeInterval(120)
        while result == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002)) }
        return result!
    }
}
