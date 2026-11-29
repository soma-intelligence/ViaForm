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
        let named = ["Body1", "Body10", "Body2", "Body11", "Body3"].compactMap { CompatItem(["id": $0.lowercased(), "name": $0]) }
        let order = CompatItemActions.rows(named).map(\.name)
        out.append((order == ["Body1", "Body2", "Body3", "Body10", "Body11"], "VF-42 items sort in natural order (\(order))"))
        let dirtyNow = ours.filter(\.dirty).map(\.id)
        out.append((dirtyNow.isEmpty, "VF-42 no item is changed right after the save's record (\(dirtyNow.count) of \(ours.count) changed: \(dirtyNow.prefix(3)))"))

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

        out += graphLayoutChecks()
        out += versionsChecks(project: url)
        out += saveHookChecks(dir: dir, ctx: ctx, model: model)
        #if os(macOS)
        out += dataPanelChecks(dir: dir, ctx: ctx, model: model)
        #endif
        #if os(iOS)
        out += touchLibraryChecks(dir: dir, model: model)
        #endif

        // A removed item stays out of the list after the next refresh.
        if let gone = model.items.first(where: { $0.kind == "part" })?.id, let p = model.project {
            AssembleSelfTest.wait { await model.remove(gone) }
            AssembleSelfTest.wait { await model.refresh(project: p) }
            out.append((model.error == nil && !model.items.contains { $0.id == gone },
                        "VF-42 a removed item does not come back on the next refresh (\(gone), \(model.error ?? "no error"))"))
        } else {
            out.append((false, "VF-42 a removed item does not come back on the next refresh (no part item)"))
        }

        // Opening another project in the window shows none of the last one's items.
        let plain = dir.appendingPathComponent("Plain.viaform")
        let plainSaved = AssembleSelfTest.wait { await ctx.bom.saveProject(plain, design: design, pcb: ctx.pcb) }
        let hadItems = !model.items.isEmpty
        let reopened = AssembleSelfTest.wait { await ProjectFiles.open(plain, in: ctx) }
        let clearedOnOpen = model.items.isEmpty && model.project == nil
        AssembleSelfTest.wait { await model.refresh(project: plain) }
        out.append((plainSaved && hadItems && reopened && clearedOnOpen && model.items.isEmpty,
                    "VF-42 opening another project shows none of the last one's items (cleared on open \(clearedOnOpen), \(model.items.count) items after refresh)"))

        // Opening a design file (.sc) clears the last project's items too.
        AssembleSelfTest.wait { await model.refresh(project: url) }
        let hadHandItems = !model.items.isEmpty
        let sc = dir.appendingPathComponent("Plain.sc")
        design.save(to: sc)
        ProjectFiles.open(sc, design: design, in: ctx)
        out.append((hadHandItems && model.items.isEmpty && model.project == nil,
                    "VF-42 opening a design file shows none of the last project's items (had items \(hadHandItems), \(model.items.count) after open)"))
        return out
    }

    /// The graph layout rule for a crowded column (shared by Mac and iPad).
    @MainActor private static func graphLayoutChecks() -> [(Bool, String)] {
        // A crowded column folds into a "+N" node; the root's broken edge stays visible; expanding
        // lists every node without overlap; edge labels go away past the threshold of drawn edges.
        let crowdedNodes = (0..<20).map { CompatGraph.Node(id: "n\($0)", item: "n\($0)", kind: "part", label: "n\($0)") }
            + [CompatGraph.Node(id: "root", item: "root", kind: "assembly", label: "root")]
        let crowdedEdges = (0..<20).compactMap { i in
            CompatEdge(["requirer_item": "root", "provider_item": "n\(i)", "requirer": "root@a", "provider": "n\(i)@a",
                        "interface": "envelope.n\(i)", "state": i == 17 ? "broken" : "compatible"])
        }
        let crowded = CompatGraph(nodes: crowdedNodes, edges: crowdedEdges)
        let small = CGSize(width: 420, height: 220)
        let folded = CompatGraphLayout.place(crowded, root: "root", size: small)
        let step = CompatGraphLayout.Metrics.nodeHeight
        func apart(_ plan: CompatGraphLayout.Placement) -> Bool {
            let ys = (Array(plan.spots.values) + plan.more.map(\.center)).filter { abs($0.x - (plan.spots["n0"]?.x ?? plan.more.first?.center.x ?? 0)) < 1 }.map(\.y).sorted()
            return zip(ys, ys.dropFirst()).allSatisfy { $1 - $0 >= step }
        }
        let opened = CompatGraphLayout.place(crowded, root: "root", size: small, expanded: Set(folded.more.map(\.column)))
        let fewer = CompatGraph(nodes: Array(crowdedNodes.prefix(3)) + [crowdedNodes[20]], edges: Array(crowdedEdges.prefix(3)))
        let sparse = CompatGraphLayout.place(fewer, root: "root", size: small)
        return [(folded.more.count == 1 && folded.spots["n17"] != nil && folded.spots.count + folded.more[0].hidden == 21
                    && apart(folded) && folded.labelsEdges && !opened.labelsEdges && opened.more.isEmpty && opened.spots.count == 21 && apart(opened)
                    && opened.height > small.height && sparse.more.isEmpty && sparse.labelsEdges,
                    "VF-42 a crowded graph column folds into a +N node that expands, keeps the broken edge, and drops edge labels past \(CompatGraphLayout.Metrics.labelledEdges) drawn edges (shown \(folded.spots.count), hidden \(folded.more.first?.hidden ?? 0), opened height \(Int(opened.height)))")]
    }

    #if os(iOS)
    /// The iPad item library and item sheet, driven without a window.
    @MainActor private static func touchLibraryChecks(dir: URL, model: CompatModel) -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let a = dir.appendingPathComponent("Hook.viaform")
        AssembleSelfTest.wait { await model.refresh(project: a) }

        let tiles = TouchItemsLibrary.tiles(model.items)
        out.append((!tiles.isEmpty && tiles.count == model.items.count
                    && zip(tiles, CompatItemActions.ordered(model.items)).allSatisfy { $0.id == $1.id && $0.badge == $1.label && !$0.badge.isEmpty },
                    "VF-42 the library grid shows one tile per item with its badge (\(tiles.count) tiles, \(model.items.count) items, first badge \(tiles.first?.badge ?? "none"))"))

        // The item sheet of the item that has the most edges: its timeline and one row per edge.
        var best: (id: String, edges: Int)?
        for item in model.items {
            AssembleSelfTest.wait { await model.loadDetail(item: item.id, project: a) }
            if model.edges.count > (best?.edges ?? 0) { best = (item.id, model.edges.count) }
        }
        if let best {
            let state = ItemDetailState(item: best.id, compat: model, project: a)
            AssembleSelfTest.wait { await state.load() }
            let graph = model.graph
            out.append((!model.timeline.isEmpty && state.reasons.count == best.edges && graph != nil
                        && state.reasons.allSatisfy { !CompatGraphLayout.sentence($0, in: graph!).isEmpty && !$0.interface.isEmpty },
                        "VF-42 the item sheet lists the edges (\(best.id): \(model.timeline.count) versions, \(state.reasons.count) edges)"))
        } else {
            out.append((false, "VF-42 the item sheet lists the edges (no item has an edge)"))
        }

        out.append((TouchItemSheet.showsGraph(idiom: .pad) && !TouchItemSheet.showsGraph(idiom: .phone)
                    && !TouchItemSheet.showsGraph(idiom: .unspecified),
                    "VF-42 the graph shows on iPad only"))
        return out
    }
    #endif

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
        out.append((!rows.isEmpty && rows.count == model.items.count && zip(rows, CompatItemActions.ordered(model.items)).allSatisfy { $0.badge == $1.label && $0.id == $1.id },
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
        // Uses: the firmware lists the board pinout it was added with, and turns it off and on.
        let use = CompatUse(item: board, interface: pinout)
        let listed = fwState.useChoices.contains(use) && fwState.uses(use)
        AssembleSelfTest.wait { await fwState.setUse(use, on: false) }
        AssembleSelfTest.wait { await fwState.loadUses() }
        let turnedOff = !fwState.uses(use)
        AssembleSelfTest.wait { await fwState.setUse(use, on: true) }
        AssembleSelfTest.wait { await fwState.loadUses() }
        out.append((listed && turnedOff && fwState.uses(use) && model.error == nil,
                    "VF-42 a firmware item's Uses lists the board pinout and turns it off and on (\(fwState.useChoices.count) choices, \(model.error ?? "no error"))"))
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
        // Two tasks on the main actor start in order: A first, then B, with A still waiting on the engine.
        AssembleSelfTest.wait {
            let first = Task { @MainActor in await model.loadDetail(item: board, project: a) }
            let second = Task { @MainActor in await model.loadDetail(item: "fw-selftest", project: a) }
            await first.value
            await second.value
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

    /// A broken cable edge offers no Accept, only a hint; a firmware's too.
    @MainActor private static func acceptChecks(a: URL, ctx: ProjectFiles.Context, model: CompatModel, board: String) -> [(Bool, String)] {
        let key = ObjectIdentifier(ctx.design)
        let connectors = (ctx.pcb.project?.components ?? []).filter { DataPanelActions.sortedConnectors([$0.reference]).count == 1 && $0.pins.contains { $0.net != nil } }
        guard let second = connectors.dropFirst().first, let net = second.pins.compactMap(\.net).first else {
            return [(false, "VF-42 the broken cable checks need a second connector with a net (connectors \(connectors.map(\.reference)))")]
        }
        AssembleSelfTest.wait { await model.cableFrom(connector: second.reference, board: board, project: a) }
        ctx.pcb.run("net.rename", ["id": net, "name": "SELFTEST_RENAMED_2"])
        ProjectFiles.confirmImpact[key] = { _ in true }
        let saved = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        ProjectFiles.confirmImpact[key] = nil
        // The Accept counts follow a save's refresh without an explicit loadBroken call.
        let loadsBefore = model.brokenLoads
        AssembleSelfTest.wait { await model.refresh(project: a) }
        let followed = model.brokenLoads == loadsBefore + 1
        let state = ItemDetailState(item: board, compat: model, project: a)
        AssembleSelfTest.wait { await state.load() }
        let broken = state.reasons.filter { $0.state == .broken && $0.provider == board }
        var out: [(Bool, String)] = [(saved && broken.count >= 2, "VF-42 two cables are broken after the board changed (\(broken.count) broken edges; saved \(saved); all \(state.reasons.map { "\($0.requirer)>\($0.interface):\($0.state):\($0.cause ?? "-")" }))")]
        out.append((followed, "VF-42 a refresh after a save re-reads the Accept counts (\(model.brokenLoads - loadsBefore) reads)"))
        // The counts that come with the items equal the ones one depth 1 graph per item gave, and
        // so do the ones the light call reads.
        let fromItems = model.brokenRequirements
        let fromGraphs = AssembleSelfTest.wait { await model.brokenByGraphs(project: a) }
        AssembleSelfTest.wait { await model.loadBroken(project: a) }
        out.append((fromItems == fromGraphs && model.brokenRequirements == fromGraphs,
                    "VF-42 the Accept counts from compat.items equal the per-item graph counts on HandKit (\(fromItems.count) items by items, \(fromGraphs.count) by graphs, \(model.brokenRequirements.count) by compat.broken)"))
        let actions = broken.map { state.action(for: $0) }
        out.append((!actions.isEmpty && actions.allSatisfy { $0 == .hint("Edit the cable to match") } && model.brokenRequirements.isEmpty,
                    "VF-42 Accept is not offered on a broken cable edge, only a hint (\(actions.count) edges, accept counts \(model.brokenRequirements.mapValues(\.count)))"))
        let fw = CompatEdge(["requirer_item": "fw-selftest", "provider_item": board, "requirer": "fw-selftest@x", "provider": "x@y", "interface": "pinout.U1", "state": "broken"])
        let part = model.items.first { $0.kind == "part" }
        func partEdge(_ extra: [String: Any]) -> CompatEdge? {
            part.flatMap { CompatEdge(["requirer_item": $0.id, "provider_item": board, "requirer": "\($0.id)@x", "provider": "x@y", "interface": "outline", "state": "broken"].merging(extra) { $1 }) }
        }
        out.append((fw.map { state.action(for: $0) } == .hint("Change the firmware to match")
                    && partEdge(["cause": "contract", "acceptable": true]).map { state.action(for: $0) } == .accept,
                    "VF-42 a broken firmware edge gets a hint and an acceptable broken part edge gets Accept"))
        out.append((partEdge(["cause": "evidence", "acceptable": false]).map { state.action(for: $0) } == .hint("Fix it and run the check again")
                    && partEdge(["cause": "contract", "acceptable": false]).map { state.action(for: $0) } == .hint("Change the part to match")
                    && partEdge(["cause": "missing", "acceptable": false]).map { state.action(for: $0) } == .hint("Nothing provides this any more"),
                    "VF-42 Accept is hidden on a part edge broken by a failed check, a joint or a missing provider"))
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
        // A plain design's first save starts the project from nothing (it takes no edit of the
        // project the window held before, see `compat.stage`); the items are added to that project
        // and its next Save records them.
        _ = AssembleSelfTest.wait { await ProjectFiles.save(a, in: ctx) }
        AssembleSelfTest.wait { await model.addSuggested(project: a) }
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
        // Save As onto a project that already has a history asks which one stays.
        ctx.flow.adoptSavedProject(a)
        let historyKey = ObjectIdentifier(ctx.design)
        let bBefore = versions(b), bFiles = files(b)
        var askedNames: [String] = []
        ProjectFiles.confirmHistory[historyKey] = { name in askedNames.append(name); return .cancel }
        let askCancelled = !AssembleSelfTest.wait { await ProjectFiles.save(b, in: ctx) }
        out.append((askCancelled && askedNames == ["Hook Copy.viaform"] && versions(b) == bBefore && files(b) == bFiles && versions(a) == aVersions,
                    "VF-42 Save As onto a project with a history asks, and Cancel leaves both untouched (asked \(askedNames), \(bBefore.count) versions kept)"))
        ProjectFiles.confirmHistory[historyKey] = { _ in .keep }
        let askKept = AssembleSelfTest.wait { await ProjectFiles.save(b, in: ctx) }
        out.append((askKept && Set(bBefore).isSubset(of: Set(versions(b))), "VF-42 keeping the history records this save on top of it (\(versions(b).count) versions, was \(bBefore.count))"))
        ProjectFiles.confirmHistory[historyKey] = { _ in .replace }
        let askReplaced = AssembleSelfTest.wait { await ProjectFiles.save(b, in: ctx) }
        let leftovers = ((try? fm.contentsOfDirectory(atPath: CompatModel.historyURL(for: b).deletingLastPathComponent().path)) ?? []).filter { $0.hasPrefix("history.replaced") }
        out.append((askReplaced && Set(versions(b)) == Set(versions(a)) && leftovers.isEmpty,
                    "VF-42 replacing the history gives the project the source's and leaves no backup (\(versions(b).count) versions, leftovers \(leftovers))"))
        ProjectFiles.confirmHistory[historyKey] = nil
        // The window goes back to Hook.viaform: the checks below name it, and a save names the
        // file its window holds (the compat state follows that file).
        ctx.flow.adoptSavedProject(a)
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
