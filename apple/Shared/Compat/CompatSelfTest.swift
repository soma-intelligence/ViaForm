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
        #if os(macOS)
        out += dataPanelChecks(dir: dir, ctx: ctx, model: model)
        #endif
        return out
    }

    #if os(macOS)
    /// The Data Panel's items, the item sheet, the graph and Add Tag, driven without a window.
    @MainActor private static func dataPanelChecks(dir: URL, ctx: ProjectFiles.Context, model: CompatModel) -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let fm = FileManager.default
        let a = dir.appendingPathComponent("Hook.viaform")
        AssembleSelfTest.wait { await model.refresh(project: a) }
        guard let board = model.firstItem(kind: "board") else {
            out.append((false, "VF-42 the Data Panel checks need a board item (none)"))
            return out
        }

        // Rows: one per item, each badge is the item's label.
        let rows = DataPanelActions.rows(model.items)
        out.append((!rows.isEmpty && rows.count == model.items.count && zip(rows, model.items).allSatisfy { $0.badge == $1.label && $0.id == $1.id },
                    "VF-42 Data Panel lists items with version badges (\(rows.count) rows, \(model.items.count) items, first badge \(rows.first?.badge ?? "none"))"))

        // A firmware item that needs the board's pinout, its crate imported without the open panel.
        let boardInterfaces = zipText(a, "compat/interfaces/\(board).json")
        let provided = ((try? JSONSerialization.jsonObject(with: Data(boardInterfaces.utf8))) as? [String: Any])?["interfaces"] as? [[String: Any]] ?? []
        let pins = provided.filter { ($0["role"] as? String) == "provides" }.compactMap { $0["name"] as? String }
        let pinout = pins.first { $0.hasPrefix("pinout.") } ?? pins.first ?? "pinout.U1"
        let crate = dir.appendingPathComponent("fwcrate", isDirectory: true)
        try? fm.createDirectory(at: crate.appendingPathComponent("src"), withIntermediateDirectories: true)
        try? "pub const FW_VERSION: u32 = 3;\n".write(to: crate.appendingPathComponent("src/main.rs"), atomically: true, encoding: .utf8)
        AssembleSelfTest.wait { await model.add(["id": "fw-selftest", "name": "Selftest firmware", "kind": "firmware", "sources": [], "uses": [["item": board, "interface": pinout]]]) }
        AssembleSelfTest.wait { await DataPanelActions.importFirmware(folder: crate, into: "fw-selftest", compat: model, project: a) }
        AssembleSelfTest.wait { await DataPanelActions.importFirmware(folder: crate, into: nil, compat: model, project: a) }
        let importedNew = model.items.contains { $0.kind == "firmware" && $0.id == "fw-fwcrate" }
        out.append((model.error == nil && importedNew, "VF-42 a firmware folder imports without the open panel (\(model.error ?? "no error"), new item \(importedNew))"))
        _ = AssembleSelfTest.wait { await model.stage(staging: a, project: a, design: ctx.design) }
        AssembleSelfTest.wait { await model.record(project: a, message: "Selftest firmware") }
        AssembleSelfTest.wait { await model.refresh(project: a) }

        // The item sheet: the timeline and the Compatibility tab of the board.
        let state = ItemDetailState(item: board, compat: model, project: a)
        AssembleSelfTest.wait { await state.load() }
        state.tab = .compatibility
        let newestFirst = ItemTimeline.ordered(model.timeline).map(\.number)
        out.append((!model.timeline.isEmpty && newestFirst == newestFirst.sorted(by: >) && state.tab == .compatibility && model.graph != nil && !state.reasons.isEmpty
                    && state.reasons.allSatisfy { !CompatGraphLayout.sentence($0, in: model.graph!).isEmpty },
                    "VF-42 an item opens its timeline and Compatibility tab (\(model.timeline.count) versions, \(state.reasons.count) reasons, \(state.latestGoodLine))"))

        // The graph: firmware needs the board, so the board sits to its right.
        let fwState = ItemDetailState(item: "fw-selftest", compat: model, project: a)
        AssembleSelfTest.wait { await fwState.load() }
        let columns = model.graph.map { CompatGraphLayout.columns($0, root: "fw-selftest") } ?? [:]
        out.append(((columns[board] ?? -9) > (columns["fw-selftest"] ?? 9),
                    "VF-42 the graph puts the board to the right of the firmware (board column \(columns[board].map(String.init) ?? "none"), firmware \(columns["fw-selftest"].map(String.init) ?? "none"), \(model.graph?.edges.count ?? 0) edges)"))

        // Add Tag names the version.
        AssembleSelfTest.wait { await state.addTag("rev-a", to: nil) }
        let tagged = DataPanelActions.rows(model.items).first { $0.id == board }?.badge
        out.append((model.error == nil && tagged == "rev-a", "VF-42 Add Tag names the version (badge \(tagged ?? "none"), \(model.error ?? "no error"))"))
        AssembleSelfTest.wait { await state.addTag("rev b", to: nil) }
        out.append((model.error != nil, "VF-42 a tag with a space is refused with a reason (\(model.error ?? "no error"))"))

        // A failed detail load leaves nothing of the previous item.
        AssembleSelfTest.wait { await model.loadDetail(item: "no-such-item", project: a) }
        // The engine does not fail for an unknown item (empty answers), so this checks the reset, not an error path.
        out.append((model.timeline.isEmpty && model.edges.isEmpty && (model.graph?.nodes.isEmpty ?? true) && model.usedBy.isEmpty,
                    "VF-42 loading another item shows nothing of the previous item's timeline and graph (\(model.timeline.count) versions, \(model.edges.count) edges, \(model.graph?.nodes.count ?? -1) nodes, good \(model.latestGood.map { "\($0)" } ?? "nil"), error \(model.error ?? "none"))"))
        // Overlapping loads: A then B leave B's timeline and graph.
        AssembleSelfTest.wait { await model.loadDetail(item: "fw-selftest", project: a) }
        let wantTimeline = model.timeline.map(\.vref), wantNodes = Set(model.graph?.nodes.map(\.item) ?? [])
        AssembleSelfTest.wait { await model.loadDetail(item: board, project: a) }
        let otherTimeline = model.timeline.map(\.vref)
        AssembleSelfTest.wait {
            async let first: Void = model.loadDetail(item: board, project: a)
            async let second: Void = model.loadDetail(item: "fw-selftest", project: a)
            _ = await (first, second)
        }
        out.append((model.timeline.map(\.vref) == wantTimeline && Set(model.graph?.nodes.map(\.item) ?? []) == wantNodes && wantTimeline != otherTimeline,
                    "VF-42 two overlapping loads for A then B leave B's timeline and graph (\(model.timeline.count) versions, \(wantNodes.count) nodes)"))

        // A folder imported again goes into its item, not into a second one.
        AssembleSelfTest.wait { await DataPanelActions.importFirmware(folder: crate, into: nil, compat: model, project: a) }
        out.append((model.error == nil && model.items.filter { $0.id == "fw-fwcrate" }.count == 1, "VF-42 importing the same firmware folder twice makes one item (\(model.error ?? "no error"))"))
        out.append((DataPanelActions.sortedConnectors(["J10", "J2", "P1", "CN3", "JP1", "J", "R5"]) == ["CN3", "J2", "J10", "P1"], "VF-42 connectors are J, P and CN references in numeric order"))

        out += acceptChecks(a: a, ctx: ctx, model: model, board: board)
        // An action clears the error of the one before.
        model.error = "old"
        AssembleSelfTest.wait { await model.loadDetail(item: board, project: a) }
        out.append((model.error == nil, "VF-42 a new action clears the previous error (\(model.error ?? "none"))"))
        return out
    }

    /// Two broken links on one board, one accepted: the other stays broken.
    @MainActor private static func acceptChecks(a: URL, ctx: ProjectFiles.Context, model: CompatModel, board: String) -> [(Bool, String)] {
        let key = ObjectIdentifier(ctx.design)
        let connectors = (ctx.pcb.project?.components ?? []).filter { DataPanelActions.sortedConnectors([$0.reference]).count == 1 && $0.pins.contains { $0.net != nil } }
        let used = model.items.first { $0.kind == "cable" }?.name ?? ""
        guard let second = connectors.first(where: { !used.contains($0.reference) && $0.reference != connectors.first?.reference }) ?? (connectors.count > 1 ? connectors[1] : nil),
              let net = second.pins.compactMap(\.net).first else {
            return [(false, "VF-42 accepting one broken edge needs a second connector with a net (connectors \(connectors.map(\.reference)))")]
        }
        AssembleSelfTest.wait { await model.cableFrom(connector: second.reference, board: board, project: a) }
        ctx.pcb.run("net.rename", ["id": net, "name": "SELFTEST_RENAMED_2"])
        ProjectFiles.confirmImpact[key] = { _ in true }
        let saved = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        ProjectFiles.confirmImpact[key] = nil
        AssembleSelfTest.wait { await model.refresh(project: a) }
        AssembleSelfTest.wait { await model.loadBroken(project: a) }
        let counts = model.brokenRequirements.mapValues(\.count)
        let state = ItemDetailState(item: board, compat: model, project: a)
        AssembleSelfTest.wait { await state.load() }
        let broken = state.reasons.filter { $0.state == .broken && $0.provider == board }
        var out: [(Bool, String)] = [(saved && broken.count >= 2 && counts.values.filter { $0 >= 1 }.count >= 2,
                                      "VF-42 two cables are broken after the board changed (\(broken.count) broken edges, per item \(counts))")]
        guard let one = broken.first, let other = broken.last, one.id != other.id else { return out }
        func accepted(_ item: String, _ use: String) -> String? {
            let d = (try? JSONSerialization.jsonObject(with: Data(zipText(a, "items/\(item).json").utf8))) as? [String: Any]
            return (d?["accepted"] as? [String: String])?[use]
        }
        let oneBefore = accepted(one.requirer, one.interface), otherBefore = accepted(other.requirer, other.interface)
        AssembleSelfTest.wait { await state.accept(one) }
        // The acceptance is a pending change of the requirer: it reaches the project with the next save.
        ProjectFiles.confirmImpact[key] = { _ in true }
        let resaved = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        ProjectFiles.confirmImpact[key] = nil
        AssembleSelfTest.wait { await model.refresh(project: a) }
        AssembleSelfTest.wait { await state.load() }
        let otherNow = state.reasons.first { $0.requirer == other.requirer && $0.interface == other.interface }?.state
        let oneAfter = accepted(one.requirer, one.interface), otherAfter = accepted(other.requirer, other.interface)
        out.append((resaved && model.error == nil && state.acceptedPending == 1 && oneBefore != nil && oneAfter != oneBefore && otherAfter == otherBefore && otherNow == .broken,
                    "VF-42 accepting one broken edge leaves the other broken (\(one.requirer) accepted contract changed: \(oneAfter != oneBefore), \(other.requirer) unchanged: \(otherAfter == otherBefore), now \(otherNow?.title ?? "none"), \(model.error ?? "no error"))"))
        return out
    }

    /// One zip entry as text.
    private static func zipText(_ url: URL, _ entry: String) -> String {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
        p.arguments = ["-p", url.path, entry]
        let pipe = Pipe()
        p.standardOutput = pipe
        p.standardError = FileHandle.nullDevice
        guard (try? p.run()) != nil else { return "" }
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        return String(decoding: data, as: UTF8.self)
    }
    #endif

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
        // A project that was never saved has no history: read only mode shows an empty state and creates nothing.
        let none = VersionsModel()
        let missing = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-no-history-\(getpid())/Never.viaform-data/history", isDirectory: true)
        none.projectHistory = missing
        AssembleSelfTest.wait { await none.open() }
        out.append((!none.opened && none.hasNoHistory && none.error == nil && !FileManager.default.fileExists(atPath: missing.path),
                    "VF-42 a read only Versions screen on a project without history shows an empty state and creates nothing"))
        let app = VersionsModel()
        out.append((!app.isReadOnly && app.path == VersionsModel.repositoryURL, "VF-42 without a project the Versions screen keeps the app repository"))
        return out
    }
}
