import CoreGraphics
import Foundation
import ImageIO
import Observation

/// One render in the queue: what was asked, the engine job once it started, where it is and,
/// when it finished, the saved record and a small thumbnail.
struct RenderQueueEntry: Identifiable {
    let id: UUID
    let request: RenderRequest
    var method: RenderMethod?
    var job: RenderJobID?
    var state: State
    var fraction: Double?
    var record: RenderRecord?
    var thumbnail: CGImage?
    /// When the engine accepted the job (for the time a render took).
    var started: Date?
    /// The design's snapshot revision when this session started the render; nil for a record
    /// from an earlier session, whose snapshot counter means nothing now.
    var designSnapshot: Int?

    enum State: Equatable {
        case waiting, running(RenderPhase), completed, failed(String), cancelled
    }

    var isActive: Bool {
        switch state {
        case .waiting, .running: true
        default: false
        }
    }
}

/// The Render workspace's queue: renders start one after another as engine jobs, progress
/// comes from `render.status`, Cancel (and Command-period through the pipeline) stops them,
/// and every finished image is exported into the project's renders folder with its design
/// revision. One queue per design, so the Mac and iPad layouts and the command routers find
/// the same one (`of(_:flow:)`).
@MainActor
@Observable
final class RenderQueueModel {
    /// Set only here and by the result actions in `RenderResults.swift`.
    var entries: [RenderQueueEntry] = []
    private(set) var host: RenderHostState
    /// The renders folder: replaced on open and new, moved or copied on save
    /// (`projectPathChanged(from:to:kind:)`).
    private(set) var store: RenderStore
    /// The engine's retained completed results, oldest first, as `render.result.discard` and
    /// `render.compare` index them. The engine keeps eight.
    var retained: [RenderJobID] = []
    /// Engine results kept alive beyond the saved files: 8 on the Mac, 3 on the iPad (4K
    /// results with EXR masters are large).
    var retainLimit: Int
    var presentingSettings = false
    var presentingAppearance = false
    /// The iPad Visualization panel's tab, and whether its gallery strip is shown.
    var touchTab: TouchVisualizationTab = .material
    var showGallery = false
    var draft = RenderRequest()
    /// The result view state (`RenderResults.swift`).
    var viewMode: RenderViewMode = .model
    var shown: UUID?
    var comparison: (left: UUID, right: UUID)?
    var divider: Double = 0.5
    /// The last engine or file error, for the caller's `InlineError`.
    var lastError: String?

    @ObservationIgnored weak var design: DesignModel?
    @ObservationIgnored weak var flow: FlowModel?
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var pipelineJob: Int?
    @ObservationIgnored private var runCount = 0
    @ObservationIgnored private var runSaved = 0
    @ObservationIgnored private var runFailure: String?
    @ObservationIgnored private var observers: [NSObjectProtocol] = []
    /// Finished renders whose files are being written off the main actor.
    @ObservationIgnored private var exporting: Set<UUID> = []
    /// The pipeline's document as last seen, to infer saves, opens and news (`flowMoved`).
    @ObservationIgnored private var seen: FlowMark?

    static let engineRetained = 8

