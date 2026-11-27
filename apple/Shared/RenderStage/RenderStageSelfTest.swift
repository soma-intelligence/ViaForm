import Foundation
import SwiftUI

/// Self test checks for the render stage (track A3): request building, the renders folder,
/// the queue as engine jobs, result actions, library materials and the shared views.
enum RenderStageSelfTest {
    @MainActor static func checks() -> [(Bool, String)] {
        requestChecks()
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
}

private extension Result {
    var failureValue: Failure? {
        if case .failure(let e) = self { return e }
        return nil
    }
}
