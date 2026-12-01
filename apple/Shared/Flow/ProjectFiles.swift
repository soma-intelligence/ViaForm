import Foundation
import SwiftUI
import ViaFormFFI

/// The `.viaform` project as one document: the design, the board and the bill of materials
/// (written by the BOM engine) and the pipeline (`flow.json`, written by the flow core). Every
/// Save and Open that touches a project goes through here, so the pipeline is never left
/// behind; a design file (`.sc`) keeps a pipeline of its own as an autosave keyed by its path.
///
/// Save and Open run off the main actor (UI-UX-AUDIT P0-11): the BOM's queue holds the design
/// and board sessions while the engine writes or reads the file, and the pipeline's `flow.json`
/// is written or read by a pipeline handle of its own on a worker. The window shows what runs
/// (`ProjectActivity`) and an Open that fails offers Try Again.
@MainActor
enum ProjectFiles {
    /// The models of a project window. The Generate study and the assembly are optional (the
    /// iPad and the legacy window have no assembly screen).
    struct Context {
        let design: DesignModel
        let pcb: PCBModel
        let bom: BomModel
        let flow: FlowModel
        var generate: GenerateModel? = nil
        var assemble: AssembleModel? = nil
    }

    /// What "edited" compares (P0-2): the design and board revisions, the BOM's, the
    /// pipeline's and the drawing's own edit counts, the Generate study's setup and the
    /// assembly's document.
    struct Marks: Equatable {
        var design: Int
        var board: Int
        var bom: Int
        var flow: Int
        var drawing: Int
        var study: Study?
        var assembly: Int?

        @MainActor
        init(_ c: Context) {
            design = c.design.snapshot.revision
            board = c.pcb.revision
            bom = c.bom.editRevision
            flow = c.flow.editRevision
            drawing = DrawingModel.existing(c.design)?.editRevision ?? 0
            study = c.generate?.study
            assembly = c.assemble?.documentRevision
        }
    }

    /// One window's models, held weakly so a closed window frees them, and what was last
    /// written or read (the "edited" mark; observable, so the close button's dot follows it).
    @MainActor
    @Observable
    final class Entry {
        @ObservationIgnored weak var design: DesignModel?
        @ObservationIgnored weak var pcb: PCBModel?
        @ObservationIgnored weak var bom: BomModel?
        @ObservationIgnored weak var flow: FlowModel?
        @ObservationIgnored weak var generate: GenerateModel?
        @ObservationIgnored weak var assemble: AssembleModel?
        var saved: Marks
        @ObservationIgnored let activity = ProjectActivity()

        init(_ c: Context) {
            design = c.design; pcb = c.pcb; bom = c.bom; flow = c.flow
            generate = c.generate; assemble = c.assemble
            saved = Marks(c)
        }

        var context: Context? {
            guard let design, let pcb, let bom, let flow else { return nil }
            return Context(design: design, pcb: pcb, bom: bom, flow: flow, generate: generate, assemble: assemble)
        }
    }

    private static var entries: [ObjectIdentifier: Entry] = [:]

    /// Every window registers its models when it appears; the File menu, the close and quit
    /// checks and the BOM panel find them by the window's design model.
    static func register(_ c: Context) {
        entries = entries.filter { $0.value.design != nil }
        // The check hooks record their evidence on the window's compat model (VF-42).
        c.pcb.compatDesign = c.design
        c.generate?.stress.compatDesign = c.design
        if let e = entries[ObjectIdentifier(c.design)], e.context != nil {
            if e.generate == nil, let g = c.generate { e.generate = g; e.saved.study = g.study }
            if e.assemble == nil, let a = c.assemble { e.assemble = a; e.saved.assembly = a.documentRevision }
        } else {
            entries[ObjectIdentifier(c.design)] = Entry(c)
        }
    }

    static func context(for design: DesignModel) -> Context? { entries[ObjectIdentifier(design)]?.context }

    /// What the window's project files are doing (Saving, Opening), shown over the window.
    static func activity(for design: DesignModel) -> ProjectActivity? { entries[ObjectIdentifier(design)]?.activity }