    init(design: DesignModel, flow: FlowModel?, projectPath: String?) {
        self.design = design
        self.flow = flow
        store = Self.makeStore(projectPath)
        #if os(macOS)
        retainLimit = 8
        #else
        retainLimit = 3
        #endif
        host = RenderHostState.install(design.engine)
        // Records from earlier sessions show from their saved files; thumbnails decode off the
        // main actor (a 4K PNG each).
        entries = Self.savedEntries(store)
        loadThumbnails()
        if host.gpu == .preparing { startLoop() }
        // The Render and Appearance commands of both layouts post these with the design.
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: .vfRenderDialog, object: design, queue: nil) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.presentingSettings = true
                self?.touchTab = .render
            }
        })
        observers.append(center.addObserver(forName: .vfAppearanceDialog, object: design, queue: nil) { [weak self] _ in
            MainActor.assumeIsolated { self?.presentingAppearance = true }
        })
        observers.append(center.addObserver(forName: .vfProjectPathChanged, object: design, queue: nil) { [weak self] n in
            let info = n.userInfo ?? [:]
            guard let kind = (info[RenderProjectChange.kindKey] as? String).flatMap(RenderProjectChange.init(rawValue:)) else { return }
            let from = info[RenderProjectChange.fromKey] as? String, to = info[RenderProjectChange.toKey] as? String
            MainActor.assumeIsolated { self?.projectPathChanged(from: from, to: to, kind: kind) }
        })
        if let flow { watch(flow) }
    }

    /// A store on the project's renders folder, or a temporary one for anything but a project.
    private static func makeStore(_ path: String?) -> RenderStore {
        RenderStore(projectPath: RenderStore.projectFolder(path) == nil ? nil : path)
    }

    private static func savedEntries(_ store: RenderStore) -> [RenderQueueEntry] {
        store.records.map { r in
            RenderQueueEntry(id: r.id, request: RenderRequest(name: r.name, width: r.width, height: r.height, samples: r.samples,
                                                              linearEXR: r.exr != nil),
                             method: r.method == "gpu_path" ? .gpuPath : .cpuRaster, job: nil, state: .completed, fraction: 1,
                             record: r, thumbnail: nil)
        }
    }

    /// Decodes the saved entries' thumbnails on a worker and hands each back to the main actor.
    private func loadThumbnails() {
        let jobs = entries.compactMap { e in e.record.map { (e.id, store.url(of: $0.png)) } }
        guard !jobs.isEmpty else { return }
        let target = store
        Task.detached(priority: .utility) { [weak self] in
            for (id, url) in jobs {
                let image = SendableImage(RenderQueueModel.thumbnail(url))
                await MainActor.run {
                    guard let self, self.store === target, let i = self.entries.firstIndex(where: { $0.id == id }),
                          self.entries[i].thumbnail == nil else { return }
                    self.entries[i].thumbnail = image.image
                }
            }
        }
    }

    // MARK: Per design

    private struct Slot {
        weak var design: DesignModel?
        let queue: RenderQueueModel
    }
    private static var slots: [ObjectIdentifier: Slot] = [:]

    /// Render dialog requests posted before the design had a queue: the queue opens the dialog
    /// once it is made.
    private static var pendingDialogs: Set<ObjectIdentifier> = []
    private static var pendingObserver: NSObjectProtocol?

    /// Starts listening for Render dialog requests aimed at designs that have no queue yet.
    static func prepare() {
        guard pendingObserver == nil else { return }
        pendingObserver = NotificationCenter.default.addObserver(forName: .vfRenderDialog, object: nil, queue: nil) { n in
            guard let key = (n.object as? DesignModel).map(ObjectIdentifier.init) else { return }
            MainActor.assumeIsolated {
                if slots[key]?.design == nil { pendingDialogs.insert(key) }
            }
        }
    }

    /// The design's queue, made on first use.
    static func of(_ design: DesignModel, flow: FlowModel) -> RenderQueueModel {
        prepare()
        slots = slots.filter { $0.value.design != nil }
        let key = ObjectIdentifier(design)
        if let s = slots[key], s.design === design {
            if s.queue.flow == nil {
                s.queue.flow = flow
                s.queue.watch(flow)
            }
            return s.queue
        }
        let path = flow.isProjectFile ? flow.documentKey : nil
        let q = RenderQueueModel(design: design, flow: flow, projectPath: path)
        slots[key] = Slot(design: design, queue: q)
        if pendingDialogs.remove(key) != nil {
            q.presentingSettings = true
            q.touchTab = .render
        }
        return q
    }

    /// The design's queue if one was made.
    static func existing(_ design: DesignModel) -> RenderQueueModel? {
        guard let s = slots[ObjectIdentifier(design)], s.design === design else { return nil }
        return s.queue
    }

    /// Opens the Render dialog (Mac) or Visualization's Render tab (iPad), making the queue
    /// first when the design has none yet. Use it instead of posting `.vfRenderDialog` from a
    /// place that may run before any render view was shown.
    static func requestRenderDialog(_ design: DesignModel, flow: FlowModel) {
        let q = of(design, flow: flow)
        q.presentingSettings = true
        q.touchTab = .render
    }

    // MARK: Project path

    /// The project file code's hook (documented at the top of `RenderStore.swift`): `design`'s
    /// document went from `from` to `to` by a save, Save As, open or new. A design with no
    /// queue has no renders to carry, so nothing happens.
    static func projectPathChanged(design: DesignModel, from: String?, to: String?, kind: RenderProjectChange) {
        existing(design)?.projectPathChanged(from: from, to: to, kind: kind)
    }

    /// Save and Save As from an unsaved project move the temporary renders into the project's
    /// folder; Save As from a saved project copies them (the old project keeps its own); open
    /// makes a fresh store on the opened project; new a fresh temporary one. Repeating a call
    /// (the hook and the pipeline watch both see a change) does nothing more.
    func projectPathChanged(from: String?, to: String?, kind: RenderProjectChange) {
        defer { if let flow { seen = FlowMark(flow) } }
        switch kind {
        case .save, .saveAs:
            guard let to, RenderStore.projectFolder(to) != nil, !store.isOn(projectPath: to) else { return }
            do {
                if store.isTemporary { try store.adopt(projectPath: to) } else { try store.copy(toProjectPath: to) }
                lastError = nil
            } catch {
                lastError = error.localizedDescription
            }
            // Files may have been renamed on a clash: the entries take the store's records.
            for (i, e) in entries.enumerated() {
                if let r = e.record, let now = store.record(r.id), now != r { entries[i].record = now }
            }
        case .open:
            replaceStore(to)
        case .new:
            if store.isTemporary && entries.isEmpty { return }
            replaceStore(nil)
        }
    }

    /// Another document in this window: its renders stop, the engine results go, and the queue
    /// shows the new project's saved renders.
    private func replaceStore(_ path: String?) {
        for e in entries where e.isActive && !exporting.contains(e.id) {
            if let job = e.job { _ = try? design?.engine.execute("render.cancel", ["job": job.json]) }
        }
        if let p = pipelineJob {
            pipelineJob = nil
            flow?.cancel(job: p)
        }
        if viewMode != .model { try? closeResult() }
        if comparison != nil { try? endCompare() }
        for _ in retained { _ = try? design?.engine.execute("render.result.discard", ["index": 0]) }
        retained = []
        shown = nil
        comparison = nil
        viewMode = .model
        runCount = 0
        runSaved = 0
        runFailure = nil
        store = Self.makeStore(path)
        entries = Self.savedEntries(store)
        loadThumbnails()
    }

    // MARK: Pipeline watch

    /// What the pipeline says of its document: a path, an epoch that moves on open and new,
    /// and whether it is a project.
    private struct FlowMark: Equatable {
        var key: String?
        var epoch: Int
        var project: Bool

        @MainActor init(_ f: FlowModel) {
            key = f.documentKey
            epoch = f.documentEpoch
            project = f.isProjectFile
        }
    }

    private func watch(_ flow: FlowModel) {
        seen = FlowMark(flow)
        observeFlow()
    }

    private func observeFlow() {
        guard let flow else { return }
        withObservationTracking {
            _ = flow.documentKey
            _ = flow.documentEpoch
            _ = flow.isProjectFile
        } onChange: { [weak self] in
            Task { @MainActor in self?.flowMoved() }
        }
    }

    /// The pipeline's document changed, from any stage: the same call the hook makes.
    private func flowMoved() {
        guard let flow else { return }
        defer { observeFlow() }
        let now = FlowMark(flow)
        guard let before = seen, now != before else { return }
        let from = before.project ? before.key : nil
        let to = now.project ? now.key : nil
        let kind: RenderProjectChange
        if now.epoch != before.epoch {
            kind = now.key == nil ? .new : .open
        } else if to != from, to != nil {
            kind = from == nil ? .save : .saveAs
        } else {
            seen = now
            return
        }
        projectPathChanged(from: from, to: to, kind: kind)
    }

    // MARK: Queue

    var isBusy: Bool { entries.contains { $0.isActive } }
    var running: RenderQueueEntry? { entries.first { if case .running = $0.state { true } else { false } } }

    func entry(_ id: UUID) -> RenderQueueEntry? { entries.first { $0.id == id } }

    /// Adds a render; it starts when nothing else runs. Refuses a size only the GPU renderer
    /// can make when it is missing.
    @discardableResult
    func enqueue(_ r: RenderRequest) -> Result<UUID, RenderRequestError> {
        if host.gpu != .ready, case .failure(let e) = r.startParams(gpuReady: false), host.gpu != .preparing {
            return .failure(e)
        }
        let e = RenderQueueEntry(id: UUID(), request: r, method: nil, job: nil, state: .waiting)
        entries.append(e)
        if !isPipelineOpen { runCount = 0; runSaved = 0; runFailure = nil }
        runCount += 1
        startLoop()
        return .success(e.id)
    }

    private var isPipelineOpen: Bool { pipelineJob != nil }

    /// A waiting render leaves the queue; the running one asks the engine to stop.
    func cancel(_ id: UUID) {
        guard let i = entries.firstIndex(where: { $0.id == id }), !exporting.contains(id) else { return }
        switch entries[i].state {
        case .waiting:
            entries[i].state = .cancelled
            runCount = max(0, runCount - 1)
        case .running:
            if let job = entries[i].job {
                _ = try? design?.engine.execute("render.cancel", ["job": job.json])
                entries[i].state = .running(.cancelling)
            } else {
                entries[i].state = .cancelled
            }
        default:
            return
        }
        startLoop()
    }

    func cancelAll() {
        for e in entries where e.isActive { cancel(e.id) }
    }

    /// The image shows an older design than the one open now.
    func isStale(_ e: RenderQueueEntry) -> Bool {
        guard let r = e.record, let d = design else { return false }
        return Self.isStale(record: r, renderedAt: e.designSnapshot, snapshot: d.snapshot.revision,
                            revision: flow?.revisionName(of: "design"))
    }

    /// A render of this session compares the design's snapshot revision when it started with
    /// the current one. A record from an earlier session compares design revisions only: the
    /// snapshot counter restarts at zero with every session, so its numbers mean nothing now.
    nonisolated static func isStale(record r: RenderRecord, renderedAt: Int?, snapshot: Int, revision: String?) -> Bool {
        if let renderedAt { return renderedAt != snapshot }
        guard let saved = r.designRevision, let revision else { return false }
        return saved != revision
    }

    /// The finished render's files are still being written.
    func isExporting(_ id: UUID) -> Bool { exporting.contains(id) }

    private func startLoop() {
        guard loop == nil else { return }
        loop = Task { [weak self] in
            while let self, !Task.isCancelled {
                self.tick()
                if !self.needsTicks { break }
                try? await Task.sleep(for: .milliseconds(250))
            }
            self?.loop = nil
        }
    }

    private var needsTicks: Bool { isBusy || host.gpu == .preparing }

    /// Steps the queue until it is idle or `timeout` runs out (self tests, scripts); true when idle.
    func drain(timeout: TimeInterval) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            tick()
            if !isBusy { return true }
            // Turns the main run loop, so the exports finishing on workers report back.
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
        }
        return !isBusy
    }

    /// Waits for the GPU host to settle (self tests); true when it is ready.
    func settleHost(timeout: TimeInterval) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while host.gpu == .preparing && Date() < end {
            guard let d = design else { return false }
            host = RenderHostState.install(d.engine)
            if host.gpu == .preparing { Thread.sleep(forTimeInterval: 0.05) }
        }
        return host.gpu == .ready
    }

    /// One non-blocking step: install hosts, start the next render, poll the running one.
    func tick() {
        guard let d = design else { return }
        if host.gpu == .preparing || !host.cpuReady { host = RenderHostState.install(d.engine) }
        if let i = entries.firstIndex(where: { if case .running = $0.state { true } else { false } }) {
            poll(i, d)
        } else if let i = entries.firstIndex(where: { $0.state == .waiting }) {
            start(i, d)
        }
        if !isBusy { finishRun() }
    }

    private func start(_ i: Int, _ d: DesignModel) {
        let r = entries[i].request
        // A waiting GPU-size request while the GPU host is still preparing waits for it.
        if host.gpu == .preparing, case .failure = r.startParams(gpuReady: false) { return }
        switch r.startParams(gpuReady: host.gpu == .ready) {
        case .failure(let e):
            entries[i].state = .failed(e.localizedDescription)
            runFailure = e.localizedDescription
        case .success(let (params, method)):
            do {
                _ = try d.engine.execute("render.scene")
                let reply = try d.engine.execute("render.start", params)
                guard let job = RenderJobID((reply as? [String: Any])?["job"]) else { throw EngineError(message: "render.start gave no job") }
                entries[i].job = job
                entries[i].method = method
                entries[i].state = .running(.queued)
                entries[i].started = Date()
                entries[i].designSnapshot = d.snapshot.revision
                openPipeline(label: r.name)
            } catch {
                entries[i].state = .failed(error.localizedDescription)
                runFailure = error.localizedDescription
            }
        }
    }

    private func poll(_ i: Int, _ d: DesignModel) {
        guard !exporting.contains(entries[i].id) else { return }
        guard let job = entries[i].job else { entries[i].state = .cancelled; return }
        let s: RenderStatus
        do {
            guard let parsed = RenderStatus.parse(try d.engine.execute("render.status", ["job": job.json])) else {
                throw EngineError(message: "render.status gave no status")
            }
            s = parsed
        } catch {
            entries[i].state = .failed(error.localizedDescription)
            runFailure = error.localizedDescription
            return
        }
        switch s.phase {
        case .completed:
            retained.append(job)
            if retained.count > Self.engineRetained { retained.removeFirst(retained.count - Self.engineRetained) }
            trimRetained()
            beginExport(i, d, s)
        case .cancelled:
            entries[i].state = .cancelled
        case .failed:
            entries[i].state = .failed(s.error ?? String(localized: "The render failed."))
            runFailure = entries[i].state == .cancelled ? nil : (s.error ?? String(localized: "The render failed."))
        default:
            if entries[i].state != .running(.cancelling) || s.phase == .cancelling { entries[i].state = .running(s.phase) }
            entries[i].fraction = s.phase == .running ? s.fraction : entries[i].fraction
        }
        if let p = pipelineJob, let flow {
            let done = entries.filter { !$0.isActive && $0.job != nil }.count
            flow.progress(job: p, fraction: entries[i].fraction, done: done, total: max(runCount, 1), label: entries[i].request.name)
        }
    }

    /// Exports the finished image (and its EXR master when asked, 132 MB at 4K) into the
    /// renders folder on a worker, then records it with the design revision and a thumbnail
    /// back on the main actor (`finishExport`). The row reads Saving meanwhile.
    private func beginExport(_ i: Int, _ d: DesignModel, _ s: RenderStatus) {
        let e = entries[i]
        guard let job = e.job else { return }
        let generation = s.frame?.sceneGeneration ?? 0
        let target = store
        let folder = target.folder
        let png = target.newFileURL(stem: e.request.name, sceneGeneration: generation, ext: "png")
        let exr: URL? = e.request.linearEXR && s.hasLinearMaster ? png.deletingPathExtension().appendingPathExtension("exr") : nil
        let gpu = e.method == .gpuPath
        let record = RenderRecord(id: e.id, name: e.request.name, png: png.lastPathComponent, exr: exr?.lastPathComponent,
                                  width: s.frame?.width ?? e.request.width, height: s.frame?.height ?? e.request.height,
                                  samples: gpu ? e.request.samples : 0, method: gpu ? "gpu_path" : "cpu_raster",
                                  seconds: Date().timeIntervalSince(e.started ?? Date()), sceneGeneration: generation,
                                  designRevision: flow?.revisionName(of: "design"), created: Date(), pinned: false)
        entries[i].state = .running(.encoding)
        exporting.insert(e.id)
        let engine = d.engine
        let id = e.id
        Task.detached(priority: .userInitiated) { [weak self] in
            var failure: String?
            do {
                _ = try engine.execute("render.export", ["job": job.json, "path": png.path, "format": "png"])
                if let exr { _ = try engine.execute("render.export", ["job": job.json, "path": exr.path, "format": "exr"]) }
            } catch {
                failure = error.localizedDescription
            }
            let thumb = SendableImage(failure == nil ? RenderQueueModel.thumbnail(png) : nil)
            await MainActor.run {
                self?.finishExport(id, record: record, store: target, folder: folder, failure: failure, thumbnail: thumb.image)
            }
        }
    }

    private func finishExport(_ id: UUID, record: RenderRecord, store target: RenderStore, folder: URL, failure: String?, thumbnail: CGImage?) {
        exporting.remove(id)
        var failure = failure
        if failure == nil {
            do {
                // A save moved the store while the files were written: they follow it.
                if target.folder.standardizedFileURL != folder.standardizedFileURL {
                    for name in [record.png, record.exr].compactMap({ $0 }) {
                        let from = folder.appendingPathComponent(name), to = target.url(of: name)
                        if FileManager.default.fileExists(atPath: from.path), !FileManager.default.fileExists(atPath: to.path) {
                            try FileManager.default.moveItem(at: from, to: to)
                        }
                    }
                }
                try target.append(record)
            } catch {
                failure = error.localizedDescription
            }
        }
        // Another project was opened meanwhile: the record went to its own project's store.
        guard target === store, let i = entries.firstIndex(where: { $0.id == id }) else { return }
        if let failure {
            entries[i].state = .failed(failure)
            runFailure = failure
        } else {
            entries[i].record = record
            entries[i].thumbnail = thumbnail
            entries[i].state = .completed
            entries[i].fraction = 1
            runSaved += 1
        }
        if let p = pipelineJob, let flow {
            let done = entries.filter { !$0.isActive && $0.job != nil }.count
            flow.progress(job: p, fraction: 1, done: done, total: max(runCount, 1), label: entries[i].request.name)
        }
        startLoop()
    }

    nonisolated static func thumbnail(_ url: URL, side: Int = 160) -> CGImage? {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let opts: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: side,
                                     kCGImageSourceCreateThumbnailWithTransform: true]
        return CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
    }

    // MARK: Pipeline

    private func openPipeline(label: String) {
        guard pipelineJob == nil, let flow else { return }
        pipelineJob = flow.startJob("render.shots", verb: String(localized: "Rendering"), label: label, total: max(runCount, 1),
                                    controls: .init(cancel: { [weak self] in
                                        self?.pipelineJob = nil
                                        self?.cancelAll()
                                    }))
    }

    private func finishRun() {
        guard let p = pipelineJob, let flow else { return }
        pipelineJob = nil
        if runSaved > 0 {
            flow.end(job: p, summary: runSaved == 1 ? String(localized: "1 render saved") : String(localized: "\(runSaved) renders saved"))
        } else if let f = runFailure {
            flow.end(job: p, error: f)
        } else {
            flow.cancel(job: p)
        }
        runCount = 0
        runSaved = 0
        runFailure = nil
    }
}

/// A decoded image handed from a worker to the main actor (the image is never mutated).
struct SendableImage: @unchecked Sendable {
    let image: CGImage?
    init(_ image: CGImage?) { self.image = image }
}

/// The iPad Visualization panel's tabs (Shapr3D 2.6: Material, Environment, Render).
enum TouchVisualizationTab: String, CaseIterable {
    case material, environment, render

    var title: String {
        switch self {
        case .material: String(localized: "Material")
        case .environment: String(localized: "Environment")
        case .render: String(localized: "Render")
        }
    }

    var symbol: String {
        switch self {
        case .material: "paintpalette"
        case .environment: "sun.max"
        case .render: "camera.aperture"
        }
    }
}
