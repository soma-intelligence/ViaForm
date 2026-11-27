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
    let store: RenderStore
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

    static let engineRetained = 8

    init(design: DesignModel, flow: FlowModel?, projectPath: String?) {
        self.design = design
        self.flow = flow
        store = RenderStore(projectPath: projectPath)
        #if os(macOS)
        retainLimit = 8
        #else
        retainLimit = 3
        #endif
        host = RenderHostState.install(design.engine)
        // Records from earlier sessions show from their saved files.
        entries = store.records.map { r in
            RenderQueueEntry(id: r.id, request: RenderRequest(name: r.name, width: r.width, height: r.height, samples: r.samples,
                                                              linearEXR: r.exr != nil),
                             method: r.method == "gpu_path" ? .gpuPath : .cpuRaster, job: nil, state: .completed, fraction: 1,
                             record: r, thumbnail: Self.thumbnail(store.url(of: r.png)))
        }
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
    }

    // MARK: Per design

    private struct Slot {
        weak var design: DesignModel?
        let queue: RenderQueueModel
    }
    private static var slots: [ObjectIdentifier: Slot] = [:]

    /// The design's queue, made on first use.
    static func of(_ design: DesignModel, flow: FlowModel) -> RenderQueueModel {
        slots = slots.filter { $0.value.design != nil }
        let key = ObjectIdentifier(design)
        if let s = slots[key], s.design === design {
            if s.queue.flow == nil { s.queue.flow = flow }
            return s.queue
        }
        let path = flow.isProjectFile ? flow.documentKey : nil
        let q = RenderQueueModel(design: design, flow: flow, projectPath: path)
        slots[key] = Slot(design: design, queue: q)
        return q
    }

    /// The project got a path (first save, Save As): move the renders into its data folder.
    func projectPathChanged(_ path: String?) {
        guard let path else { return }
        do {
            let before = store.records
            try store.adopt(projectPath: path)
            for (i, e) in entries.enumerated() {
                if let r = e.record, let moved = store.record(r.id), moved != r || before.contains(r) { entries[i].record = moved }
            }
        } catch {
            lastError = error.localizedDescription
        }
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
        guard let i = entries.firstIndex(where: { $0.id == id }) else { return }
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
        guard let r = e.record, let d = design, e.job != nil || true else { return false }
        return r.sceneGeneration != d.snapshot.revision
    }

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
            Thread.sleep(forTimeInterval: 0.02)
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
                openPipeline(label: r.name)
            } catch {
                entries[i].state = .failed(error.localizedDescription)
                runFailure = error.localizedDescription
            }
        }
    }

    private func poll(_ i: Int, _ d: DesignModel) {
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
            var e = entries[i]
            do {
                try saveCompleted(&e, s)
                e.state = .completed
                e.fraction = 1
                runSaved += 1
            } catch {
                e.state = .failed(error.localizedDescription)
                runFailure = error.localizedDescription
            }
            entries[i] = e
            retained.append(job)
            if retained.count > Self.engineRetained { retained.removeFirst(retained.count - Self.engineRetained) }
            trimRetained()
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

    /// Exports the finished image (and its EXR master when asked) into the renders folder,
    /// records it with the design revision and makes a thumbnail.
    private func saveCompleted(_ e: inout RenderQueueEntry, _ s: RenderStatus) throws {
        guard let d = design, let job = e.job else { return }
        let generation = s.frame?.sceneGeneration ?? 0
        let png = store.newFileURL(stem: e.request.name, sceneGeneration: generation, ext: "png")
        _ = try d.engine.execute("render.export", ["job": job.json, "path": png.path, "format": "png"])
        var exrName: String?
        if e.request.linearEXR && s.hasLinearMaster {
            let exr = png.deletingPathExtension().appendingPathExtension("exr")
            _ = try d.engine.execute("render.export", ["job": job.json, "path": exr.path, "format": "exr"])
            exrName = exr.lastPathComponent
        }
        let gpu = e.method == .gpuPath
        let record = RenderRecord(id: e.id, name: e.request.name, png: png.lastPathComponent, exr: exrName,
                                  width: s.frame?.width ?? e.request.width, height: s.frame?.height ?? e.request.height,
                                  samples: gpu ? e.request.samples : 0, method: gpu ? "gpu_path" : "cpu_raster",
                                  seconds: Date().timeIntervalSince(e.started ?? Date()), sceneGeneration: generation,
                                  designRevision: flow?.revisionName(of: "design"), created: Date(), pinned: false)
        try store.append(record)
        e.record = record
        e.thumbnail = Self.thumbnail(png)
    }

    static func thumbnail(_ url: URL, side: Int = 160) -> CGImage? {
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
