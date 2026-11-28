import Foundation

/// The compat checks (VF-42). `--compat-selftest` runs only these once the window is up, prints
/// them and quits (0 when all pass). The shared `checks()` is what Tasks 12 to 14 add theirs to.
enum CompatSelfTest {
    @MainActor static func runIfAsked() {
        guard ProcessInfo.processInfo.arguments.contains("--compat-selftest") else { return }
        let results = checks()
        for (ok, what) in results { print(ok ? "PASS" : "FAIL", what) }
        let failed = results.filter { !$0.0 }.count
        print(failed == 0 ? "ALL PASS" : "\(failed) FAILED")
        fflush(stdout)
        exit(failed == 0 ? 0 : 1)
    }

    @MainActor static func checks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let fm = FileManager.default
        let dir = fm.temporaryDirectory.appendingPathComponent("viaform-compat-selftest-\(getpid())", isDirectory: true)
        try? fm.removeItem(at: dir)
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: dir) }

        let url = dir.appendingPathComponent("Hand.viaform")
        out.append((CompatModel.historyURL(for: url).path.hasSuffix(".viaform-data/history"),
                    "VF-42 the history lives in <Name>.viaform-data/history"))

        // The bundled HandKit sample, saved to a temp project.
        let design = DesignModel(), flow = FlowModel(), asm = AssembleModel()
        asm.attach(design: design, flow: flow)
        let ctx = ProjectFiles.Context(design: design, pcb: PCBModel(sample: false), bom: BomModel(), flow: flow, assemble: asm)
        let opened = AssembleSelfTest.wait { await SampleProjects.open(.hand, in: ctx) }
        let saved = AssembleSelfTest.wait { await ctx.bom.saveProject(url, design: design, pcb: ctx.pcb) }
        // The assembly goes into the project the way the app's Save does it.
        let wroteAssembly = asm.saveInto(url) == nil
        out.append((opened && saved && wroteAssembly && fm.fileExists(atPath: url.path), "VF-42 the HandKit sample opens and saves to a project"))

        // Discover and add. The Save hook (Task 12) does stage and record; here they run directly.
        let model = CompatModel.of(design)
        AssembleSelfTest.wait { await model.addSuggested(project: url) }
        let before = model.items
        let kinds = Set(before.map(\.kind))
        out.append((kinds.contains("board") && kinds.contains("assembly") && kinds.contains("part"),
                    "VF-42 addSuggested gives a board, an assembly and a part (\(before.count) items: \(kinds.sorted()))"))
        out.append((model.error == nil, "VF-42 no engine error so far (\(model.error ?? "none"))"))

        let breaks = AssembleSelfTest.wait { await model.stage(staging: url, project: url, design: design) }
        out.append((breaks != nil, "VF-42 the stage writes the compat entries into the saved project (\(model.error ?? "ok"))"))
        AssembleSelfTest.wait { await model.record(project: url, message: "Saved Hand.viaform") }
        AssembleSelfTest.wait { await model.refresh(project: url) }
        let ours = model.items
        out.append((!ours.isEmpty && ours.allSatisfy { $0.number == 1 },
                    "VF-42 every item is at version 1 after the save's record (\(ours.map { "\($0.id)#\($0.number)" }.prefix(4)))"))
        out.append((Set(ours.map(\.id)) == Set(before.map(\.id)), "VF-42 refresh lists the items that were added"))

        // Detail: the timeline of one item has its one version.
        if let first = ours.first {
            AssembleSelfTest.wait { await model.loadDetail(item: first.id, project: url) }
            out.append((model.timeline.count == 1 && model.graph != nil, "VF-42 an item's timeline holds its version and the graph loads (\(model.timeline.count))"))
        } else {
            out.append((false, "VF-42 an item's timeline holds its version and the graph loads (no item)"))
        }

        // A bad op reports the engine's message and leaves the model usable.
        model.error = nil
        AssembleSelfTest.wait { await model.remove("") }
        out.append((model.items.count == ours.count, "VF-42 a failed command leaves the items as they were"))
        model.error = nil

        out += versionsChecks(project: url)
        out += saveHookChecks(dir: dir, ctx: ctx, model: model)
        return out
    }

    /// The Save hook, the impact sheet and the evidence hooks, through the app's own save path.
    @MainActor private static func saveHookChecks(dir: URL, ctx: ProjectFiles.Context, model: CompatModel) -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let fm = FileManager.default
        let a = dir.appendingPathComponent("Hook.viaform"), b = dir.appendingPathComponent("Hook Copy.viaform")
        // The HandKit sample's board is empty: the drone sample's has connectors J1 to J6 with nets.
        ctx.pcb.loadSample()
        let saved = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        AssembleSelfTest.wait { await model.refresh(project: a) }
        let boardItem = model.firstItem(kind: "board")
        let boardNumber = model.items.first { $0.id == boardItem }?.number ?? 0
        out.append((saved && boardNumber == 1 && model.error == nil && fm.fileExists(atPath: CompatModel.historyURL(for: a).path),
                    "VF-42 a save records version 1 of every item in the project history (\(boardNumber), \(model.error ?? "no error"))"))

        // A cable from a board connector, saved; then the connector pin's net is renamed.
        let connector = ctx.pcb.project?.components.first { c in
            ["J", "P", "CN"].contains { c.reference.hasPrefix($0) } && c.pins.contains { $0.net != nil }
        }
        guard let boardItem, let connector, let net = connector.pins.compactMap(\.net).first else {
            out.append((false, "VF-42 the sample board has a connector with a net to break (board \(boardItem ?? "none"), components \(ctx.pcb.project?.components.map(\.reference) ?? []))"))
            return out
        }
        AssembleSelfTest.wait { await model.cableFrom(connector: connector.reference, board: boardItem, project: a) }
        let cable = model.items.first { $0.kind == "cable" }?.id
        let savedCable = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        out.append((savedCable && cable != nil && model.error == nil, "VF-42 a cable from \(connector.reference) saves as an item (\(cable ?? "none"), \(model.error ?? "no error"))"))

        ctx.pcb.run("net.rename", ["id": net, "name": "SELFTEST_RENAMED"])
        let before = (try? Data(contentsOf: a)) ?? Data()
        var asked: [CompatBreak] = []
        let key = ObjectIdentifier(ctx.design)
        ProjectFiles.confirmImpact[key] = { breaks in asked = breaks; return false }
        let cancelled = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        let after = (try? Data(contentsOf: a)) ?? Data()
        out.append((!cancelled && asked.count == 1 && before == after && !before.isEmpty,
                    "VF-42 a breaking save shows the impact sheet (\(asked.count) breaks: \(asked.first?.reason ?? "none"), file unchanged: \(before == after))"))
        out.append((ctx.bom.message?.contains("Save cancelled") == true, "VF-42 a cancelled save says why (\(ctx.bom.message ?? "no message"))"))

        ProjectFiles.confirmImpact[key] = { breaks in asked = breaks; return true }
        let anyway = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        AssembleSelfTest.wait { await model.refresh(project: a) }
        let newNumber = model.items.first { $0.id == boardItem }?.number ?? 0
        out.append((anyway && newNumber == boardNumber + 1, "VF-42 Save Anyway saves and records a new version (board V\(boardNumber) to V\(newNumber))"))
        ProjectFiles.confirmImpact[key] = nil

        // A stage that failed keeps the project's compat entries (no owned entry is dropped).
        #if os(macOS)
        CompatModel.failStageForTests = true
        let failedStage = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        CompatModel.failStageForTests = false
        out.append((failedStage && zipNames(a).contains("items/\(boardItem).json"), "VF-42 a save without compat keeps items (\(zipNames(a).filter { $0.hasPrefix("items/") }.count) item files)"))
        model.error = nil
        #endif

        // Save As copies the history when the new project has none; the old one stays as it was.
        func versions(_ p: URL) -> [String] {
            AssembleSelfTest.wait { await model.loadDetail(item: boardItem, project: p) }
            return model.timeline.map(\.vref)
        }
        func files(_ p: URL) -> Int {
            (fm.enumerator(atPath: CompatModel.historyURL(for: p).path)?.allObjects.count) ?? 0
        }
        let aVersions = versions(a), aFiles = files(a)
        let copied = AssembleSelfTest.wait { await ProjectFiles.save(b, in: ctx) }
        let bVersions = versions(b)
        out.append((copied && aVersions.count >= 2 && Set(aVersions).isSubset(of: Set(bVersions)) && bVersions.count >= aVersions.count,
                    "VF-42 Save As copies the history (board: \(aVersions.count) versions in the original, \(bVersions.count) in the copy)"))
        out.append((versions(a) == aVersions && files(a) == aFiles, "VF-42 Save As leaves the original's history untouched (\(files(a)) files)"))
        AssembleSelfTest.wait { await model.refresh(project: a) }

        // A pending impact request is answered with Cancel when its window goes away.
        let prompt = ImpactPrompt()
        var answer: Bool?
        Task { @MainActor in answer = await prompt.ask([CompatBreak(["requirer": "x", "provider": "y", "interface": "i", "reason": "r"])!]) }
        let waitUntil = Date().addingTimeInterval(10)
        while prompt.request == nil, Date() < waitUntil { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        let shown = prompt.request != nil
        prompt.cancelPending()
        while answer == nil, Date() < waitUntil { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        out.append((shown && answer == false && prompt.request == nil, "VF-42 a pending impact request is answered false when its window disappears (\(answer.map { "\($0)" } ?? "still waiting"))"))

        // Interference with adjacent pairs adds evidence to the model.
        guard let asm = ctx.assemble else { return out }
        let evidenceBefore = model.evidenceAdded
        asm.checkInterference(includeAdjacent: true)
        let deadline = Date().addingTimeInterval(60)
        while Date() < deadline, asm.runningChecks["interference"] != nil || model.evidenceAdded == evidenceBefore {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
        out.append((model.evidenceAdded > evidenceBefore, "VF-42 interference with adjacent pairs adds evidence (\(model.evidenceAdded - evidenceBefore) entries)"))
        return out
    }

    #if os(macOS)
    /// The entry names of a zip.
    private static func zipNames(_ url: URL) -> [String] {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
        p.arguments = ["-Z1", url.path]
        let pipe = Pipe()
        p.standardOutput = pipe
        p.standardError = FileHandle.nullDevice
        guard (try? p.run()) != nil else { return [] }
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        return String(decoding: data, as: UTF8.self).split(separator: "\n").map(String.init)
    }
    #endif

    /// The Versions screen on a project history never writes to it.
    @MainActor private static func versionsChecks(project: URL) -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let v = VersionsModel()
        v.projectHistory = CompatModel.historyURL(for: project)
        out.append((v.isReadOnly && v.path == CompatModel.historyURL(for: project), "VF-42 Versions on a project history reads that history"))
        let history = v.path
        let beforeEntries = (try? FileManager.default.contentsOfDirectory(atPath: history.path)) ?? []
        let wrote = AssembleSelfTest.wait { await v.commit(message: "nope") }
        AssembleSelfTest.wait { await v.createBranch("nope", at: nil) }
        AssembleSelfTest.wait { await v.checkout("nope") }
        let afterEntries = (try? FileManager.default.contentsOfDirectory(atPath: history.path)) ?? []
        out.append((!wrote && v.error == nil && !v.opened && beforeEntries == afterEntries,
                    "VF-42 Versions screen on a project history is read only: no commit, branch or checkout"))
        AssembleSelfTest.wait { await v.open() }
        let commits = v.revisions.count
        let again = AssembleSelfTest.wait { await v.commit(message: "nope") }
        AssembleSelfTest.wait { await v.refresh() }
        out.append((v.opened && !again && v.revisions.count == commits && commits == 1,
                    "VF-42 a read only commit makes no revision (\(commits) before, \(v.revisions.count) after)"))
        let app = VersionsModel()
        out.append((!app.isReadOnly && app.path == VersionsModel.repositoryURL, "VF-42 without a project the Versions screen keeps the app repository"))
        return out
    }
}
