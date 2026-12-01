# Track A3: Render Shown and Exported Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A render started in ViaForm runs as a tracked, cancellable job, its image is saved to `<Project>.viaform-data/renders/` with the design revision and shown in the Render workspace (compare, pin, discard, export PNG and EXR), and library materials apply from a browser, on Mac (Fusion Render workspace) and iPad (Shapr3D Visualization mode).

**Architecture:** The bridge installs SolidCraft's image hosts in each design session (the native CPU worker and the Metal GPU path tracer), which ViaForm never did, so `render.start` gets an executor. A new Swift module `apple/Shared/RenderStage/` drives the existing `render.*` commands only: a queue model starts jobs one at a time, polls `render.status`, exports every completed image into the project's render store with `render.export`, mirrors the engine's eight retained results for the index commands, and reports to the pipeline through `FlowModel.startJob` with cancel controls (the Generate pattern). Thin platform layers put this in Fusion's Render workspace on Mac and Shapr3D's Visualization mode on iPad.

**Tech Stack:** Rust (bridge crate `viaform-ffi`, `solidcraft-engine`, `solidcraft-gpu` on wgpu Metal), C ABI, Swift 6 / SwiftUI (macOS 26, iPadOS 26), ImageIO for PNG decode and thumbnails, xcodegen.

**Spec:** `docs/specs/2026-11-27-track-a-full-chain.md` lot A3 (parent `docs/specs/2026-11-27-sota-redesign.md` K3; `docs/specs/VIAFORM-SPEC.md` 7.7). Engine references: `engines/solidcraft/crates/engine/src/cmd/render.rs`, `cmd/render_ui.rs`, `cmd/render/jobs.rs`, `render_jobs.rs`, `engines/solidcraft/docs/render-jobs.md`, `render-settings.md`, `render-finishing-linear-output.md`, `render-gpu-production-envelope.md`. UI references: `docs/research/cad-ui/fusion-desktop.md` 2.11, `docs/research/cad-ui/shapr3d-ipad.md` 2.6.

## Global Constraints

- Never the em dash character, in code, comments, docs, commit messages or UI strings.
- No Claude attribution in commits (no `Co-Authored-By`, no "Generated with").
- Commit only your own paths: `git add <new paths>` then `git commit -m "<message>" -- <paths>`. Never `git add -A`, never switch branch, never a worktree. Branch stays `fusion-layout`.
- Shared files (`bridge/src/lib.rs`, `bridge/Cargo.toml`, root `Cargo.toml`, `apple/project.yml`, `apple/Desk/ProjectWindow.swift`): one-line registration edits only, committed right away in their own commit. Treat `bridge/include/module.modulemap`, `apple/Shared/Model/SelfTest.swift`, `apple/Desk/DeskRootView.swift` (`CommandRouter`), `apple/Touch/TouchToolKeys.swift`, `apple/Touch/TouchRootView.swift` and `apple/Touch/TouchStages.swift` the same way: other lots edit them too.
- Mac and iPad ship together: no task that changes UI is done until both `ViaForm --selftest` (Mac) and the "ViaForm iPad" simulator self test print `ALL PASS`.
- Every user action is an engine command with a schema (`render.*`, `render.library.*`). Swift adds no rendering, no pixel math beyond display, no geometry.
- Commit messages are plain English sentences in the style of `git log --oneline -20` (example: "Render jobs run in the app: the bridge installs the CPU and GPU image hosts").
- `engines/` is a submodule: never edited. Track B owns upstream PRs and `apple/Shared/Render/` (Metal viewport, picking): A3 code lives in `apple/Shared/RenderStage/`, `apple/Desk/RenderWorkspaceMac.swift`, `apple/Touch/TouchRenderStage.swift`, `bridge/src/render.rs`.
- Rust gate on every commit: `cargo test --workspace --exclude viaform-node` green.
- Acceptance (VIAFORM-SPEC 7.7): 3840 x 2160 at 512 samples in under 3 min on an M3 Pro, measured, not assumed; renders saved to `<Project>.viaform-data/renders/` with revision tags; the queue runs as jobs.

Build and run commands used below:

```bash
# Rust
cargo test --workspace --exclude viaform-node
scripts/build-bridge.sh                      # macOS, iOS device, iOS simulator static libs
# Mac app self test
cd apple && xcodegen generate && xcodebuild -project ViaForm.xcodeproj -target ViaForm-macOS -configuration Debug SYMROOT=build build \
  && build/Debug/ViaForm.app/Contents/MacOS/ViaForm --selftest | tail -3
# iPad simulator self test
cd apple && xcodebuild -project ViaForm.xcodeproj -target ViaForm-iOS -sdk iphonesimulator -configuration Debug SYMROOT=build build \
  && xcrun simctl install "ViaForm iPad" build/Debug-iphonesimulator/ViaForm.app \
  && xcrun simctl launch --console-pty "ViaForm iPad" me.somalabs.viaform --selftest | tail -3
```

Expected tail for both self tests: `ALL PASS`.

## Review Focus

1. **The project is unsaved, then saved.** A render made before the first save must not be lost: it lands in a temporary store and moves into `<Project>.viaform-data/renders/` when the project gets a path. Test: `RenderStore.adopt` in Task 3.
2. **The design changes while a render runs.** The image keeps the revision it captured (`scene_generation`), its record says so, and the row shows "Older design" when the current revision differs. Test: stale label check in Task 4.
3. **Memory on iPad with 4K renders.** Eight retained 4K results with EXR masters exceed what an iPad keeps alive; after each export the queue discards the oldest unpinned engine results beyond `retainLimit` (8 on Mac, 3 on iPad). Test: retain limit check in Task 5.
4. **The GPU host is missing or still warming up** (simulator, older iPad, first seconds after launch). A 4K request must not fail silently: below 4096 x 4096 and 4 194 304 pixels the queue falls back to the CPU raster job and says so in the row; above that the Render button explains the GPU is needed and stays disabled. Test: request building in Task 2.
5. **The export target exists or the folder is gone.** `render.export` refuses an existing path without `overwrite: true`; the export panel asks before replacing, and a deleted renders folder is recreated before the automatic save. Test: export checks in Task 5.

---

## File Structure

