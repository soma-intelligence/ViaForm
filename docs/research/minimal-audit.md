# ViaForm minimal audit

Date: 2026-11-27. Branch `fusion-layout`, working tree read as found (89 changed or untracked paths
from other live sessions: Stress, report, four-layer PCB, HandKit render). Read only: nothing was
edited, staged or committed except this file.

## 0. Frame and evidence

**Goal used for every verdict.** ViaForm is Quentin's own work tool to design his real parts and
boards end to end (HandKit hand, Soma devices), replacing Fusion and KiCad, on Mac (Fusion
identical) and iPad (Shapr3D identical). Four domains: CAD; electronics (schematic, PCB, SPICE);
generative and simulation (FEA, kinematics, physics, fluid); AI agents. Keep what the project
needs, remove what it does not. Planned work in tracks A, B and C is KEEP unless superseded.

**Conflict to settle first (Q0).** `docs/specs/2026-11-27-viaform-pro-roadmap.md` (P-D1 to P-D10,
same day) turns ViaForm into a product for pro teams: cloud, accounts, shared learning model,
real-to-virtual pillar, tiers 2 and 3. Roughly 84,000 lines of Rust (18 crates), 8,900 lines of
Swift (Pro Lab), the 8,900 line ViaScan package and the 8,300 line Go `cloud/` exist only for that
roadmap. The parent spec (`2026-11-27-sota-redesign.md` section 1) puts accounts, cloud sync and the
robot link out of scope, and Electron in maintenance (D-1). This audit assumes the owner's latest
statement ("mon outil de travail", minimal) supersedes the pro roadmap. If not, most REMOVE lines
on pro crates become DEFER.

**How use was measured.**
- Rust: `rg` of each `viaform_<crate>` path across the workspace, `Cargo.toml` reverse deps, and
  every declared dependency grepped in its own crate (`rg "\bname(::|\b)"`).
- Bridge: all 126 `extern "C" fn` symbols in `bridge/src` grepped in `apple/**/*.swift`.
- Swift: type names grepped across `Shared`, `Desk`, `Touch`, `RobotTests`.
- Git: `git ls-files` sizes, `git log --oneline -300`, `git status`.

**Machine state found during the audit.** The data volume is full (130 MB free of 1.8 TB). Untracked
build output: `target/` is 403 GB, `/libffi.a` 269 MB (ignored local bridge output),
`electron/node_modules` 114 MB, ignored meshes in `docs/generative` (about 1.1 GB on disk) and
`docs/handkit` (about 820 MB on disk). `cargo clean` alone gives back about 400 GB. Nothing was
deleted; that is Quentin's call.

**Facts that are wrong in the docs today.**
- `README.md:517` says PCBCraft is MIT or Apache-2.0 upstream. `engines/pcbcraft/Cargo.toml` and
  its `LICENSE` say GPL-3.0-or-later.
- `README.md:154` names the submodule `tangency-labs/pcbcraft`; `.gitmodules` points to
  `soma-intelligence/pcbcraft` (branch `viaform`). `Desk/DeskRootView.swift:212` and
  `Shared/UI/AboutCredits.swift:35` link to two different PCBCraft URLs.
- `docs/specs/robot-protocol.md` says it is implemented by a Rust crate `robot/`, which does not
  exist (the robot link is Swift only, simulated).
- `report/` is a workspace member in the uncommitted `Cargo.toml` but has no tracked file: a clean
  checkout of the committed tree plus that `Cargo.toml` would not build.
- CI (`.github/workflows/ci.yml`) tests the Rust workspace and Electron only. No Swift build, no
  self test, no Xcode scheme runs in CI. `release.yml` ships Electron only.

## 1. Summary table

Verdicts: KEEP, REMOVE, MERGE (into X), DEFER (owner decision). LOC = tracked lines of `.rs`
(Rust) or `.swift` (Swift) unless said otherwise.

### 1.1 Rust crates and engines