    /// Every open window's context (quit asks each edited one).
    static var all: [Context] { entries.values.compactMap(\.context) }

    /// The window that last came forward. Kept for code paths that have no model at hand.
    static var current: Context?

    /// The design, the board, the BOM, the pipeline, the Generate study or the assembly changed
    /// since the last save, open or new.
    static func isEdited(_ c: Context) -> Bool {
        guard let e = entries[ObjectIdentifier(c.design)] else { return c.design.snapshot.dirty }
        var now = Marks(c)
        // A window registered without the study or the assembly does not count them.
        if e.generate == nil { now.study = e.saved.study }
        if e.assemble == nil { now.assembly = e.saved.assembly }
        return now != e.saved
    }

    /// Whether the board or the assembly changed since the last save or open (VF-42: a check of
    /// either is evidence only for the saved version). A window that never registered counts
    /// as saved.
    static func unsaved(_ design: DesignModel) -> (board: Bool, assembly: Bool) {
        guard let e = entries[ObjectIdentifier(design)], let c = e.context else { return (false, false) }
        let now = Marks(c)
        return (now.board != e.saved.board, e.assemble != nil && now.assembly != e.saved.assembly)
    }

    /// Marks the window's models as matching what is on disk: as they are now, or as a save
    /// found them when it started (an edit made while it ran stays edited).
    static func markSaved(_ c: Context, at marks: Marks? = nil) {
        guard let e = entries[ObjectIdentifier(c.design)], let full = e.context else { return }
        e.saved = marks ?? Marks(full)
    }

    /// What a save starting now writes, for `markSaved(_:at:)` once it is written.
    static func marks(_ c: Context) -> Marks? { entries[ObjectIdentifier(c.design)]?.context.map(Marks.init) }

    static let projectExtension = "viaform"

    /// Asked when a save would break links between items (VF-42), by window design: the Mac window
    /// shows the impact sheet and answers true for Save Anyway. No entry saves without asking
    /// (iPad and iPhone, a window that closed).
    static var confirmImpact: [ObjectIdentifier: @MainActor ([CompatBreak]) async -> Bool] = [:]

    /// Asked when Save As lands on a project that already has a history and the source has one
    /// too (VF-42), by window design, with the destination's file name. No entry keeps the
    /// destination's history and records on top of it.
    static var confirmHistory: [ObjectIdentifier: @MainActor (String) async -> HistoryChoice] = [:]

    /// The self tests' record of each save and open as it begins and ends ("save.begin", ...).
    static var trace: [String]?

    static func isProject(_ url: URL) -> Bool { url.pathExtension.lowercased() == projectExtension }

    /// Writes the project at `url` with its pipeline, drawings, Make settings and assembly, off
    /// the main actor. False when the file was not written (the BOM model holds the reason in
    /// its message). The window's saves and opens run one at a time (`serialized`), and the
    /// whole file is built in a staging sibling that one rename moves onto `url`: a failure or
    /// a kill on the way leaves the file as it was. Entries the save does not write (a newer
    /// ViaForm's, a sidecar this window has no model for or could not read) come along from the
    /// project the window came from.
    @discardableResult
    static func save(_ url: URL, in c: Context) async -> Bool {
        await serialized(c.design) { await write(url, in: c) }
    }

