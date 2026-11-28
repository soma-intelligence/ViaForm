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
        return out
    }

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