| Unit | What it does | Used by | Domain | Overlap | Cost | Verdict |
|---|---|---|---|---|---|---|
| `core` | Project file, flow jobs, asm (mate, mass, collide, export), link board to 3D, generative glue, PCBCraft migration, stress | bridge (10 files), bom, make, node, handkit-cad | all | none | 11.0k, GPL | KEEP |
| `core::migrate` + feature `pcbcraft-migration` | One-way `board.pcbcraft` to `board.vfpcb` | `core/src/project.rs`; only one v1 file exists (`samples/drone.viaform`, untracked) | electronics | none | 349 LOC + GPL submodule | REMOVE after Q1 |
| `bridge` | C ABI for Swift (sc_*, pcb_*, vf_*) | Swift: 121 of 126 symbols called | all | none | 3.9k | KEEP (drop `viaform-pro` dep after merges) |
| `node` | N-API binding for Electron | electron only; CI excludes it | none (Electron) | duplicates bridge | 204 LOC + napi | REMOVE |
| `generative` | Voxel topology optimisation, FEM, multigrid, modal, thermal, stress, iso mesh with Taubin | core, make, mujoco tests, handkit | generative + FEA | holds the FEA that track B moves to `fea/` | 23.7k | KEEP |
| `sim` | Drone 6-DOF plant, 7 weathers, PID/INDI, mapping, race, RL-style training | bridge `vf_sim_*`, `vf_train_*`; Swift `Shared/Sim/SimulationView` | physics (drone) | own physics next to `phys` | 5.4k | DEFER (Q2) |
| `library` | Supplier and KiCad part libraries (HTTP, signed APIs) | bridge, bom | electronics | none | 1.9k | KEEP |
| `bom` | Priced BOM from board and design | bridge, make | electronics/make | none | 2.5k | KEEP |
| `fluid` | LBM D3Q19 flow plus D3Q7 temperature | nobody (no crate, no bridge, no Swift) | fluid | none | 3.5k | KEEP (owner lists fluid; HandKit cap is 26 W mean, 77 W burst, air cooled). Wire it in track B9 or later |
| `kin` | Kinematics, IK, drag | bridge, core asm, phys, mujoco, handkit-sim | kinematics | none | 3.9k, MIT/Apache | KEEP |
| `phys` | Rigid multibody dynamics, convex contact | bridge, mujoco, handkit-sim, generative tests | physics | MuJoCo is a second engine for the same ops | 6.4k, MIT/Apache | KEEP |
| `mujoco` | MJCF export plus MuJoCo C backend behind feature `mujoco` | bridge (`"engine": "mujoco"`), handkit-sim, CI job `mujoco` | physics | duplicates `phys` facade | 2.3k + C lib + CI job | DEFER (Q3) |
| `pcb` | In-house PCB engine: schematic, ERC, DRC, grid A* router, zones, Gerber, Excellon, KiCad, multilayer stackup (uncommitted) | bridge, core, bom, make, handkit-pcb | electronics | `router/` (second router), `ecadpro/` (second stackup) | 6.9k, MIT/Apache | KEEP |
| `drawing` | ISO/ANSI sheets, views, sections, dimensions, ISO 286 fits, PDF, DXF | bridge, make, report | CAD | GD&T in `gdt/` | 8.8k | KEEP |
| `make` | Fabrication bundle: STEP, 3MF, Gerber, BOM, PDFs, verify | bridge | fabrication | assembly guide PDF overlaps `report/` | 4.1k | KEEP |
| `report` (untracked) | HandKit dossier renderer (37 boards, VF-4) | nobody in tree; used by hand by another session | project output | `make` guide PDF, `drawing` PDF | not committed | MERGE into `make` once VF-4 freezes (Q8) |
| `measure` | Measurement record `viaform.measure/1` | testlab, inspect, scancad, probe, gdt, pro | real-to-virtual | none | 4.1k | DEFER (Q4) |
| `learn` | Generation store, judges, export to shared model (P-D9) | pro, smooth, surrogate | generative learning | judges could live in generative | 2.2k | REMOVE (after smooth merge drops the dep) |
| `history` | Content-addressed snapshots, branches, merge in the project | pro only (Versions screen) | project | git already versions `.viaform` | 2.1k | DEFER (Q5) |
| `testlab` | Tap-test modal identification, sim calibration | pro only | real-to-virtual | none | 6.5k | DEFER (Q4) |
| `inspect` | Compare a made part to CAD, machine compensation | pro only | real-to-virtual | none | 7.5k | DEFER (Q4, default REMOVE) |
| `scancad` | `.vfscan` packages, scan commands | pro only | real-to-virtual | ViaScan Swift does the capture | 6.3k | DEFER (Q4, default REMOVE) |
| `probe` | Sensor kit BLE protocol (CBOR, HMAC) | pro only | real-to-virtual | `hardware/sensor-kit` firmware | 5.4k | DEFER (Q4, default REMOVE) |
| `smooth` | Taubin smoothing and SDF surface of generative results | pro only | generative | `generative/src/solid/iso.rs` already does Taubin | 3.0k | MERGE into `generative` |
| `ecadpro` | Stackup, impedance, diff pairs, length tuning | pro, router, system | electronics | `pcb` has its own stackup (`pcb/src/model.rs`, `pcb/LAYERS.md`) | 5.9k | MERGE into `pcb` |
| `router` | Interactive push-and-shove router with its own board model | pro only (VF-31, not wired) | electronics | `pcb/src/router.rs` autorouter, separate board model | 4.8k | MERGE into `pcb` |
| `system` | Multi-board netlist, rigid-flex, assembly variants | pro only | electronics | none, and HandKit needs it (3 boards, 12 units) | 3.4k | MERGE into `pcb` |
| `spice` | Clean-room SPICE | pro only (Pro Lab SpiceScreen) | electronics | none | 6.1k | KEEP crate; MERGE its UI into the schematic workspace |
| `sipi` | Signal and power integrity | pro only | electronics | none | 4.8k | DEFER (Q6, default REMOVE) |
| `gdt` | GD&T frames, tolerance chains | pro only | CAD | `drawing` ISO 286 fits | 4.6k | MERGE into `drawing` |
| `cam` | 2.5 and 3 axis toolpaths, machining sim | pro only | fabrication | none | 5.7k | DEFER (Q7) |
| `durability` | Fatigue, nonlinear reference solver, multibody motion studies | pro only (FatigueScreen: a pendulum) | FEA | track B `fea/`, `core::asm` motion study, `phys` | 5.6k | MERGE into `fea/` (track B-D1); drop its motion study |
| `surrogate` | Learned sub-second field predictor | pro only | generative | track B GPU preview gives interactivity | 3.3k | REMOVE |
| `pro` | Dispatcher of 157 pro commands for `vf_pro_run` | bridge `vf_pro_run`, `vf_pro_schemas`; Swift Pro Lab | none itself | each domain bridge module | 2.4k | REMOVE after merges |
| `handkit/cad`, `sim`, `fw-core`, `pcb`, `fw-pico` | The HandKit project itself (parts, sim, firmware, boards) | handkit only; other sessions active | project content, not tool | none | 28.0k, GPL | DEFER (Q9) |
| `engines/solidcraft` | CAD kernel, 568 commands, MCP crate for track C | core, bridge, drawing, make, library | CAD + agent | none | submodule 760 MB, MIT/Apache | KEEP |
| `engines/pcbcraft` | Old PCB engine, now read only by migration | `core` optional deps, `scripts/engine-sync.sh`, CI engine-sync | electronics (legacy) | replaced by `pcb` | submodule, GPL-3.0 | REMOVE after Q1 |