    /// One save; what it writes is taken when its turn comes, so a save asked for while another
    /// ran writes the newer design.
    private static func write(_ url: URL, in c: Context) async -> Bool {
        let activity = activity(for: c.design)
        let marks = marks(c)
        let from = c.flow.documentKey
        // The project the window came from (`url` itself for a plain Save).
        let source = from.map { URL(fileURLWithPath: $0) }.flatMap { isProject($0) ? $0 : nil }
        // The pipeline as it is now, in memory; written into the file on a worker. nil keeps
        // the project's own flow.json.
        let flowDoc = c.flow.exportDocument()
        // nil keeps the project's own make.json (no Make model of this project, or unreadable).
        let make = MakeFile.settings(before: url, previous: from, design: c.design)
        let ok = await ActionTiming.measure("project.save", {
            activity?.begin(String(localized: "Saving \(url.lastPathComponent)"))
        }) { @MainActor () -> Bool in
            trace?.append("save.begin")
            defer { trace?.append("save.end") }
            if let refused = DrawingFile.refusal(saving: url, design: c.design) { c.bom.say(refused, error: true); return false }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            let staging = stagingURL(for: url)
            defer { try? FileManager.default.removeItem(at: staging) }
            @MainActor func failed(_ e: String) -> Bool { c.bom.say(e, error: true); return false }
            guard await c.bom.saveProject(staging, design: c.design, pcb: c.pcb, shownAs: url) else { return false }
            if let flowDoc, let e = await FlowFile.write(flowDoc, into: staging) { return failed(e) }
            if let e = await DrawingFile.writeAll(into: staging, design: c.design) { return failed(e) }
            if let e = await MakeFile.write(make, into: staging) { return failed(e) }
            if let a = c.assemble, let e = await a.saveProject(into: staging) { return failed(e) }
            // The drawing model holds every drawing of the project: one it removed stays removed.
            var drop = DrawingFile.ownsEntries(of: c.design) ? [DrawingFile.folder] : []
            // The versions (VF-42): the compat stage writes the items and their interfaces into the
            // staging file. A stage that failed keeps the project's old entries (the error shows in
            // the Data Panel); a save that breaks links asks first.
            let compat = CompatModel.of(c.design)
            compat.error = nil
            // Save As onto a project that has its own history: ask which one stays.
            var replace = false
            if let source, source.path != url.path, historyExists(of: source), historyExists(of: url),
               let ask = confirmHistory[ObjectIdentifier(c.design)] {
                switch await ask(url.lastPathComponent) {
                case .cancel: return failed(String(localized: "Save cancelled"))
                case .replace: replace = true
                case .keep: break
                }
            }
            let adopted = await compat.adoptHistory(from: source, to: url, replace: replace)
            let breaks = await compat.stage(staging: staging, project: url, source: source, design: c.design)
            if let breaks {
                if !breaks.isEmpty, let ask = confirmImpact[ObjectIdentifier(c.design)], !(await ask(breaks)) {
                    await compat.settleHistory(adopted, to: url, ok: false)
                    return failed(String(localized: "Save cancelled: \(breaks.count) links would break"))
                }
                drop += CompatModel.ownedEntries
            }
            if let e = await finish(staging: staging, source: source, dest: url, drop: drop) {
                await compat.settleHistory(adopted, to: url, ok: false)
                return failed(e)
            }
            await compat.settleHistory(adopted, to: url, ok: true)
            // The file holds the staged edits now; a stage that failed keeps them for the next save.
            await compat.saved(project: url, staged: breaks != nil)
            // One history commit per save; a failure is reported and the save stays saved.
            let stageError = compat.error
            await compat.record(project: url, message: String(localized: "Saved \(url.lastPathComponent)"))
            let notRecorded = stageError == nil ? compat.error : nil
            switch (adopted.error, notRecorded) {
            case let (copyError?, recordError?):
                c.bom.say(String(localized: "Saved. History not copied: \(copyError). The version was not recorded: \(recordError)"), error: true)
            case let (copyError?, nil):
                c.bom.say(String(localized: "Saved. History not copied: \(copyError)"), error: true)
            case let (nil, recordError?):
                c.bom.say(String(localized: "Saved. The version was not recorded: \(recordError)"), error: true)
            case (nil, nil):
                break
            }
            await compat.refresh(project: url)
            return true
        }
        activity?.end()
        guard ok else { return false }
        MakeFile.saved(make, to: url, previous: from, design: c.design)
        c.flow.adoptSavedProject(url)
        markSaved(c, at: marks)
        // A board check of the edits just saved is evidence for the saved version now (VF-42).
        c.pcb.recordEvidence()
        c.assemble?.recordEvidence()
        pathChanged(c.design, from: from, to: url.path, kind: from == nil || from == url.path ? "save" : "saveAs")
        return true
    }

    static func historyExists(of project: URL) -> Bool {
        FileManager.default.fileExists(atPath: CompatModel.historyURL(for: project).path)
    }

