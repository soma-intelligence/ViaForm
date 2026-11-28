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
        return out
    }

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