| Path | New or changed | Responsibility |
|---|---|---|
| `bridge/src/render.rs` | new | `vf_render_install`: shared CPU host, GPU path host set up on a background thread, both installed on a session; Rust tests including the ignored 4K benchmark |
| `bridge/include/viaform_render.h` | new | C declarations for `vf_render_install` |
| `bridge/include/module.modulemap` | 1 line | `header "viaform_render.h"` |
| `bridge/src/lib.rs` | 1 line | `mod render;` |
| `bridge/Cargo.toml` | 1 line | `solidcraft-gpu.workspace = true` |
| `Cargo.toml` | 1 line | `solidcraft-gpu = { path = "engines/solidcraft/crates/gpu" }` |
| `apple/Shared/RenderStage/RenderJobs.swift` | new | Typed values for job ids, phases, status replies and render requests; host install wrapper |
| `apple/Shared/RenderStage/RenderStore.swift` | new | The renders folder, `index.json` records, adopt on save, discard to Trash |
| `apple/Shared/RenderStage/RenderQueueModel.swift` | new | Queue, polling, cancel, automatic export, retained mirror, pipeline job reporting, per-design registry |
| `apple/Shared/RenderStage/RenderResults.swift` | new | Result actions: view, pin, discard, compare, divider, export |
| `apple/Shared/RenderStage/RenderLibraryModel.swift` | new | Library browsing, swatch colours, apply to bodies |
| `apple/Shared/RenderStage/RenderViews.swift` | new | Shared views: result canvas with compare divider, queue strip rows, settings form, material grid |
| `apple/Shared/RenderStage/RenderStageSelfTest.swift` | new | Self test checks for all shared parts |
| `apple/Desk/RenderWorkspaceMac.swift` | new | Fusion Render workspace: Render dialog, Appearance dialog, gallery strip, result overlay, Mac self test checks |
| `apple/Touch/TouchRenderStage.swift` | new | Shapr3D Visualization: left column, right panel tabs (Material, Environment, Render), gallery strip, iPad self test checks |
| `apple/Desk/ProjectWindow.swift` | 3 one-line edits | bottom panel case, `hasBottom`, result overlay modifier |
| `apple/Desk/DeskRootView.swift`, `apple/Desk/StageActions.swift` | 1 line each | route `render.start`, `render.batch`, `render.shots` to the Render dialog |
| `apple/Touch/TouchRootView.swift`, `apple/Touch/TouchToolKeys.swift`, `apple/Touch/TouchStages.swift` | one-line edits, one block removal | route to Visualization, remove the old `TouchRenderInspector` |
| `apple/Shared/Model/SelfTest.swift` | 3 lines | register the three self test groups |
| `docs/render-acceptance.md` | new | Measured 4K timings with machine, commit and settings |

---

### Task 1: Bridge installs the image hosts

**Files:**
- Create: `bridge/src/render.rs`, `bridge/include/viaform_render.h`
- Modify (one line each, own commit first): `Cargo.toml` (`[workspace.dependencies]`), `bridge/Cargo.toml` (`[dependencies]`), `bridge/src/lib.rs` (module list), `bridge/include/module.modulemap`

**Interfaces:**
- Consumes: `ScSession { session: Session }` from `bridge/src/lib.rs` (private field, reachable from the child module), `guard`, `out` helpers; `solidcraft_engine::render::job::CpuHost::for_platform()`, `Session::set_render_job_host`, `Session::register_render_job_host`, `Session::render_job_host`, `solidcraft_gpu::path::host()`.
- Produces: `#[unsafe(no_mangle)] pub unsafe extern "C" fn vf_render_install(s: *mut ScSession) -> *mut c_char` answering `{"cpu": "ready"|"failed", "gpu": "preparing"|"ready"|"failed", "error"?: String}`. Idempotent: safe on every tick. The CPU host is one process-wide `OnceLock<Result<CpuHost, String>>`; the GPU host is one process-wide `OnceLock<Mutex<GpuSetup>>` with `enum GpuSetup { Preparing, Ready(ImageHost), Failed(String) }`, started on the first call on a thread named `viaform-gpu-path`. Each call installs the CPU host when `render_job_host().is_none()` and registers the GPU host when it is ready (registration is idempotent in the engine).

- [ ] **Step 1: Registration lines, own commit**

Add the four one-line edits listed above (`mod render;` after `mod phys;`, `header "viaform_render.h"` after `viaform_phys.h`). Create an empty `bridge/src/render.rs` with only its module doc comment and an empty `viaform_render.h` with an include guard so the tree builds.

```bash
cargo build -p viaform-ffi
git add bridge/src/render.rs bridge/include/viaform_render.h
git commit -m "Bridge registers a render module and depends on the SolidCraft GPU crate" -- Cargo.toml bridge/Cargo.toml bridge/src/lib.rs bridge/include/module.modulemap bridge/src/render.rs bridge/include/viaform_render.h
```

- [ ] **Step 2: Write the failing tests in `bridge/src/render.rs`**

```rust
#[test]
fn install_gives_a_session_a_cpu_host_and_a_small_render_completes_and_exports() {
    // sc_session_new, solid.box {length:40,width:20,height:10}, vf_render_install
    // reply["cpu"] == "ready"
    // render.scene {}, then render.start {"settings":{"width":64,"height":48}}
    // poll render.status {"job": job} until progress.phase is terminal (bounded 30 s)
    // phase == "completed"; frame.width == 64; frame.height == 48
    // render.export {"job": job, "path": <tempdir>/a.png} -> file exists, starts with the PNG signature
    // the same export again without overwrite is an error and the file is unchanged
}

#[test]
fn install_is_idempotent_and_shares_one_cpu_host_across_sessions() {
    // two sessions, vf_render_install twice on each: no error, cpu "ready" every time
}

#[test]
fn gpu_setup_settles_ready_or_failed_within_sixty_seconds() {
    // poll vf_render_install until gpu != "preparing" (bounded 60 s); "failed" carries a non-empty error
}

#[test]
#[ignore = "acceptance benchmark: run on the target machine, see docs/render-acceptance.md"]
fn render_3840_by_2160_at_512_samples_finishes_under_three_minutes() {
    // requires gpu "ready" (panics with the setup error otherwise)
    // design: solid.box 40x20x10, solid.cylinder r 8 h 30, solid.sphere r 12 placed apart (three bodies)
    // render.start {"settings":{"width":3840,"height":2160,"job":{"method":"gpu_path","options":{"samples":512,"max_depth":8,"tone_map":"aces_fitted","linear_exr":true}}}}
    // poll render.status every 100 ms; print phase changes with elapsed seconds
    // assert completed; print and assert RetainedResult seconds (via render.status frame + wall clock) < 180.0
    // export PNG and EXR to a temp dir; assert both files non-empty
}
```