    /// The hidden sibling a save builds the project in.
    static func stagingURL(for url: URL) -> URL {
        url.deletingLastPathComponent().appendingPathComponent(".\(url.lastPathComponent).\(UUID().uuidString.prefix(8)).saving")
    }

    /// Moves the project built at `staging` onto `dest`, carrying what it did not write from
    /// `source` (`vf_project_finish_save`), off the main actor. nil when moved, else why not.
    static func finish(staging: URL, source: URL?, dest: URL, drop: [String]) async -> String? {
        await Task.detached(priority: .userInitiated) { () -> String? in
            let dropJSON = (try? JSONSerialization.data(withJSONObject: drop)).map { String(decoding: $0, as: UTF8.self) } ?? "[]"
            let reply: String
            if let source {
                reply = RustFlow.take(vf_project_finish_save(staging.path, source.path, dest.path, dropJSON))
            } else {
                reply = RustFlow.take(vf_project_finish_save(staging.path, nil, dest.path, dropJSON))
            }
            let obj = (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any]
            if obj?["ok"] != nil { return nil }
            return obj?["error"] as? String ?? String(localized: "The project could not be moved into place")
        }.value
    }

    /// The last save or open each window asked for: the next one waits for it.
    private static var tails: [ObjectIdentifier: Task<Void, Never>] = [:]

    /// Runs `work` after every save and open of `design`'s window asked for before it.
    static func serialized(_ design: DesignModel, _ work: @escaping @MainActor () async -> Bool) async -> Bool {
        let key = ObjectIdentifier(design)
        let previous = tails[key]
        let task = Task { @MainActor () -> Bool in
            await previous?.value
            return await work()
        }
        let tail = Task { @MainActor in _ = await task.value }
        tails[key] = tail
        let result = await task.value
        if tails[key] == tail { tails[key] = nil }
        return result
    }

    /// The render store's hook (`Shared/RenderStage/RenderStore.swift`): after a save, Save As,
    /// open or new changed the document's path, `viaform.projectPathChanged` is posted with the
    /// window's design as object and "from", "to" (absent for nil) and "kind" (save, saveAs,
    /// open, new) as user info.
    static let pathChangedNotification = Notification.Name("viaform.projectPathChanged")

    static func pathChanged(_ design: DesignModel, from: String?, to: String?, kind: String) {
        var info: [String: Any] = ["kind": kind]
        if let from { info["from"] = from }
        if let to { info["to"] = to }
        NotificationCenter.default.post(name: pathChangedNotification, object: design, userInfo: info)
    }

    /// Opens the project at `url`, off the main actor: design, board and BOM, then its
    /// pipeline, drawings and assembly. It waits for a save of the window still running. A
    /// failure shows over the window with Try Again.
    @discardableResult
    static func open(_ url: URL, in c: Context) async -> Bool {
        await serialized(c.design) { await read(url, in: c) }
    }

    private static func read(_ url: URL, in c: Context) async -> Bool {
        let activity = activity(for: c.design)
        let autosave = c.flow.autosaveURL(for: url.path)
        let from = c.flow.documentKey
        var drawingProblem: String?
        let ok = await ActionTiming.measure("project.open", {
            activity?.begin(String(localized: "Opening \(url.lastPathComponent)"))
        }) { () -> Bool in
            trace?.append("open.begin")
            defer { trace?.append("open.end") }
            guard await c.bom.openProject(url, design: c.design, pcb: c.pcb) else { return false }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            let doc = await FlowFile.read(from: url, autosave: autosave)
            drawingProblem = await DrawingFile.readAll(from: url, design: c.design)
            // Nothing of the last project's items stays (VF-42), before the window reads this one.
            CompatModel.of(c.design).reset()
            c.flow.adoptOpenedProject(url, doc: doc)
            await c.assemble?.openProject(url)
            // The Make settings, report, zip and job of the last project go.
            MakeFile.model(for: c.design)?.load(project: url, force: true)
            markSaved(c)
            return true
        }
        if ok {
            // The project opened; drawings that could not be read say so (they stay in the file).
            activity?.end(failure: drawingProblem)
            pathChanged(c.design, from: from, to: url.path, kind: "open")
        } else {
            activity?.end(failure: c.bom.message ?? String(localized: "\(url.lastPathComponent) could not be opened."),
                          retry: { [weak design = c.design] in
                              guard let design, let c = context(for: design) else { return }
                              Task { await open(url, in: c) }
                          })
        }
        return ok
    }

