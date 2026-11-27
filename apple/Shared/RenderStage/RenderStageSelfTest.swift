import Foundation
import SwiftUI

/// Self test checks for the render stage (track A3): request building, the renders folder,
/// the queue as engine jobs, result actions, library materials and the shared views.
enum RenderStageSelfTest {
    @MainActor static func checks() -> [(Bool, String)] {
        requestChecks() + storeChecks() + queueChecks() + resultChecks() + libraryChecks() + viewChecks()
    }

    // MARK: Task 2

    @MainActor static func requestChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let k4 = RenderRequest(name: "K", width: 3840, height: 2160, samples: 512, linearEXR: true, environment: .studio)
        if case .success(let (p, method)) = k4.startParams(gpuReady: true) {
            let settings = p["settings"] as? [String: Any]
            let options = ((settings?["job"] as? [String: Any])?["options"]) as? [String: Any]
            out.append((method == .gpuPath && options?["samples"] as? Int == 512 && options?["linear_exr"] as? Bool == true
                        && settings?["width"] as? Int == 3840, "A3 4K at 512 samples with the GPU ready is a gpu_path job with an EXR master"))
        } else {
            out.append((false, "A3 4K at 512 samples with the GPU ready is a gpu_path job with an EXR master"))
        }
        out.append((k4.startParams(gpuReady: false).failureValue == .needsGPU(width: 3840, height: 2160), "A3 4K without the GPU renderer is refused with a reason"))
        let hd = RenderRequest(name: "HD", width: 1920, height: 1080)
        if case .success(let (p, method)) = hd.startParams(gpuReady: false) {
            out.append((method == .cpuRaster && (p["settings"] as? [String: Any])?["job"] == nil, "A3 Full HD without the GPU falls back to the CPU preview (no job key)"))
        } else {
            out.append((false, "A3 Full HD without the GPU falls back to the CPU preview (no job key)"))
        }
        let sq = RenderRequest(name: "S", width: 2048, height: 2048)
        out.append(((try? sq.startParams(gpuReady: false).get())?.method == .cpuRaster, "A3 2048 x 2048 (4 194 304 pixels, the limit) still fits the CPU preview"))
        let job: [String: Any] = ["session": 1, "serial": 2, "generation": 3]
        let running = RenderStatus.parse(["job": job, "progress": ["phase": "running", "done": 3, "total": 12], "error": NSNull()])
        out.append((running?.phase == .running && running?.fraction == 0.25, "A3 render.status running 3 of 12 reads as a quarter"))
        let frame: [String: Any] = ["job": job, "scene_generation": 7, "width": 64, "height": 48, "png_bytes": 100]
        let done = RenderStatus.parse(["job": job, "progress": ["phase": "completed", "done": 1, "total": 1], "error": NSNull(), "frame": frame])
        out.append((done?.phase == .completed && done?.frame?.sceneGeneration == 7 && done?.frame?.width == 64, "A3 a completed status carries the frame and its scene generation"))
        out.append((RenderHostState.install(DesignModel().engine).cpuReady, "A3 the bridge installs the CPU image worker in a design session"))
        return out
    }

    // MARK: Task 3

    @MainActor static func storeChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let fm = FileManager.default
        out.append((RenderStore.folder(projectPath: "/tmp/x/Foo.viaform").path == "/tmp/x/Foo.viaform-data/renders",
                    "A3 a project's renders live in Name.viaform-data/renders"))
        let store = RenderStore(projectPath: nil)
        let first = store.newFileURL(stem: "Shot", sceneGeneration: 7, ext: "png")
        try? Data([1]).write(to: first)
        let second = store.newFileURL(stem: "Shot", sceneGeneration: 7, ext: "png")
        // The clock can tick between the two calls; within one second the second name takes "-2".
        let sameSecond = second.lastPathComponent.hasPrefix(first.deletingPathExtension().lastPathComponent)
        out.append((first.lastPathComponent.hasPrefix("Shot-r7-") && first.pathExtension == "png" && second != first
                    && !fm.fileExists(atPath: second.path) && (!sameSecond || second.deletingPathExtension().lastPathComponent.hasSuffix("-2")),
                    "A3 render file names carry the revision and never overwrite (\(first.lastPathComponent), \(second.lastPathComponent))"))
        try? Data([2]).write(to: second)
        func record(_ name: String, _ file: URL) -> RenderRecord {
            RenderRecord(id: UUID(), name: name, png: file.lastPathComponent, exr: nil, width: 64, height: 48, samples: 0, method: "cpu_raster",
                         seconds: 0.5, sceneGeneration: 7, designRevision: "Design v1", created: Date(), pinned: false)
        }
        let a = record("A", first), b = record("B", second)
        let appended = (try? store.append(a)) != nil && (try? store.append(b)) != nil
        let reread = RenderStore(folder: store.folder)
        out.append((appended && reread.records.map(\.name) == ["A", "B"] && reread.records.allSatisfy { !$0.pinned },
                    "A3 the renders index reads back both records in order"))
        try? store.setPinned(a.id, true)
        out.append((RenderStore(folder: store.folder).records.first?.pinned == true, "A3 a pin is saved in the index"))
        try? store.discard(b.id)
        out.append((!fm.fileExists(atPath: second.path) && store.records.count == 1, "A3 discard removes the file and the record"))
        let tmp = fm.temporaryDirectory.appendingPathComponent("viaform-a3-\(UUID().uuidString)", isDirectory: true)
        try? fm.createDirectory(at: tmp, withIntermediateDirectories: true)
        let project = tmp.appendingPathComponent("P.viaform").path
        let oldFolder = store.folder
        let adopted = (try? store.adopt(projectPath: project)) != nil
        let target = RenderStore.folder(projectPath: project)
        let leftovers = (try? fm.contentsOfDirectory(atPath: oldFolder.path)) ?? []
        out.append((adopted && store.folder.standardizedFileURL == target.standardizedFileURL && fm.fileExists(atPath: target.appendingPathComponent(first.lastPathComponent).path)
                    && RenderStore(folder: target).records.count == 1 && leftovers.isEmpty,
                    "A3 saving the project moves renders made before into its data folder"))
        let newer = tmp.appendingPathComponent("newer", isDirectory: true)
        try? fm.createDirectory(at: newer, withIntermediateDirectories: true)
        let index = Data(#"{"version": 99, "renders": [{"future": true}]}"#.utf8)
        try? index.write(to: newer.appendingPathComponent("index.json"))
        let future = RenderStore(folder: newer)
        let refused = (try? future.append(a)) == nil
        out.append((future.records.isEmpty && refused && (try? Data(contentsOf: newer.appendingPathComponent("index.json"))) == index,
                    "A3 an index from a newer app reads as empty and is never overwritten"))
        try? fm.removeItem(at: tmp)
        try? fm.removeItem(at: oldFolder.deletingLastPathComponent())
        return out
    }

    // MARK: Task 4

    @MainActor static func queueChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let d = DesignModel()
        d.run("solid.box", ["length": 40, "width": 20, "height": 10], quiet: true)
        let flow = FlowModel(service: RustFlow(), autosave: nil)
        let q = RenderQueueModel.of(d, flow: flow)
        out.append((q.host.cpuReady && RenderQueueModel.of(d, flow: flow) === q, "A3 one render queue per design, with the CPU host installed"))
        let a = try? q.enqueue(RenderRequest(name: "A", width: 64, height: 48)).get()
        let b = try? q.enqueue(RenderRequest(name: "B", width: 64, height: 48)).get()
        if let b { q.cancel(b) }
        let drained = q.drain(timeout: 30)
        let ea = a.flatMap(q.entry), eb = b.flatMap(q.entry)
        let png = ea?.record.map { q.store.url(of: $0.png) }
        out.append((drained && ea?.state == .completed && png.map { FileManager.default.fileExists(atPath: $0.path) } == true,
                    "A3 a queued render completes and its PNG is saved in the renders folder"))
        let files = (try? FileManager.default.contentsOfDirectory(atPath: q.store.folder.path)) ?? []
        out.append((eb?.state == .cancelled && eb?.record == nil && !files.contains { $0.hasPrefix("B-") },
                    "A3 a waiting render cancelled before it starts writes nothing"))
        out.append((q.retained.count == 1, "A3 the queue mirrors the engine's retained results (\(q.retained.count))"))
        out.append((flow.job(on: "render.shots") == nil && flow.revisionName(of: "render") != nil,
                    "A3 the render run is a pipeline job that ends and builds Renders"))
        let c = try? q.enqueue(RenderRequest(name: "C", width: 64, height: 48)).get()
        q.tick() // C starts on the current design; the edit below makes it an older design
        d.run("solid.box", ["length": 10, "width": 10, "height": 10, "corner": [60, 0, 0]], quiet: true)
        _ = q.drain(timeout: 30)
        out.append((c.flatMap(q.entry).map(q.isStale) == true, "A3 a render of an older design is marked stale"))
        let big = try? q.enqueue(RenderRequest(name: "Big", width: 1024, height: 1024)).get()
        q.tick()
        if let big { q.cancel(big) }
        _ = q.drain(timeout: 30)
        let bigState = big.flatMap(q.entry)?.state
        out.append((bigState == .cancelled, "A3 cancelling a running render stops it (\(String(describing: bigState)))"))
        return out
    }

    // MARK: Task 5

    @MainActor static func resultChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let d = DesignModel()
        d.run("solid.box", ["length": 40, "width": 20, "height": 10], quiet: true)
        let q = RenderQueueModel.of(d, flow: FlowModel(service: RustFlow(), autosave: nil))
        let ids = (0..<3).compactMap { try? q.enqueue(RenderRequest(name: "R\($0)", width: 64, height: 48)).get() }
        guard ids.count == 3, q.drain(timeout: 60) else { return [(false, "A3 three renders for the result checks")] }
        let (e0, e1, e2) = (ids[0], ids[1], ids[2])
        try? q.show(e1)
        out.append((q.viewMode == .image && q.shown == e1, "A3 Open shows a result over the canvas"))
        try? q.setView(.actual)
        let actual = q.viewMode == .actual
        try? q.closeResult()
        out.append((actual && q.viewMode == .model, "A3 Actual size, then Close goes back to the model"))
        try? q.compare(e0, e2)
        try? q.moveDivider(to: 2.0)
        let high = q.divider
        try? q.moveDivider(to: -1)
        out.append((q.comparison != nil && high == 0.95 && q.divider == 0.05, "A3 compare two results with a divider clamped to 0.05...0.95"))
        out.append(((try? q.compare(e0, e0)) == nil, "A3 a result is not compared with itself"))
        try? q.pin(e0, true)
        out.append((q.store.record(e0)?.pinned == true, "A3 pin is kept in the renders index"))
        let e1File = q.entry(e1)?.record.map { q.store.url(of: $0.png) }
        try? q.discard(e1)
        let compared = (try? q.compare(e0, e2)) != nil
        out.append((q.retained.count == 2 && q.entries.count == 2 && e1File.map { !FileManager.default.fileExists(atPath: $0.path) } == true && compared,
                    "A3 discard drops the result and its file, and compare still finds the others"))
        try? q.endCompare()
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("viaform-a3-export-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
        let outPNG = tmp.appendingPathComponent("out.png")
        let wrote = (try? q.export(e0, to: outPNG, format: .png, overwrite: false)) != nil
        let head = (try? Data(contentsOf: outPNG))?.prefix(4)
        let again = (try? q.export(e0, to: outPNG, format: .png, overwrite: false)) == nil
        let replaced = (try? q.export(e0, to: outPNG, format: .png, overwrite: true)) != nil
        out.append((wrote && head == Data([0x89, 0x50, 0x4E, 0x47]) && again && replaced, "A3 export PNG refuses to replace a file unless asked"))
        var exrMessage = ""
        do { try q.export(e0, to: tmp.appendingPathComponent("out.exr"), format: .exr, overwrite: false) } catch { exrMessage = error.localizedDescription }
        out.append((exrMessage.contains("linear master"), "A3 a CPU preview has no EXR to export (\(exrMessage))"))
        if q.settleHost(timeout: 60) {
            let g = try? q.enqueue(RenderRequest(name: "GPU", width: 128, height: 72, samples: 16, linearEXR: true)).get()
            _ = q.drain(timeout: 120)
            let exr = g.flatMap(q.entry)?.record?.exr.map { q.store.url(of: $0) }
            let magic = exr.flatMap { try? Data(contentsOf: $0) }?.prefix(4)
            out.append((magic == Data([0x76, 0x2f, 0x31, 0x01]), "A3 a GPU render keeps its EXR master beside the PNG"))
        } else {
            print("NOTE A3 GPU host not available here (\(q.host.gpu)): the EXR master check is skipped")
        }
        q.retainLimit = 2
        for i in 0..<2 { _ = q.enqueue(RenderRequest(name: "T\(i)", width: 64, height: 48)) }
        _ = q.drain(timeout: 60)
        let e0Job = q.entry(e0)?.job
        out.append((q.retained.count == 2 && e0Job.map(q.retained.contains) == true, "A3 the retain limit drops the oldest unpinned engine results and keeps the pinned one"))
        try? FileManager.default.removeItem(at: tmp)
        return out
    }

    // MARK: Task 6

    @MainActor static func libraryChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        let d = DesignModel()
        d.run("solid.box", ["length": 40, "width": 20, "height": 10], quiet: true)
        let lib = RenderLibraryModel(design: d)
        lib.reload()
        out.append((!lib.items.isEmpty && lib.error == nil && lib.items.allSatisfy { $0.id.hasPrefix("SURF-") || $0.id.hasPrefix("SELENE-AP-") },
                    "A3 the render library lists usable surfaces and appearances (\(lib.items.count), \(lib.error ?? ""))"))
        out.append((lib.items.first.flatMap(lib.swatch) != nil, "A3 a library material has a swatch colour"))
        let undo = d.snapshot.undo
        let body = d.snapshot.bodies.first?.name ?? ""
        let applied = lib.items.first.map { lib.apply($0, to: [body]) } ?? false
        out.append((applied && d.snapshot.undo == undo + 1, "A3 applying a library material is one undo step"))
        d.undo()
        out.append((d.snapshot.undo == undo, "A3 undo takes the material back"))
        out.append((lib.items.first.map { !lib.apply($0, to: []) } ?? false, "A3 applying with nothing selected asks for a selection"))
        lib.query = "zzzz-no-match"
        lib.reload()
        out.append((lib.items.isEmpty, "A3 a search with no match lists nothing"))
        return out
    }

    // MARK: Task 7

    @MainActor static func viewChecks() -> [(Bool, String)] {
        var out: [(Bool, String)] = []
        out.append((RenderCompareGeometry.split(width: 1000, position: 0.5) == 500 && RenderCompareGeometry.position(x: 2000, width: 1000) == 0.95
                    && RenderCompareGeometry.position(x: -5, width: 1000) == 0.05, "A3 the compare divider geometry is clamped"))
        let req = RenderRequest(name: "V", width: 64, height: 48)
        var running = RenderQueueEntry(id: UUID(), request: req, state: .running(.running))
        running.fraction = 0.42
        out.append((rowStateText(running) == "Rendering 42 %", "A3 a running row reads Rendering 42 % (\(rowStateText(running)))"))
        var done = RenderQueueEntry(id: UUID(), request: req, state: .completed)
        done.record = RenderRecord(id: done.id, name: "V", png: "v.png", exr: nil, width: 64, height: 48, samples: 0, method: "cpu_raster",
                                   seconds: 134, sceneGeneration: 1, designRevision: nil, created: Date(), pinned: false)
        out.append((rowStateText(done) == "Saved in 2 min 14 s", "A3 a saved row reads Saved in 2 min 14 s (\(rowStateText(done)))"))
        out.append((rowStateText(RenderQueueEntry(id: UUID(), request: req, state: .failed("Out of memory"))) == "Out of memory", "A3 a failed row shows why"))
        let d = DesignModel()
        d.run("solid.box", ["length": 40, "width": 20, "height": 10], quiet: true)
        let q = RenderQueueModel.of(d, flow: FlowModel(service: RustFlow(), autosave: nil))
        _ = q.enqueue(req)
        _ = q.drain(timeout: 30)
        let strip = ImageRenderer(content: RenderQueueStrip(queue: q, compact: false).frame(width: 800, height: 120).viaFormTheme())
        out.append((strip.cgImage != nil, "A3 the queue strip draws"))
        var draft = RenderRequest()
        let form = ImageRenderer(content: RenderSettingsForm(request: Binding(get: { draft }, set: { draft = $0 }), host: q.host, onRender: {}).frame(width: 320).viaFormTheme())
        out.append((form.cgImage != nil, "A3 the render settings form draws"))
        return out
    }

}

extension Result {
    var failureValue: Failure? {
        if case .failure(let e) = self { return e }
        return nil
    }
}
