import Foundation
import ViaFormFFI

/// A render job as the engine names it (`render.start` answers it): the session, a serial and
/// the generation. All three go back with `render.status`, `render.cancel` and `render.export`.
struct RenderJobID: Codable, Hashable, Sendable {
    let session: UInt64
    let serial: UInt64
    let generation: UInt64

    var json: [String: Any] { ["session": session, "serial": serial, "generation": generation] }

    init(session: UInt64, serial: UInt64, generation: UInt64) {
        self.session = session
        self.serial = serial
        self.generation = generation
    }

    /// Reads the engine's `job` value.
    init?(_ value: Any?) {
        guard let d = value as? [String: Any],
              let s = (d["session"] as? NSNumber)?.uint64Value,
              let n = (d["serial"] as? NSNumber)?.uint64Value,
              let g = (d["generation"] as? NSNumber)?.uint64Value else { return nil }
        self.init(session: s, serial: n, generation: g)
    }
}

/// Where a job is, as `render.status` reports it.
enum RenderPhase: String, Codable {
    case queued, preparing, running, encoding, cancelling, cancelled, completed, failed
    var terminal: Bool { self == .cancelled || self == .completed || self == .failed }
}

/// The completed image's metadata (`frame` in a status reply).
struct RenderFrameInfo: Decodable {
    let job: RenderJobID
    let sceneGeneration: Int
    let width: Int
    let height: Int
    let pngBytes: Int

    enum CodingKeys: String, CodingKey {
        case job, width, height
        case sceneGeneration = "scene_generation"
        case pngBytes = "png_bytes"
    }
}

/// One `render.status` reply.
struct RenderStatus {
    let job: RenderJobID
    let phase: RenderPhase
    let done: Int
    let total: Int
    let error: String?
    let frame: RenderFrameInfo?
    let hasLinearMaster: Bool

    var fraction: Double? { total > 0 ? Double(done) / Double(total) : nil }

    static func parse(_ reply: Any) -> RenderStatus? {
        guard let d = reply as? [String: Any], let job = RenderJobID(d["job"]),
              let progress = d["progress"] as? [String: Any],
              let phase = (progress["phase"] as? String).flatMap(RenderPhase.init(rawValue:)) else { return nil }
        var error: String?
        if let e = d["error"] as? [String: Any] {
            error = (e["message"] as? String) ?? (e["code"] as? String) ?? "The render failed"
        } else if let e = d["error"] as? String {
            error = e
        }
        var frame: RenderFrameInfo?
        if let f = d["frame"], !(f is NSNull), JSONSerialization.isValidJSONObject(f),
           let data = try? JSONSerialization.data(withJSONObject: f) {
            frame = try? JSONDecoder().decode(RenderFrameInfo.self, from: data)
        }
        let master = d["linear_master"]
        return RenderStatus(job: job, phase: phase, done: (progress["done"] as? Int) ?? 0, total: (progress["total"] as? Int) ?? 0,
                            error: error, frame: frame, hasLinearMaster: master != nil && !(master is NSNull))
    }
}

/// The sky around the product for the GPU path tracer (HDR maps need the bundled library,
/// which ViaForm does not build).
enum RenderEnvironment: String, CaseIterable {
    case studio, bright, dark

    var intensity: Double {
        switch self {
        case .studio: 0.5
        case .bright: 1.0
        case .dark: 0.15
        }
    }

    var label: String {
        switch self {
        case .studio: String(localized: "Studio")
        case .bright: String(localized: "Bright")
        case .dark: String(localized: "Dark")
        }
    }
}

/// Which renderer a request runs on.
enum RenderMethod: Equatable {
    case gpuPath, cpuRaster
}

enum RenderRequestError: Error, Equatable, LocalizedError {
    case needsGPU(width: Int, height: Int)

    var errorDescription: String? {
        switch self {
        case .needsGPU: String(localized: "This size needs the GPU renderer, which is not available on this device.")
        }
    }
}

/// What the user asks for: a name, a size, samples, the EXR master and the sky.
struct RenderRequest: Equatable {
    var name: String
    var width: Int
    var height: Int
    var samples: Int
    var linearEXR: Bool
    var environment: RenderEnvironment

    init(name: String = String(localized: "Render"), width: Int = 1920, height: Int = 1080, samples: Int = 256,
         linearEXR: Bool = false, environment: RenderEnvironment = .studio) {
        self.name = name
        self.width = width
        self.height = height
        self.samples = samples
        self.linearEXR = linearEXR
        self.environment = environment
    }

    static let sizePresets: [(String, Int, Int)] = [
        ("HD 1280 x 720", 1280, 720), ("Full HD 1920 x 1080", 1920, 1080), ("4K UHD 3840 x 2160", 3840, 2160), ("Square 2048", 2048, 2048),
    ]
    static let samplePresets = [64, 256, 512, 1024]

    /// The CPU raster's limits: 4096 per side and 4 194 304 pixels.
    static func fitsCPU(width: Int, height: Int) -> Bool { width <= 4096 && height <= 4096 && width * height <= 4_194_304 }

    /// The `render.start` parameters: the GPU path tracer when it is ready, else the CPU
    /// raster preview (no samples, no EXR) up to its limits.
    func startParams(gpuReady: Bool) -> Result<(params: [String: Any], method: RenderMethod), RenderRequestError> {
        if gpuReady {
            let options: [String: Any] = [
                "samples": samples, "max_depth": 8, "tone_map": "aces_fitted", "linear_exr": linearEXR,
                "environment": ["kind": "sky", "intensity": environment.intensity],
            ]
            let settings: [String: Any] = ["width": width, "height": height, "job": ["method": "gpu_path", "options": options]]
            return .success((["settings": settings], .gpuPath))
        }
        guard Self.fitsCPU(width: width, height: height) else { return .failure(.needsGPU(width: width, height: height)) }
        return .success((["settings": ["width": width, "height": height]], .cpuRaster))
    }
}

/// The image hosts the bridge installs in a design session (`vf_render_install`).
struct RenderHostState: Equatable {
    var cpuReady: Bool
    var gpu: GPU

    enum GPU: Equatable {
        case preparing, ready, failed(String)
    }

    var gpuReady: Bool { gpu == .ready }

    /// Installs the CPU worker and, once it is set up, the GPU path tracer. Safe on every tick.
    static func install(_ engine: CADEngine) -> RenderHostState {
        let text: String = engine.withSession { s in
            guard let p = vf_render_install(s) else { return "{}" }
            defer { sc_string_free(p) }
            return String(cString: p)
        }
        let d = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] ?? [:]
        let gpu: GPU = switch d["gpu"] as? String {
        case "ready": .ready
        case "preparing": .preparing
        default: .failed((d["error"] as? String) ?? String(localized: "The GPU renderer is not available."))
        }
        return RenderHostState(cpuReady: d["cpu"] as? String == "ready", gpu: gpu)
    }
}