    /// Opens any file the app reads: a project, a design (its own pipeline comes back with it)
    /// or a file inserted into the open design (the pipeline stays).
    static func open(_ url: URL, design: DesignModel, in c: Context?) {
        let c = c ?? context(for: design)
        if isProject(url), let c {
            let t0 = ActionTiming.now()
            Task { await open(url, in: c) }
            ActionTiming.click("project.open", since: t0)
            return
        }
        let from = c?.flow.documentKey
        let ext = url.pathExtension.lowercased()
        let replaces = ["sc", "solidcraft"].contains(ext) || !knownInserts.contains(ext)
        // A design file is not the last project: none of its items or pending edits stay (VF-42).
        if replaces { CompatModel.of(design).reset() }
        design.open(url)
        if replaces {
            // A design file has no drawing and no assembly of its own: the last project's go.
            DrawingModel.existing(design)?.reset()
            c?.assemble?.close()
            MakeFile.model(for: design)?.load(project: nil, force: true)
            c?.flow.openDocument(url.path)
            if let c { markSaved(c) }
            pathChanged(design, from: from, to: url.path, kind: "open")
        }
    }

    /// Extensions `DesignModel.open` inserts into the open design rather than opening.
    static let knownInserts: Set<String> = ["step", "stp", "iges", "igs", "3dm", "fcstd", "stl", "obj", "3mf", "ply", "glb", "gltf", "json", "dxf", "svg"]

    /// A new, untitled document: a fresh pipeline too.
    static func newDesign(_ design: DesignModel, in c: Context?) {
        let c = c ?? context(for: design)
        let from = c?.flow.documentKey
        CompatModel.of(design).reset()
        design.newDesign()
        // Nothing of the last project stays: its drawing and its assembly go too.
        DrawingModel.existing(design)?.reset()
        c?.assemble?.close()
        MakeFile.model(for: design)?.load(project: nil, force: true)
        c?.flow.newDocument()
        if let c { markSaved(c) }
        pathChanged(design, from: from, to: nil, kind: "new")
    }
}

extension View {
    /// Makes this window's models the ones the File menu acts on while it is frontmost.
    func projectFilesContext(design: DesignModel, pcb: PCBModel, bom: BomModel, flow: FlowModel,
                             generate: GenerateModel? = nil, assemble: AssembleModel? = nil) -> some View {
        modifier(ProjectFilesContext(context: .init(design: design, pcb: pcb, bom: bom, flow: flow, generate: generate, assemble: assemble)))
    }
}

private struct ProjectFilesContext: ViewModifier {
    let context: ProjectFiles.Context
    @Environment(\.scenePhase) private var phase
    @State private var activity: ProjectActivity?
    @State private var historyPrompt = HistoryPrompt()

    func body(content: Content) -> some View {
        content
            .overlay(alignment: .top) {
                if let activity { ProjectActivityView(activity: activity) }
            }
            .historyChoiceDialog(historyPrompt)
            .onDisappear {
                ProjectFiles.confirmHistory[ObjectIdentifier(context.design)] = nil
                historyPrompt.cancelPending()
            }
            .onAppear {
                let prompt = historyPrompt
                ProjectFiles.confirmHistory[ObjectIdentifier(context.design)] = { name in await prompt.ask(name) }
                ProjectFiles.register(context)
                ProjectFiles.current = context
                activity = ProjectFiles.activity(for: context.design)
            }
            .onChange(of: phase) { _, p in if p == .active { ProjectFiles.current = context } }
    }
}

/// What a window's project files are doing: the running Save or Open, and the last Open that
/// failed with its Try Again.
@MainActor
@Observable
final class ProjectActivity {
    private(set) var busy: String?
    private(set) var failure: String?
    private(set) var retry: (() -> Void)?