Drive the session through `sc_execute` so the tests cover the C path the app uses. Helper `fn exec(s: *mut ScSession, id: &str, p: Value) -> Value` that unwraps `{"ok"}` and panics with `{"error"}`.

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p viaform-ffi render::`
Expected: FAIL, `vf_render_install` not found (and today `render.start` answers a host error).

- [ ] **Step 4: Implement `vf_render_install` in `bridge/src/render.rs` and declare it in `viaform_render.h`**

The GPU thread calls `solidcraft_gpu::path::host()` inside `catch_unwind` and stores `Ready` or `Failed`. The C declaration: `char *vf_render_install(ScSession *s);` with a comment giving the reply shape and that the string is freed with `sc_string_free`.

- [ ] **Step 5: Run the tests and the workspace gate**

Run: `cargo test -p viaform-ffi render:: && cargo test --workspace --exclude viaform-node`
Expected: PASS (the benchmark stays ignored).

- [ ] **Step 6: The bridge still builds for the three Apple targets**

Run: `scripts/build-bridge.sh`
Expected: three `== target` sections, no error. If `solidcraft-gpu` (wgpu with its `vulkan`/`gles` features) fails for `aarch64-apple-ios*`, change the `bridge/Cargo.toml` line to a `[target.'cfg(target_os = "macos")'.dependencies]` entry, gate the GPU setup in `render.rs` with `#[cfg(target_os = "macos")]` (iOS answers `"gpu": "failed", "error": "GPU path tracing is not built for iPadOS"`), and record that in the commit message: the iPad then renders up to the CPU raster envelope.

- [ ] **Step 7: Commit**

```bash
git commit -m "Render jobs run in the app: the bridge installs the CPU image worker and the Metal path tracer on each design session" -- bridge/src/render.rs bridge/include/viaform_render.h
```

---

### Task 2: Typed render values and request building

**Files:**
- Create: `apple/Shared/RenderStage/RenderJobs.swift`, `apple/Shared/RenderStage/RenderStageSelfTest.swift`
- Modify: `apple/Shared/Model/SelfTest.swift` (one line, own commit)

**Interfaces:**
- Consumes: `CADEngine.execute(_:_:) throws -> Any`, `CADEngine.withSession(_:)`, `vf_render_install` (Task 1).
- Produces:
  - `struct RenderJobID: Codable, Hashable, Sendable { let session: UInt64; let serial: UInt64; let generation: UInt64; var json: [String: Any] }`
  - `enum RenderPhase: String, Codable { case queued, preparing, running, encoding, cancelling, cancelled, completed, failed; var terminal: Bool }`
  - `struct RenderFrameInfo: Decodable { let job: RenderJobID; let sceneGeneration: Int; let width: Int; let height: Int; let pngBytes: Int }` (keys `scene_generation`, `png_bytes`)
  - `struct RenderStatus { let job: RenderJobID; let phase: RenderPhase; let done: Int; let total: Int; let error: String?; let frame: RenderFrameInfo?; let hasLinearMaster: Bool; static func parse(_ reply: Any) -> RenderStatus? }` reading `progress.{phase,done,total}`, `error.message` (or the error text), `frame`, presence of `linear_master`. `var fraction: Double?` is `done/total` when `total > 0`.
  - `struct RenderRequest: Equatable { var name: String; var width: Int; var height: Int; var samples: Int; var linearEXR: Bool; var environment: RenderEnvironment }` with `enum RenderEnvironment: String, CaseIterable { case studio, bright, dark }` and presets `static let sizePresets: [(String, Int, Int)] = [("HD 1280 x 720", 1280, 720), ("Full HD 1920 x 1080", 1920, 1080), ("4K UHD 3840 x 2160", 3840, 2160), ("Square 2048", 2048, 2048)]`, `static let samplePresets = [64, 256, 512, 1024]`.
  - `enum RenderMethod { case gpuPath, cpuRaster }` and `func startParams(gpuReady: Bool) -> Result<(params: [String: Any], method: RenderMethod), RenderRequestError>`.
  - `enum RenderRequestError: Error, Equatable { case needsGPU(width: Int, height: Int) }` with a localized message "This size needs the GPU renderer, which is not available on this device."
  - `struct RenderHostState: Equatable { var cpuReady: Bool; var gpu: GPU; enum GPU: Equatable { case preparing, ready, failed(String) }; static func install(_ engine: CADEngine) -> RenderHostState }` wrapping `vf_render_install`.

GPU params: `{"settings": {"width": w, "height": h, "job": {"method": "gpu_path", "options": {"samples": s, "max_depth": 8, "tone_map": "aces_fitted", "linear_exr": e, "environment": {"kind": "sky", "intensity": i}}}}}` with intensity 0.5 (studio), 1.0 (bright), 0.15 (dark). CPU fallback params: `{"settings": {"width": w, "height": h}}`, allowed only when `w <= 4096 && h <= 4096 && w * h <= 4_194_304`; it ignores samples and EXR (the row says "CPU preview, no EXR").

- [ ] **Step 1: Register the self test group, own commit**

Add after the `RenderToolsSelfTest` line in `SelfTest.swift`:
`for (ok, what) in MainActor.assumeIsolated({ RenderStageSelfTest.checks() }) { check(ok, what) } // A3 render queue`
Create `RenderStageSelfTest.swift` with `enum RenderStageSelfTest { @MainActor static func checks() -> [(Bool, String)] { [] } }`.

```bash
git add apple/Shared/RenderStage/RenderStageSelfTest.swift
git commit -m "Self test runs the render stage checks" -- apple/Shared/Model/SelfTest.swift apple/Shared/RenderStage/RenderStageSelfTest.swift
```

- [ ] **Step 2: Write the failing checks in `RenderStageSelfTest.requestChecks()`**

```swift
// 4K at 512 with GPU ready -> gpuPath, settings.job.options.samples == 512, linear_exr == true, width 3840
// 4K without GPU -> .failure(.needsGPU(width: 3840, height: 2160))
// 1920 x 1080 without GPU -> cpuRaster, settings has no "job" key
// 2048 x 2048 without GPU -> cpuRaster (4 194 304 pixels is the limit, allowed)
// RenderStatus.parse of {"job":{...},"progress":{"phase":"running","done":3,"total":12},"error":null} -> phase .running, fraction 0.25
// RenderStatus.parse of a completed reply with frame {width:64,height:48,scene_generation:7,...} -> frame.sceneGeneration == 7
// RenderHostState.install(DesignModel().engine).cpuReady == true
```

- [ ] **Step 3: Run the Mac self test to see them fail**

Run: the Mac self test command. Expected: build error (types missing) or `FAIL` lines for the new checks.

- [ ] **Step 4: Implement `RenderJobs.swift` with the signatures above**

- [ ] **Step 5: Run Mac and iPad self tests**

Expected: `ALL PASS` on both.

- [ ] **Step 6: Commit**

```bash
git add apple/Shared/RenderStage/RenderJobs.swift
git commit -m "Render requests and job status are typed in Swift, with a CPU preview when the GPU renderer is missing" -- apple/Shared/RenderStage/RenderJobs.swift apple/Shared/RenderStage/RenderStageSelfTest.swift
```

---

### Task 3: Render store in the project's data folder

