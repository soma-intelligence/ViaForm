import Foundation
import SwiftUI

/// Self test checks for the render stage (track A3): request building, the renders folder,
/// the queue as engine jobs, result actions, library materials and the shared views.
enum RenderStageSelfTest {
    @MainActor static func checks() -> [(Bool, String)] {
        requestChecks() + storeChecks() + queueChecks()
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
        out.append((first.lastPathComponent.hasPrefix("Shot-r7-") && first.pathExtension == "png" && second.deletingPathExtension().lastPathComponent.hasSuffix("-2"),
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

}

extension Result {
    var failureValue: Failure? {
        if case .failure(let e) = self { return e }
        return nil
    }
}