### 1.2 Non-Rust units

| Unit | What it does | Used by | Verdict |
|---|---|---|---|
| `electron/` | Windows/Linux TypeScript app (D-1 maintenance) | CI test + UI test, `release.yml`, `engine-sync.yml` npm bump, `npm run sample:drone` | REMOVE (Q10 for the VF-8 merge with main) |
| `cloud/` | Go service: accounts, teams, history sync, learning intake (F4, VF-26) | nothing in the apps | REMOVE (out of scope in parent spec) |
| `hardware/sensor-kit` | ESP32 sensor kit firmware (K1) | `probe` | DEFER (Q4, default REMOVE) |
| `apple/Packages/ViaScan` | Scan capture and processing (F5) | only `Shared/Pro/Real/RealLidarCapture.swift` | DEFER (Q4, default REMOVE) |
| `apple/Shared/Pro/**` (Pro Lab, 32 files, about 8.5k LOC) | Separate window (Mac) or full-screen sheet (iPad) of JSON-ish forms over `vf_pro_run` | `Shared/ViaFormApp.swift:37`, `Touch/TouchChrome.swift:214` | REMOVE as a surface; rebuild kept capabilities in their workspace |
| `apple/Shared/Generate/Stress*` (untracked) | FEA on user parts UI (VF-3) | not wired yet | KEEP (track B8 UI) |
| `apple/Shared/Robot`, `Desk/RobotStage`, `Touch/TouchRobotStage`, `SafetyBar`, target `ViaFormRobotTests` | Robot link and safety gate, simulated link only | ProjectWindow, Touch root, Assemble inspector | DEFER (Q11) |
| `apple/Shared/Sim` drone views (`SimulationView`, `SimModel`, `SimScene`, `SimEngine`), `Touch/TouchSampleDrone`, `TouchSimulation` | Drone flight sim UI | Desk and Touch roots | DEFER (Q2) |
| `apple/Shared/Sim` arm views, `Assemble/AssembleHand`, sample `arm.viaform` | Arm sample, motion study, loads to Generate | self tests (Assemble 31/31) | KEEP (test fixture) |
| `Touch/TouchAppIconSection.swift` + `AppIcon-Graphite` + `Shared/Resources/AppIconPreviews.xcassets` | Alternate app icon picker | `TouchSheets.swift` | REMOVE |
| `Desk/SolidWorksExtras.swift` | Off-by-default SolidWorks behaviours | 5 Desk files | KEEP (owner rule) |
| `Shared/UI/AboutCredits.swift` | Credits | About panel | KEEP, edit PCBCraft line on removal |
| Target `ViaFormThemeTests` | Contrast tests on tokens | scheme of its own | KEEP |
| Every other Swift folder (`Assemble`, `Bom`, `Drawing`, `Engine`, `Flow`, `Generate`, `Library`, `Make`, `Model`, `Render`, `RenderStage`, `UI`, Desk, Touch) | The product surface for tracks A, B, C | wired | KEEP |
| Launch flags (31 in Swift) | Self tests and screenshot hooks | 8 undocumented: `--samples`, `--touch-tap-center`, `--touch-sketch-line`, `--touch-items`, `--touch-history`, `--panels-selftest`, `--landscape-render`, `--browser`, `--no-intro`, `--open-about`, `--sim-realism` | MERGE into one documented list (one enum); drop any no script uses |
| `scripts/build-bridge.sh`, `bundle-source-data.sh`, `lint-ui-tokens.*` | Build and lint | Xcode phases, CI | KEEP |
| `scripts/engine-sync.sh` | Moves both submodules to upstream | CI engine-sync | KEEP, drop the `pcbcraft` loop entry |
| `scripts/icons/raw`, `app`, `*.py` | Tool icon sources and build | `build.py` writes `apple/Resources/ToolIcons` | KEEP |
| `scripts/icons/candidates`, `raw-A`, `out-A`, `directions` (about 64 MB, about 160 files) | Icon explorations | `candidates.py`, `sheets.py`, `build.py --direction A` only | REMOVE |
| `docs/design-proposals/` (384 files, 220 MB) | Five UI directions, v2 concepts, a whole SwiftUI mock package | none in code; decision taken (Fusion/Shapr3D identical) | REMOVE |
| `docs/specs/screens/` (94 files, 87 MB), `docs/specs/visuals/` (51 files, 57 MB, half are `.try1` retakes) | Audit and spec screenshots | spec markdown links | REMOVE `.try1` now; rest DEFER to after track A hand checks |
| `docs/electron-*.png` (4) | Electron screenshots | README | REMOVE with Electron |
| `docs/sim-*.png`, `docs/sim-video.mp4` (12.8 MB) | Drone sim media | README | DEFER (Q2) |
| `docs/ui-reference.md` (2026-11-01) | Old UI reference | superseded by `docs/research/cad-ui/` | REMOVE |
| `docs/specs/P0-VERIFICATION.md` | One-off check of P0 fixes, done | none | REMOVE |
| `docs/specs/2026-11-27-viaform-pro-roadmap.md`, `docs/research/real-virtual/` | Pro roadmap | BOARD cards VF-21 to VF-35 | DEFER (Q0): mark superseded or keep |
| `docs/specs/robot-protocol.md` | Robot protocol naming a missing crate | none | DEFER with Q11, fix the crate claim |
| `docs/superpowers/plans/*` (A1 to A5) | Track A plans | sessions in progress | KEEP until track A closes |
| `docs/generative/hand/archive/` | Archived hand studies | none | REMOVE |
| `docs/handkit/sim/*.xml` (10.5 MB), `docs/handkit/pcb/link-geometry.json` (5 MB), `docs/handkit/sim/cad_model/check_home*.png` | Generated by handkit crates | none | REMOVE and ignore (rebuildable) once handkit freezes |
| `docs/guides/` GEO pages (`open-source-*-alternative`, `viaform-vs-kicad`, `pcb-design-on-ipad`), `llms.txt`, `CITATION.cff` | Public SEO for the open source repo | none in code | DEFER (Q12) |
| `.github/workflows/ci.yml` | Rust tests, Electron build and UI test, MuJoCo | push | KEEP, remove Electron steps, add an Xcode build and `--selftest` job |
| `.github/workflows/release.yml` | Electron release | tags | REMOVE with Electron (or rewrite for the Mac app) |
| `.github/workflows/engine-sync.yml` | Daily submodule bump, npm version | cron | KEEP, drop npm and PCBCraft |