**Files:**
- Create: `apple/Shared/RenderStage/RenderStore.swift`
- Modify: `apple/Shared/RenderStage/RenderStageSelfTest.swift`

**Interfaces:**
- Consumes: nothing from earlier tasks except `RenderJobID`.
- Produces:
  - `struct RenderRecord: Codable, Identifiable, Equatable { let id: UUID; var name: String; let png: String; var exr: String?; let width: Int; let height: Int; let samples: Int; let method: String; let seconds: Double; let sceneGeneration: Int; let designRevision: String?; let created: Date; var pinned: Bool }` (file names relative to the renders folder).
  - `@MainActor final class RenderStore { private(set) var folder: URL; private(set) var records: [RenderRecord]; init(projectPath: String?); static func folder(projectPath: String?) -> URL; func newFileURL(stem: String, sceneGeneration: Int, ext: String) -> URL; func append(_ r: RenderRecord) throws; func setPinned(_ id: UUID, _ on: Bool) throws; func discard(_ id: UUID) throws; func adopt(projectPath: String) throws; func url(of file: String) -> URL }`.
  - `folder(projectPath:)`: `/a/b/Foo.viaform` gives `/a/b/Foo.viaform-data/renders`; nil gives `FileManager.default.temporaryDirectory/ViaForm Renders/<UUID>/renders` (one UUID per store).
  - `newFileURL`: `<stem>-r<sceneGeneration>-<yyyyMMdd-HHmmss>.<ext>`, with `-2`, `-3` suffixes until the path is free; creates the folder when missing.
  - `index.json` in the folder holds `{"version": 1, "renders": [RenderRecord]}`, ISO 8601 dates, written atomically. Unknown future `version` reads as empty and is never overwritten (a newer app's index survives).
  - `discard` moves the PNG and EXR to the Trash (`FileManager.trashItem`), falling back to `removeItem` where Trash is unavailable (iPad app container), then removes the record.
  - `adopt(projectPath:)` moves every file and the index from a temporary store into the project's folder (merging with an existing index, renaming on clashes) and switches `folder`.

- [ ] **Step 1: Write the failing checks in `RenderStageSelfTest.storeChecks()`**

```swift
// folder(projectPath: "/tmp/x/Foo.viaform").path == "/tmp/x/Foo.viaform-data/renders"
// a temp store: newFileURL("Shot", 7, "png") ends with "-r7-" ... ".png"; a second call with the file created gives a "-2" name
// append two records, a new RenderStore on the same folder reads both back, order kept, pinned false
// setPinned(first, true) persists
// discard(second): its file is gone from the folder and records.count == 1
// adopt(projectPath: <tmp>/P.viaform): files now under <tmp>/P.viaform-data/renders, index lists them, old temp folder empty
// an index.json with "version": 99 reads as empty records and is byte for byte unchanged after append is refused (append throws)
```

- [ ] **Step 2: Run the Mac self test to see them fail**

Expected: build error or `FAIL` for the store checks.

- [ ] **Step 3: Implement `RenderStore.swift`**

- [ ] **Step 4: Run Mac and iPad self tests**

Expected: `ALL PASS` on both (the iPad run exercises the `removeItem` fallback).

- [ ] **Step 5: Commit**

```bash
git add apple/Shared/RenderStage/RenderStore.swift
git commit -m "Renders are kept beside the project in Name.viaform-data/renders with an index of sizes, samples, time and design revision" -- apple/Shared/RenderStage/RenderStore.swift apple/Shared/RenderStage/RenderStageSelfTest.swift
```

---

### Task 4: Render queue with progress, cancel and pipeline job

**Files:**
- Create: `apple/Shared/RenderStage/RenderQueueModel.swift`
- Modify: `apple/Shared/RenderStage/RenderStageSelfTest.swift`

**Interfaces:**
- Consumes: Task 2 types, Task 3 `RenderStore`, `DesignModel.engine`, `FlowModel.startJob(_:verb:label:total:expected:controls:)`, `FlowModel.progress(job:fraction:done:total:label:)`, `FlowModel.end(job:error:summary:data:)`, `FlowModel.cancel(job:)`, `FlowModel.revisionName(of:)`, `FlowModel.documentKey`, `FlowModel.isProjectFile`.
- Produces:
  - `struct RenderQueueEntry: Identifiable { let id: UUID; let request: RenderRequest; var method: RenderMethod?; var job: RenderJobID?; var state: State; var fraction: Double?; var record: RenderRecord?; var thumbnail: CGImage?; enum State: Equatable { case waiting, running(RenderPhase), completed, failed(String), cancelled } }`
  - `@MainActor @Observable final class RenderQueueModel { private(set) var entries: [RenderQueueEntry]; private(set) var host: RenderHostState; let store: RenderStore; private(set) var retained: [RenderJobID]; var retainLimit: Int; var presentingSettings: Bool; var draft: RenderRequest; static func of(_ design: DesignModel, flow: FlowModel) -> RenderQueueModel; func enqueue(_ r: RenderRequest) -> Result<UUID, RenderRequestError>; func cancel(_ id: UUID); func cancelAll(); func tick(); func drain(timeout: TimeInterval) -> Bool; func isStale(_ e: RenderQueueEntry) -> Bool }`
  - `of(_:flow:)` keeps one model per design in a static `[ObjectIdentifier: RenderQueueModel]` with weak design references (like `ProjectFiles.entries`), so Desk, Touch and `CommandRouter` find the same queue without new state in `ProjectWindow`. `retainLimit` is 8 on macOS and 3 on iOS.
  - `tick()` is one non-blocking step: install hosts while the GPU is preparing; start the first waiting entry when nothing runs (`render.scene {}` then `render.start` with `startParams`); poll `render.status {"job": ...}` for the running entry; on `completed` call `private func saveCompleted(_ e: inout RenderQueueEntry, _ s: RenderStatus) throws` (`render.export` PNG to `store.newFileURL`, plus EXR when `request.linearEXR && status.hasLinearMaster`; recreates the folder when it was deleted), append the `RenderRecord` (`designRevision: flow.revisionName(of: "design")`, `seconds` from wall clock between start and the completed poll), decode a 160 px thumbnail with `CGImageSourceCreateThumbnailAtIndex`, append the job to `retained` (drop the front past 8, matching the engine's oldest-first eviction).
  - A `Task` loop calls `tick()` every 0.25 s while any entry is waiting or running and stops when the queue is idle. All engine calls go through `design.engine.execute` (not `DesignModel.run`, so polling does not refresh the scene or touch `lastRun`).
  - Pipeline: the first start opens one `flow.startJob("render.shots", verb: "Rendering", label: <entry name>, total: <entries in this run>, controls: .init(cancel: { [weak self] in self?.cancelAll() }))`; each poll reports `flow.progress(job:fraction:done:total:label:)`; the run ends with `flow.end(job:summary:)` ("3 renders saved"), or `flow.end(job:error:)` when the last one failed, or `flow.cancel(job:)` path through the controls. Command-. reaches it through the existing `FlowModel.stopJob(stage:)`.
  - `cancel(_:)`: a waiting entry becomes `.cancelled` without an engine call; the running one sends `render.cancel {"job": ...}` and becomes `.cancelled` when status says so.
  - `isStale`: record `sceneGeneration` differs from the current `design.snapshot` revision.
  - Project path changes (`flow.documentKey` with `flow.isProjectFile`) call `store.adopt(projectPath:)`; the views observe `flow` and call `RenderQueueModel.projectPathChanged(_:)`.

- [ ] **Step 1: Write the failing checks in `RenderStageSelfTest.queueChecks()`**

```swift
// design with solid.box 40x20x10, flow = FlowModel(), q = RenderQueueModel.of(design, flow: flow)
// q.host.cpuReady
// enqueue two 64 x 48 requests named "A" and "B" (CPU path), then cancel(B's id) while waiting
// q.drain(timeout: 30) == true
// entries[0].state == .completed, entries[0].record != nil, the PNG exists at store.url(of: record.png)
// entries[1].state == .cancelled and no file was written for it
// q.retained.count == 1
// flow.job(on: "render.shots") == nil after the run (the job ended), and flow.revisionName(of: "render") != nil
// a third request, then design.run("solid.box", ...) before draining: after drain, q.isStale(entries[2]) == true
// a running cancel: enqueue a 1024 x 1024 CPU request, tick once, cancel it, drain -> state .cancelled
```

- [ ] **Step 2: Run the Mac self test to see them fail**

Expected: build error or `FAIL` for the queue checks.

- [ ] **Step 3: Implement `RenderQueueModel.swift`**

- [ ] **Step 4: Run Mac and iPad self tests**

Expected: `ALL PASS` on both.

- [ ] **Step 5: Commit**

```bash
git add apple/Shared/RenderStage/RenderQueueModel.swift
git commit -m "Render queue: jobs start one after another, progress comes from render.status, Cancel and Command-period stop them, and every finished image is saved to the project" -- apple/Shared/RenderStage/RenderQueueModel.swift apple/Shared/RenderStage/RenderStageSelfTest.swift
```

---

### Task 5: Result actions: view, compare, pin, discard, export

**Files:**
- Create: `apple/Shared/RenderStage/RenderResults.swift`
- Modify: `apple/Shared/RenderStage/RenderQueueModel.swift` (call `trimRetained()` after each save), `apple/Shared/RenderStage/RenderStageSelfTest.swift`

**Interfaces:**
- Consumes: `RenderQueueModel` (`retained`, `entries`, `store`, `design`), `RenderStore.setPinned`, `RenderStore.discard`.
- Produces (an extension of `RenderQueueModel`, each one engine command, engine error shown in the caller's `InlineError`):
  - `enum RenderViewMode: String { case model, image, fit, actual }`; `private(set) var viewMode: RenderViewMode`; `private(set) var shown: UUID?` (entry id).
  - `func show(_ id: UUID) throws` runs `render.result.pin {"job": job}` then `render.result.view {"view": "image"}`; `func setView(_ m: RenderViewMode) throws` runs `render.result.view {"view": m.rawValue}`; `func closeResult() throws` runs `render.result.close {}`.
  - `func pin(_ id: UUID, _ on: Bool) throws` updates `RenderStore.setPinned` and, when retained, `render.result.pin {"job": job}` (on) or `{"job": null}` (off, clears selection only).
  - `func discard(_ id: UUID) throws`: when retained, `render.result.discard {"index": i}` with `i = retained.firstIndex(of: job)` and removes it from `retained`; then `store.discard`; then removes the entry.
  - `private(set) var comparison: (left: UUID, right: UUID)?`, `private(set) var divider: Double = 0.5`; `func compare(_ left: UUID, _ right: UUID) throws` runs `render.compare {"left": li, "right": ri}` (retained indices); `func endCompare() throws` runs `render.compare {"off": true}`; `func moveDivider(to p: Double) throws` runs `render.compare.divider {"position": p}` and stores the echoed clamped value.
  - `enum RenderExportFormat: String { case png, exr }`; `func export(_ id: UUID, to url: URL, format: RenderExportFormat, overwrite: Bool) throws` runs `render.export {"job": job, "path": url.path, "format": format.rawValue, "overwrite": overwrite}`.
  - `func canEngineAct(_ id: UUID) -> Bool`: the entry's job is in `retained`. Records from earlier sessions are shown from their saved PNG; their Compare and Export menu items are disabled with the reason "From an earlier session: use Show in Finder" (Mac) or "Share" (iPad), which hand over the saved file.
  - `func trimRetained()`: while `retained.count > retainLimit`, discard the oldest retained job whose record is not pinned via `render.result.discard` (the files on disk stay).

- [ ] **Step 1: Write the failing checks in `RenderStageSelfTest.resultChecks()`**

```swift
// three 64 x 48 CPU renders drained into q
// show(entries[1].id): viewMode == .image, shown == entries[1].id
// setView(.actual): viewMode == .actual; closeResult(): viewMode == .model
// compare(e0, e2): comparison set; moveDivider(to: 2.0): divider == 0.95; moveDivider(to: -1): divider == 0.05
// compare(e0, e0) throws (sides must differ)
// pin(e0, true): store record pinned
// discard(e1): retained.count == 2, its file gone, entries.count == 2, and compare(e0, e2) still works (indices remapped)
// export(e0, to: tmp/out.png, format: .png, overwrite: false) writes a PNG; the same again throws; overwrite: true succeeds
// export(e0, to: tmp/out.exr, format: .exr, ...) throws with the engine's "no raw linear master" message on the CPU path
// if q.host.gpu == .ready: a 128 x 72 gpu request with linearEXR drains, record.exr != nil, EXR file starts with 0x76 0x2f 0x31 0x01
// retainLimit = 2, two more renders: retained.count == 2 and the pinned e0 is still retained
```

- [ ] **Step 2: Run the Mac self test to see them fail**

- [ ] **Step 3: Implement `RenderResults.swift` and the `trimRetained()` call**

- [ ] **Step 4: Run Mac and iPad self tests**

Expected: `ALL PASS` on both (the GPU EXR check runs on the Mac and is skipped with a printed note when the simulator has no GPU host).

- [ ] **Step 5: Commit**

```bash
git add apple/Shared/RenderStage/RenderResults.swift
git commit -m "Render results open in the workspace, compare with a divider, pin, discard and export as PNG or EXR through the engine" -- apple/Shared/RenderStage/RenderResults.swift apple/Shared/RenderStage/RenderQueueModel.swift apple/Shared/RenderStage/RenderStageSelfTest.swift
```

---

### Task 6: Library materials

**Files:**
- Create: `apple/Shared/RenderStage/RenderLibraryModel.swift`
- Modify: `apple/Shared/RenderStage/RenderStageSelfTest.swift`

**Interfaces:**
- Consumes: `DesignModel.engine`, `DesignModel.run(_:_:quiet:)` (apply goes through `run` so it is one undo step and the scene refreshes), `DesignModel.selectedBodies: Set<String>`, `DesignModel.snapshot.bodies`.
- Produces:
  - `struct RenderMaterial: Identifiable, Hashable { let id: String; let name: String; let family: String?; let kind: Kind; enum Kind: String { case surfaces, seleneAppearances = "selene_appearances" } }`
  - `@MainActor @Observable final class RenderLibraryModel { var query: String; private(set) var items: [RenderMaterial]; private(set) var nextOffset: Int?; private(set) var error: String?; init(design: DesignModel); func reload(); func loadMore(); func swatch(_ m: RenderMaterial) -> SIMD3<Float>?; func apply(_ m: RenderMaterial, to bodies: [String]) -> Bool }`
  - `reload()` runs `render.library.list {"kind": k, "query": query, "availability": "usable", "offset": 0, "limit": 48}` for both kinds and merges (surfaces first). `loadMore()` follows `next_offset`.
  - `swatch(_:)` runs `render.library.describe {"kind", "id"}` once per id (cached): for `SURF-*` the mean of `base_linear_low` and `base_linear_high` (linear, converted to sRGB for display); for `SELENE-AP-*` `baseline_projection.runtime_parameters.color`. Unknown shapes give nil and a neutral grey tile.
  - `apply(_:to:)` runs `render.library.appearance.apply {"id": m.id, "variant": "uniform_opaque", "bodies": bodies}`; empty `bodies` returns false with the message "Select one or more bodies first."
  - Mac and iPad call it with `Array(design.selectedBodies)`, or all visible bodies when the user picks "Apply to all bodies".

- [ ] **Step 1: Write the failing checks in `RenderStageSelfTest.libraryChecks()`**

```swift
// lib = RenderLibraryModel(design: d) on a design with one box; lib.reload()
// lib.items is not empty, lib.error == nil, every id starts with "SURF-" or "SELENE-AP-"
// lib.swatch(lib.items[0]) != nil
// let undo = d.snapshot.undo; lib.apply(lib.items[0], to: [d.snapshot.bodies[0].name]) == true; d.snapshot.undo == undo + 1
// d.undo(); d.snapshot.undo == undo
// lib.apply(lib.items[0], to: []) == false
// lib.query = "zzzz-no-match"; reload(); items.isEmpty
```

- [ ] **Step 2: Run the Mac self test to see them fail**

- [ ] **Step 3: Implement `RenderLibraryModel.swift`**

- [ ] **Step 4: Run Mac and iPad self tests**

Expected: `ALL PASS` on both.

- [ ] **Step 5: Commit**

```bash
git add apple/Shared/RenderStage/RenderLibraryModel.swift
git commit -m "Library materials from the render library apply to the selected bodies in one undo step" -- apple/Shared/RenderStage/RenderLibraryModel.swift apple/Shared/RenderStage/RenderStageSelfTest.swift
```

---

### Task 7: Shared render views

**Files:**
- Create: `apple/Shared/RenderStage/RenderViews.swift`
- Modify: `apple/Shared/RenderStage/RenderStageSelfTest.swift`

**Interfaces:**
- Consumes: Tasks 2 to 6 models, theme tokens (`VFSpace`, `VFFont`, `VFSize`, `theme.ink*`), `InlineError`, the Shapr3D controls (`.vfPrimary`, `.vfSecondary`).
- Produces:
  - `struct RenderResultCanvas: View { let queue: RenderQueueModel }`: the shown PNG (decoded once per record with ImageIO, kept as `CGImage`), Fit or Actual size from `queue.viewMode`, and in comparison the right image clipped from `divider * width` with a draggable 2 pt handle calling `moveDivider(to:)` (throttled to one command per 50 ms). Labels "Older design" when `isStale`.
  - `enum RenderCompareGeometry { static func split(width: CGFloat, position: Double) -> CGFloat; static func position(x: CGFloat, width: CGFloat) -> Double }` (pure, clamped to 0.05...0.95).
  - `struct RenderQueueStrip: View { let queue: RenderQueueModel; var compact: Bool }`: horizontal rows: thumbnail (or progress ring while running), size "3840 x 2160", state text ("Waiting", "Rendering 42 %", "Saved in 2 min 14 s", "Cancelled", the failure text), pin badge, "CPU preview" tag for the fallback. Row menu: Open, Compare With Shown, Pin or Unpin, Export PNG..., Export EXR... (disabled without an EXR master), Show in Finder or Share, Discard, Cancel while running. VoiceOver label combines name, size and state.
  - `struct RenderSettingsForm: View { @Binding var request: RenderRequest; let host: RenderHostState; let onRender: () -> Void }`: name field, size preset menu plus custom width and height fields (1...8192), samples menu, "Keep EXR master" switch (GPU only), environment picker; the Render button is disabled with the `RenderRequestError` message when `startParams` fails, and shows "Preparing GPU renderer..." while the GPU host is preparing.
  - `struct RenderMaterialGrid: View { let library: RenderLibraryModel; let apply: (RenderMaterial) -> Void }`: search field and a lazy grid of swatches with names, infinite scroll via `loadMore()`.
  - `func rowStateText(_ e: RenderQueueEntry) -> String` (pure, used by the strip and tests).
  - `extension Notification.Name { static let vfRenderDialog = Notification.Name("viaform.renderDialog"); static let vfAppearanceDialog = Notification.Name("viaform.appearanceDialog") }` (object: the `DesignModel`), shared so Desk and Touch routers both post them.

- [ ] **Step 1: Write the failing checks in `RenderStageSelfTest.viewChecks()`**

```swift
// RenderCompareGeometry.split(width: 1000, position: 0.5) == 500; position(x: 2000, width: 1000) == 0.95; position(x: -5, width: 1000) == 0.05
// rowStateText for .running(.running) with fraction 0.42 == "Rendering 42 %"
// rowStateText for .completed with record.seconds 134 == "Saved in 2 min 14 s"
// rowStateText for .failed("Out of memory") == "Out of memory"
// ImageRenderer(content: RenderQueueStrip(queue: q, compact: false).frame(width: 800, height: 120)).cgImage != nil
// ImageRenderer(content: RenderSettingsForm(...).frame(width: 320)).cgImage != nil
```

- [ ] **Step 2: Run the Mac self test to see them fail**

- [ ] **Step 3: Implement `RenderViews.swift`**

- [ ] **Step 4: Run Mac and iPad self tests**

Expected: `ALL PASS` on both.

- [ ] **Step 5: Commit**

```bash
git add apple/Shared/RenderStage/RenderViews.swift
git commit -m "Shared render views: result canvas with a compare divider, queue strip, render settings and material grid" -- apple/Shared/RenderStage/RenderViews.swift apple/Shared/RenderStage/RenderStageSelfTest.swift
```

---

### Task 8: Mac, Fusion's Render workspace

**Files:**
- Create: `apple/Desk/RenderWorkspaceMac.swift`
- Modify (one line each, own commit): `apple/Desk/ProjectWindow.swift` (3 lines), `apple/Desk/DeskRootView.swift` (`CommandRouter.run`), `apple/Desk/StageActions.swift` (`case "render.shots"`), `apple/Shared/Model/SelfTest.swift` (Mac block)

**Interfaces:**
- Consumes: `RenderQueueModel.of(_:flow:)`, `RenderLibraryModel`, Task 7 views and notification names, `DesignCanvas` (unchanged), Fusion tokens (`FusionTokens`, `theme.fusion`).
- Produces:
  - `struct RenderGalleryPanel: View { let model: DesignModel; let flow: FlowModel }`: Fusion's rendering gallery strip as the Render bottom panel (`VFHairline` then `RenderQueueStrip`), empty state "Use Render to save renderings to your gallery".
  - `extension View { func renderWorkspace(model: DesignModel, flow: FlowModel, active: Bool) -> some View }`: when active, overlays `RenderResultCanvas` over the canvas while `viewMode != .model` (Escape runs `closeResult()`), floats the Render dialog (Fusion's Render dialog: Image size, Render quality, Renderer: Local GPU or CPU preview, EXR, Render button) and the Appearance dialog (`RenderMaterialGrid` titled "Appearance", Library tab, applies to the selection, key A), each opened by its notification.
  - `enum RenderWorkspaceMacSelfTest { @MainActor static func checks() -> [(Bool, String)] }`.
- One-line edits:
  - `ProjectWindow.swift` `hasBottom`: add `.render` to the array.
  - `ProjectWindow.swift` `bottom` switch: `case .render: RenderGalleryPanel(model: model, flow: flow)`.
  - `ProjectWindow.swift` `content`: append `.renderWorkspace(model: model, flow: flow, active: workspace == .render)` to the `DesignCanvas(...)` expression in `case .design, .assemble, .render:`.
  - `DeskRootView.swift` `CommandRouter.run` switch: `case "render.start", "render.batch": NotificationCenter.default.post(name: .vfRenderDialog, object: m); return`.
  - `StageActions.swift` `case "render.shots"`: replace the `CommandRouter.run` line with `NotificationCenter.default.post(name: .vfRenderDialog, object: model)`.
  - `SelfTest.swift`, inside the existing `#if os(macOS)` block: `for (ok, what) in MainActor.assumeIsolated({ RenderWorkspaceMacSelfTest.checks() }) { check(ok, what) } // A3 Fusion Render`.

- [ ] **Step 1: Write the failing checks in `RenderWorkspaceMacSelfTest.checks()`**

```swift
// the Render dialog's Render button on a 320 x 240 CPU request enqueues one entry in RenderQueueModel.of(d, flow: f)
// posting .vfRenderDialog with d sets queue.presentingSettings == true
// ImageRenderer of RenderGalleryPanel at 1200 x 140 renders, and with one saved record shows no empty-state text
// CommandRouter.run(<render.start CommandInfo>, d) leaves d.genericCommand == nil (routed to the dialog, not the generic form)
// the Appearance dialog applies the first library material to d.selectedBodies and d.snapshot.undo grows by 1
```

- [ ] **Step 2: Run the Mac self test to see them fail**

- [ ] **Step 3: Make the one-line edits, build, commit them alone**

```bash
git commit -m "Render workspace on the Mac gets its gallery panel, result overlay and Render dialog routing" -- apple/Desk/ProjectWindow.swift apple/Desk/DeskRootView.swift apple/Desk/StageActions.swift apple/Shared/Model/SelfTest.swift
```

(Build first with a stub `RenderWorkspaceMac.swift` holding its declarations so the tree compiles; add it to this commit with `git add`.)

- [ ] **Step 4: Implement `RenderWorkspaceMac.swift`**

Follow `docs/research/cad-ui/fusion-desktop.md` 2.11: RENDER tab, SETUP / IN-CANVAS RENDER / RENDER panels come from the engine registry (`StageRibbon` already filters `RENDER*` tabs), gallery strip at the bottom. SF Symbols only, ViaForm names and colours.

- [ ] **Step 5: Run Mac and iPad self tests**

Expected: `ALL PASS` on both (iPad confirms the shared code still compiles without Desk).

- [ ] **Step 6: Check by hand on the Mac**

Run: `build/Debug/ViaForm.app/Contents/MacOS/ViaForm --drone`, open Render, press R, render Full HD at 64 samples, cancel one at 4K with Command-period, open, compare, pin, export PNG and EXR. Expected: each step works, files appear in the project's `.viaform-data/renders` after a save.

- [ ] **Step 7: Commit**

```bash
git add apple/Desk/RenderWorkspaceMac.swift
git commit -m "Mac Render workspace follows Fusion: Render dialog, Appearance library, rendering gallery at the bottom and the result over the canvas" -- apple/Desk/RenderWorkspaceMac.swift
```

---

### Task 9: iPad, Shapr3D's Visualization mode

**Files:**
- Create: `apple/Touch/TouchRenderStage.swift`
- Modify (own commit): `apple/Touch/TouchRootView.swift` (one-line edits), `apple/Touch/TouchToolKeys.swift` (one line), `apple/Touch/TouchStages.swift` (remove the `TouchRenderInspector` struct block only), `apple/Shared/Model/SelfTest.swift` (one line in the iOS part)

**Interfaces:**
- Consumes: `RenderQueueModel.of(_:flow:)`, `RenderLibraryModel`, Task 7 views, `TouchInspectorCard`, `TouchRail` tiles, `VFSize.touchTarget`.
- Produces:
  - `struct TouchVisualizationColumn: View { let model: DesignModel; let flow: FlowModel }`: Shapr3D's left column for Visualization: Material, Environment, Render (Capture), Gallery tiles (`shapr3d-ipad.md` 2.6). AR is not in this lot.
  - `struct TouchVisualizationPanel: View { let model: DesignModel; let flow: FlowModel; let open: (Workspace) -> Void }`: right panel with tabs Material (search plus swatch grid, "Change" applies to the selected bodies, select by tap or box as in Modeling), Environment (`RenderEnvironment` picker), Render (`RenderSettingsForm`, Capture button), keeps `TouchFlowRows(flow:stage:.render,open:)` at the end.
  - `struct TouchRenderLayer: View { let model: DesignModel; let flow: FlowModel }`: `RenderResultCanvas` over the 3D view when a result is open, and the gallery strip (`RenderQueueStrip(compact: true)`) above the bottom zone; Share uses `ShareLink` on the saved PNG.
  - `enum TouchRenderStageSelfTest { @MainActor static func checks() -> [(Bool, String)] }`.
- One-line edits in `TouchRootView.swift`:
  - `rightCard`: `case .render: TouchVisualizationPanel(model: model, flow: flow, open: open)`.
  - `tools`: add `case .render: TouchVisualizationColumn(model: model, flow: flow)` above `case .assemble, .render:`, and change that line to `case .assemble:` with `groups: 2`.
  - `designStage` ZStack: `if stage == .render { TouchRenderLayer(model: model, flow: flow) }` after the viewport.
  - line 581 action: `case .render: return (String(localized: "Render Shot"), { RenderQueueModel.of(model, flow: flow).presentingSettings = true })`.
  - line 714: `case "render.shots": open(.render); RenderQueueModel.of(model, flow: flow).presentingSettings = true`.
- `TouchToolKeys.swift` switch: `case "render.start", "render.batch": NotificationCenter.default.post(name: .vfRenderDialog, object: m); return`. `TouchVisualizationPanel` observes the notification and opens its Render tab.

- [ ] **Step 1: Write the failing checks in `TouchRenderStageSelfTest.checks()`**

```swift
// ImageRenderer of TouchVisualizationPanel at 360 x 700 renders with tabs "Material", "Environment", "Render"
// the Render tab's Capture on a 320 x 240 CPU request enqueues one entry and drains to .completed
// RenderQueueModel.of(d, flow: f).retainLimit == 3 on iOS
// Material tab "Change" with one selected body applies and d.snapshot.undo grows by 1
// TouchToolRouter (TouchToolKeys) on render.start leaves d.genericCommand == nil
```

- [ ] **Step 2: Run the iPad self test to see them fail**

- [ ] **Step 3: Make the one-line edits and the block removal, build both platforms, commit them alone**

```bash
git commit -m "iPad Render stage opens Visualization instead of the old render card" -- apple/Touch/TouchRootView.swift apple/Touch/TouchToolKeys.swift apple/Touch/TouchStages.swift apple/Shared/Model/SelfTest.swift apple/Touch/TouchRenderStage.swift
```

(With a stub `TouchRenderStage.swift` holding the four declarations, added with `git add` first.)

- [ ] **Step 4: Implement `TouchRenderStage.swift`**

Touch targets at least `VFSize.touchTarget`, Pencil and finger both select bodies, left-handed setting mirrors the column like the Modeling column.

- [ ] **Step 5: Run iPad and Mac self tests**

Expected: `ALL PASS` on both.

- [ ] **Step 6: Check by hand on the simulator**

Open "ViaForm iPad", Render stage, apply a material, capture Full HD, open it, compare two, pin, share. Expected: each step works; a 4K request shows the GPU message when the simulator has no GPU host.

- [ ] **Step 7: Commit**

```bash
git add apple/Touch/TouchRenderStage.swift
git commit -m "iPad Render stage follows Shapr3D Visualization: Material, Environment and Render tabs, capture into the gallery, compare, pin and share" -- apple/Touch/TouchRenderStage.swift
```

---

### Task 10: Measured acceptance

**Files:**
- Create: `docs/render-acceptance.md`

**Interfaces:**
- Consumes: the ignored benchmark of Task 1 and the Mac app (Task 8).

- [ ] **Step 1: Run the benchmark on this Mac and record it**

Run: `cargo test -p viaform-ffi --release -- --ignored render_3840_by_2160_at_512_samples_finishes_under_three_minutes --nocapture`
Expected: PASS and a printed line with the seconds. Note the machine (`sysctl -n machdep.cpu.brand_string`; this checkout's machine reports Apple M5 Max) and `git rev-parse --short HEAD`.

- [ ] **Step 2: Run the same render in the app**

In the Mac app: drone sample, Render, 4K UHD, 512 samples, EXR on. Read the saved record's `seconds` from `index.json`. Expected: within 10 % of the benchmark (the app adds only polling).

- [ ] **Step 3: Get the M3 Pro number**

The criterion names an M3 Pro. Ask Quentin to run Step 1 on an M3 Pro (same command, same commit) or to accept the measured machine in its place. Do not write "under 3 min on M3 Pro" until that run exists.

- [ ] **Step 4: Write `docs/render-acceptance.md`**

One table: machine, OS, commit, scene (three bodies of the benchmark, drone sample in the app), size, samples, method, seconds, PNG and EXR sizes, pass or fail against 180 s. Plain English, no em dash.

- [ ] **Step 5: Commit**

```bash
git add docs/render-acceptance.md
git commit -m "Render acceptance measured: 3840 x 2160 at 512 samples timed by the benchmark and in the app" -- docs/render-acceptance.md
```

---

## Spec issues found while planning

1. `render.result.view` does not return an image: it is a view mode echo (`model`, `image`, `fit`, `actual`). No command returns pixels; the only way out is `render.export` (or the in-process `JobHandle`). The plan exports every completed image into the renders folder and displays that file.
2. ViaForm never installs a render job host (`sc_session_new` builds a bare `Session`), so `render.start` has no executor today. K3 is wider than missing polls. Task 1 fixes it and pulls `solidcraft-gpu` (wgpu) into the bridge, which may not build for iOS as is.
3. The CPU raster caps output at 4096 per side and 4 194 304 pixels: 3840 x 2160 (8 294 400 pixels) is only possible with the GPU path tracer. EXR exists only for GPU jobs started with `linear_exr: true`.
4. The criterion names an M3 Pro; this checkout runs on an Apple M5 Max. A real M3 Pro run (or Quentin's acceptance of another machine) is needed.
5. Spec section 4 puts every long job on `core::flow::Worker`, but render jobs live in the design session that Swift owns; the plan follows the Generate pattern (`FlowModel.startJob` with cancel controls, Swift polling), which gives the same progress, cancel and Command-period.
6. There is no `render.result.list`: index commands (`render.result.discard`, `render.compare`) need a Swift mirror of the eight retained results, and renders from an earlier session cannot be compared or exported through the engine. A list command would be an upstream PR (track B).
7. HDR environments need the engine's `bundled-render-library` feature, off in ViaForm; the Environment tab uses the sky environment only.
8. The brief names `SolidCraft --selftest` and a "SolidCraft iPad" simulator; the app is `ViaForm` and the simulator is "ViaForm iPad".