    func begin(_ label: String) {
        busy = label
        failure = nil
        retry = nil
    }

    func end(failure: String? = nil, retry: (() -> Void)? = nil) {
        busy = nil
        self.failure = failure
        self.retry = retry
    }

    func dismiss() { failure = nil; retry = nil }
}

/// The busy state over the window (a spinner with its label after 300 ms, so a fast save never
/// flickers) and the failed Open with Try Again.
private struct ProjectActivityView: View {
    let activity: ProjectActivity

    var body: some View {
        VStack(spacing: VFSpace.s) {
            if let busy = activity.busy {
                ProjectBusyPill(label: busy).id(busy)
            }
            if let f = activity.failure {
                ErrorBanner(message: f, retry: activity.retry.map { r in { activity.dismiss(); r() } }, dismiss: { activity.dismiss() })
            }
        }
        .padding(.top, VFSpace.l)
        .padding(.horizontal, VFSpace.l)
    }
}

private struct ProjectBusyPill: View {
    let label: String
    @State private var shown = false

    var body: some View {
        Group {
            if shown {
                DelayedProgress(label: label, delay: .zero)
                    .padding(.horizontal, VFSpace.l)
                    .padding(.vertical, VFSpace.s)
                    .vfSurface(.floating)
            }
        }
        .task {
            try? await Task.sleep(for: .milliseconds(300))
            shown = true
        }
        .allowsHitTesting(false)
    }
}

/// The pipeline's `flow.json` inside a `.viaform` file, written and read off the main actor by
/// a pipeline handle of its own (never the window's, which stays on the main actor).
enum FlowFile {
    /// Writes `doc` (the pipeline as `FlowModel.exportDocument` gives it) into the project at
    /// `url`; answers the reason it failed, nil when written.
    static func write(_ doc: Data, into url: URL) async -> String? {
        await Task.detached(priority: .userInitiated) { () -> String? in
            let flow = RustFlow()
            let text = String(decoding: doc, as: UTF8.self)
            for command in [#"{"op":"import","doc":"# + text + "}", Self.json(["op": "save", "path": url.path])] {
                if let e = Self.error(flow.command(command)) { return e }
            }
            return nil
        }.value
    }

    /// The pipeline of the project at `url`: its `flow.json`, else the autosave at `autosave`,
    /// else nil (a fresh pipeline).
    static func read(from url: URL, autosave: URL?) async -> Any? {
        await Task.detached(priority: .userInitiated) { () -> Doc? in
            let flow = RustFlow()
            let opened = Self.object(flow.command(Self.json(["op": "open", "path": url.path])))
            if (opened?["found"] as? Bool) == true, let doc = Self.object(flow.query(#"{"op":"export"}"#))?["doc"] {
                return Doc(value: doc)
            }
            guard let autosave, let data = try? Data(contentsOf: autosave), let doc = try? JSONSerialization.jsonObject(with: data) else { return nil }
            return Doc(value: doc)
        }.value?.value
    }

    /// A JSON document handed from the worker to the main actor once (nobody else holds it).
    private struct Doc: @unchecked Sendable { let value: Any }

    private static func json(_ o: [String: Any]) -> String {
        (try? JSONSerialization.data(withJSONObject: o)).map { String(decoding: $0, as: UTF8.self) } ?? "{}"
    }

    private static func object(_ reply: String) -> [String: Any]? {
        (try? JSONSerialization.jsonObject(with: Data(reply.utf8))) as? [String: Any]
    }

    private static func error(_ reply: String) -> String? { object(reply)?["error"] as? String }
}

/// The one name of the open product, the same in the title bar, the browser root, the inspector
/// and the Touch header: the product the pipeline names, else the design's name.
enum ProjectTitle {
    @MainActor
    static func of(flow: FlowModel, design: DesignModel) -> String {
        let p = flow.product.trimmingCharacters(in: .whitespaces)
        return p.isEmpty || p == "Untitled" ? design.snapshot.name : p
    }
}