## 2. REMOVE list, safest first

Each step is independent unless it says "after". Commit each step alone with its board card ID; do
not mix with the files other sessions are editing (Stress*, report, pcb multilayer, handkit render).

1. **Unused Cargo dependencies.** No code change.
   - `handkit/cad/Cargo.toml`: drop `viaform-generative` and `viaform-core` (no `use` in
     `handkit/cad/src`). This also takes `core`, SolidCraft and PCBCraft out of that crate's build.
   - `mujoco/Cargo.toml`: drop `serde` (only `serde_json` is used).
   - `handkit/pcb/Cargo.toml`: drop `serde`.
   - `probe/Cargo.toml`: drop `serde_json` (moot if step 14 removes `probe`).
   - Then `cargo build --workspace` and update `Cargo.lock`.
2. **Dead bridge symbols** (no Swift caller, no Electron caller): `vf_drawing_commands`
   (`bridge/src/drawing.rs`), `vf_generate_loads_from_record` (`bridge/src/generate.rs`),
   `sc_scene_background` (`bridge/src/lib.rs`), `pcb_commands` (`bridge/src/pcb.rs`),
   `vf_phys_set_controls` (`bridge/src/phys.rs`). Remove each with its line in
   `bridge/include/*.h`. Check first that no Rust test in `bridge/tests` calls them and that track C
   does not plan `sc_scene_background` or `pcb_commands` for command listing (track C uses
   `sc_commands`).
3. **Stale docs.** Delete `docs/ui-reference.md`, `docs/specs/P0-VERIFICATION.md`,
   `docs/generative/hand/archive/`, `docs/specs/visuals/*.try1.png`. Fix the links in
   `README.md`, `docs/specs/README.md`, `docs/specs/UI-UX-AUDIT.md`. Fix the three wrong facts in
   section 0 (PCBCraft licence in README:517, submodule URL in README:154, one PCBCraft URL).
4. **Design explorations.** Delete `docs/design-proposals/` (220 MB, includes a SwiftUI package
   under `v2/liquid-studio/swiftui/` that nothing builds). Update the mentions in
   `docs/specs/VIAFORM-SPEC.md`, `FRONTEND-SPEC.md`, `LICENSING.md`, `docs/research/cad-ui/*.md`,
   `llms.txt` to say "removed 2026-11, see git history".
5. **Icon explorations.** Delete `scripts/icons/candidates/`, `raw-A/`, `out-A/`, `directions/`
   and `candidates.py`, `sheets.py`; remove the `--direction A` path from `build.py`. Keep `raw/`,
   `app/`, `build.py`, `gen.py`, `app_masters.py`, `full.py`, `preview.py`.
6. **Alternate app icon.** Delete `apple/Touch/TouchAppIconSection.swift`, the
   `AppIcon-Graphite.appiconset`, `apple/Shared/Resources/AppIconPreviews.xcassets`; remove its use
   in `Touch/TouchSheets.swift` and `ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES` in
   `apple/project.yml`; regenerate `project.pbxproj` (xcodegen) with one writer.
7. **Local build output (no git change).** With Quentin's go: `cargo clean` (403 GB),
   `rm /libffi.a` (269 MB, ignored), `rm -rf electron/node_modules electron/out` if step 9 runs.
   The disk is full now; every build and self test of every session depends on this.
8. **`cloud/`** (63 files, 8.3k Go). Delete the folder. Change: README (cloud section), BOARD VF-26
   note, `learn` export code that targets the cloud intake (gone anyway in step 12),
   `docs/specs/2026-11-27-viaform-pro-roadmap.md` F4. Nothing in Rust or Swift imports it.
9. **Electron and `node`.** Delete `electron/`, `node/`, `docs/electron-*.png`.
   - `Cargo.toml`: drop `node` from `members`.
   - `.github/workflows/ci.yml`: drop the two `working-directory: electron` steps and the
     `--exclude viaform-node` flag; `release.yml`: delete or rewrite for a signed Mac app;
     `engine-sync.yml`: drop `npm version patch`.
   - `.gitignore`: drop `electron/*` and the `/samples/` rule (generated by `npm run sample:drone`).
   - README platform section, `AGENTS.md`, `llms.txt`; BOARD VF-7 (signed updates were for the
     Electron release), VF-8 (merge with main's Electron branch), VF-15 (Electron icon).
   - After Q10.
10. **Pro Lab surface** (after the merges in section 3, so no kept capability loses its only UI).
    Delete `apple/Shared/Pro/` (ProLabView, ProTool, ProEngine, ProConsole, Real, Generative,
    Mechanical, Electronics, Project). Remove `ProLabView()` from `Shared/ViaFormApp.swift:37`
    (Mac window scene) and the `fullScreenCover` plus `showProLab` from
    `Touch/TouchChrome.swift:214`. Remove the microphone, camera and Bluetooth usage strings from
    `apple/project.yml` unless Q4 keeps testlab or scan. Regenerate `project.pbxproj`. Duplicates
    this removes:
    - `Pro/Electronics/RoutingScreen` vs the autoroute dialog in `Desk/DeskPCBDialogs.swift` and
      `Touch/TouchPCBTools.swift`;
    - `Pro/Mechanical/FatigueScreen` (pendulum motion study) vs `Shared/Generate/Stress*` and
      `Shared/Assemble/MotionStudyPanel.swift`;
    - `Pro/Electronics/StackupScreen` vs the board layer stack (`pcb/LAYERS.md`, VF-1);
    - `Pro/Project/ConsoleScreen` vs `Desk/CommandPalette.swift`;
    - `Pro/Generative/*` (smoothing, surrogate, learning) vs `Shared/Generate`.
11. **`pro` crate** (after 10). Delete `pro/`; drop it from `members`, from `bridge/Cargo.toml`,
    delete `bridge/src/pro.rs` and its header, drop `vf_pro_*` from the bridge symbol test.
12. **`surrogate` and `learn`** (after 11 and the `smooth` merge). Delete both; drop from
    `members`. `smooth/src/judges.rs` and `smooth/src/lib.rs:31` use `viaform_learn`; the merge
    into `generative` keeps only the smoothing settings type, not the store.
13. **PCBCraft** (after Q1). Convert `samples/drone.viaform` once to version 2 and commit it under
    `apple/Resources/Samples/` (or accept its loss), then:
    - delete `core/src/migrate.rs`, feature `pcbcraft-migration` and the `pcbcraft-engine`,
      `pcbcraft-io` deps in `core/Cargo.toml`, the migration branch in `core/src/project.rs`;
    - root `Cargo.toml`: drop `pcbcraft-engine` and `pcbcraft-io` from `[workspace.dependencies]`;
    - `git submodule deinit engines/pcbcraft`, `git rm engines/pcbcraft`, entry in `.gitmodules`;
    - `scripts/engine-sync.sh` loop, `.github/workflows/engine-sync.yml` comment;
    - Swift: the failed-migration banner and Try Again path (`Bom/BomModel.swift:185`,
      `bridge/src/pcb.rs:18`, the A1 Task 7 case in `Flow/ProjectSelfTest.swift:61-74`), the
      credits in `UI/AboutCredits.swift:35` and `Desk/DeskRootView.swift:212`;
    - docs: README lines 9, 62, 93, 154, 430, 512, 517; `IMPROVEMENTS.md` A-D1 and open item 6;
      `pcb/PARITY.md` drone migration section.
    This is also the condition for any later relicence (VF-9).
14. **Real-to-virtual, if Q4 says no** (default for all but `measure` and `testlab`): delete
    `inspect/`, `scancad/`, `probe/`, `hardware/sensor-kit/`, `apple/Packages/ViaScan/`,
    `docs/research/real-virtual/3-*.md` and `4-*.md`; drop from `members`; drop the `ViaScan`
    package and the `ScanCore`/`ScanCapture` dependencies from both targets in `project.yml`.
15. **`sipi`, if Q6 says no.** Delete `sipi/`, drop from `members`.

## 3. MERGE list

| From | Into | Why | What moves |
|---|---|---|---|
| `smooth` | `generative` (`solid/iso.rs` already has Taubin) | One mesh cleanup path for generative output | Taubin variant with frozen vertices, SDF surface; drop `learn` judges |
| `ecadpro` | `pcb` | Two stackup models today (`pcb/src/model.rs` vs `ecadpro/src/stackup.rs`) | stackup, impedance, diff pair rules, length groups as `pcb` rules and checks |
| `router` | `pcb` | Two routers and two board models (`pcb/src/router.rs` grid A*, `router/src/model.rs`) | walkaround, shove, pair routing on `pcb`'s model; one routing job in `core::flow` |
| `system` | `pcb` (module `system`) | HandKit has 3 boards and 12 units: multi-board netlist and wire list are needed | multiboard, flex, variants on `pcb::Project` |
| `gdt` | `drawing` | Tolerances belong on the drawing beside ISO 286 fits | feature control frames, datum, chain stack |
| `durability` | `fea/` (track B-D1 extraction from `generative`) | One FEA crate | fatigue (S-N, rainflow), nonlinear reference; drop its motion study (core asm and phys own motion) |
| `spice` UI | schematic workspace (Mac ribbon, iPad column) | SPICE is a stated domain; today its only door is the Pro Lab form | `spice.*` through a `bridge/src/spice.rs` module; analysis panel next to the schematic |
| `report` | `make` | One PDF writer for fabrication and project dossiers | after VF-4 freezes the hand; keep `tiny-skia`/`ttf-parser` only if `make` needs them |
| Launch flags | one `LaunchFlags` enum, documented in `docs/guides/build-from-source.md` | 31 flags spread over 12 files, 11 undocumented | names only, behaviour unchanged |
| `docs/specs` set | one current spec (parent plus tracks) | `VIAFORM-SPEC`, `FRONTEND-SPEC`, `RUST-ENGINES` (2026-11-07) predate the track specs | mark the 11-07 specs historical in `docs/specs/README.md` |

## 4. DEFER-DECISION list

| # | Unit | Question for Quentin | Recommended default |
|---|---|---|---|
| Q0 | pro roadmap (P-D1 to P-D10) | Is ViaForm now only your work tool, so the pro roadmap (cloud, shared model, tiers 2 and 3) is retired? | Yes: retire it, keep only what HandKit and Soma devices need |
| Q1 | `engines/pcbcraft` | `samples/drone.viaform` is the only old file found; it migrates 9 of 12 parts (U1, U2, U3 and 108 tracks lost). Accept that loss, or recreate U1 to U3 in the `viaform-pcb` library first? Any other `board.pcbcraft` project elsewhere? | Recreate the 3 parts, migrate once, remove PCBCraft |
| Q2 | `sim` drone crate, drone Swift views, sim media | Is the drone still one of your projects? If yes, do you need weather, race and training, or only flight of your frame? | Keep flight and controller, remove race, weather and training; or remove all if the drone is dropped |
| Q3 | `mujoco` | Keep MuJoCo as a second engine to cross-check HandKit grasp sims (C library and a CI job), or rely on `phys` only? | Keep while the catch rate is tuned (46 % vs 90 % target), revisit after |
| Q4 | `measure`, `testlab`, `inspect`, `scancad`, `probe`, ViaScan, `hardware/sensor-kit` | Which real-to-virtual loops will you actually run on HandKit: tap test to calibrate FEA, scan to CAD, part inspection, sensor kit? | Keep `measure` + `testlab` (mic only, cheap); remove the other four |
| Q5 | `history` | Do you want versions and branches inside the `.viaform`, or is git on your project folder enough? | Git is enough: remove `history` |
| Q6 | `sipi` | Any HandKit or Soma board with fast edges (above 100 MHz, DDR, MIPI) or a PDN you want simulated? | No: remove |
| Q7 | `cam` | Will you machine parts yourself (CNC), or only print and order? | Order only: remove |
| Q8 | `report` (untracked) | Commit `report/` as is for VF-4, then merge into `make`? | Yes, merge after the hand is frozen |
| Q9 | `handkit/*` crates and `docs/handkit` | Move the HandKit project (28k LOC, firmware, boards, sims) to its own repo, so ViaForm holds only the tool and test fixtures? | Move after the hand is frozen; keep `hand.viaform` as fixture |
| Q10 | `electron/`, `node/` | OK to drop Electron for good, and to settle VF-8 by not merging main's Electron branch? | Yes |
| Q11 | Robot link, `ViaFormRobotTests`, `robot-protocol.md` | Will ViaForm drive the real HandKit (RS-485 bus) from the app soon? | Keep the safety gate, wire it to HandKit when fw is ready; fix the spec's `robot/` claim |
| Q12 | GEO guides, `llms.txt`, `CITATION.cff` | Stays the repo public open source with SEO pages, or private tool? | Keep while public |

## 5. Counts

- Units judged: 71 (40 Rust crates and engines incl. the migration module and 5 HandKit crates
  counted one by one, 31 non-Rust units).
- About KEEP 31, REMOVE 19, MERGE 10, DEFER 15 (approximate: some units carry a merge for their UI and a keep for their
  crate; the HandKit crates count as one DEFER).
- If every REMOVE and MERGE lands with the recommended defaults: about 40,000 lines of Rust (plus about 20,000 moved by merges),
  8,500 of Swift (Pro Lab) plus 8,900 (ViaScan), 8,300 of Go and 16,000 of TypeScript leave the
  tree; about 17 workspace members (plus 4 HandKit crates until Q9) instead of 37; about 300 MB less in git; no GPL dependency left
  outside the HandKit project crates and the workspace licence itself.
