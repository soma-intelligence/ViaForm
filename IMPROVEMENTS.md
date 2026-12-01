# Improvements

State on 2026-11-27, after track A (full chain from idea to fabrication, spec
`docs/specs/2026-11-27-track-a-full-chain.md`, parent `docs/specs/2026-11-27-sota-redesign.md`).
What is done is listed once so nobody plans it again; what remains points to track A's open
items, track B (`docs/specs/2026-11-27-track-b-cad-core.md`) or track C
(`docs/specs/2026-11-27-track-c-agent.md`). Board card IDs (`VF-n`) are in `BOARD.md`.

## Decisions of track A

| # | Decision |
|---|---|
| A-D1 | The in-house crate `pcb/` (`viaform-pcb`) replaces PCBCraft in the core and the bridge. One PCB engine. PCBCraft stayed only in the one-way migration of old `board.pcbcraft` entries, then left entirely on 2026-11-27 (submodule, `core::migrate`, feature `pcbcraft-migration`); a format 1 file is now refused with a clear error. |
| A-D2 | Joints live in the design, made with the Joint dialog (Fusion on the Mac, Shapr3D on the iPad) over SolidCraft's `joint.*` commands. The physical `assembly.json` is derived from them by `mate_cad`. |
| A-D3 | Full drawings: views, sections, details, associative dimensions, parts list, title block, PDF and DXF export. |
| A-D4 | No fabrication format beyond Gerber, Excellon drill, pick and place and KiCad in track A. ODB++ is dropped: Siemens' public terms do not clearly allow an open source writer. IPC-2581 is deferred: the standard text is paid, implementing it is allowed in practice. Details in `pcb/CLEANROOM.md`. |

## Done in track A

- **A1, PCB engine.** Core, bridge and BOM run on `viaform-pcb`. `.viaform` format version 2
  stores `board.vfpcb`; version 1 files migrated on open until PCBCraft left on 2026-11-27; they
  are now refused with a clear error. Send to 3D builds the real outline,
  merged copper per side, holes at their true size and front and back part boxes from
  `link.geometry`. Silkscreen with a built-in stroke font. Autoroute as a `core::flow` job with
  progress, cancel and a stale-plan check. Mac ribbon and iPad tools for outline, cutouts,
  zones, design rules, net classes, part values, autoroute and fabrication exports.
- **A2, Assemble on the user's parts.** Mate any user design from its joints, analyses at the
  home pose inside a checkpoint, stable joint ids across renames, undo and redo mate again,
  close and new reset the assembly. Mac Joint dialog and ASSEMBLE menu as in Fusion, iPad
  Assemble in Shapr3D's grammar. Mass and interference checks on a worker with Stop. The arm
  and HandKit hand are ordinary sample projects.
- **A3, Render.** Metal path tracer and CPU preview installed per session, render queue with
  progress and Command-period, results kept in `Name.viaform-data/renders` with an index,
  compare, pin, discard, PNG and EXR export, library materials. Mac Render workspace as in
  Fusion, iPad Visualization as in Shapr3D.
- **A4, Drawings.** `drawing/` crate (`viaform-drawing/1`): ISO and ANSI sheets with ISO 5457
  border and title block, base, projected and isometric views, hidden lines, sections, details,
  cosmetic threads, associative dimensions with ISO 286 fits, hole callouts, parts list and
  balloons, orphans listed in Review, background update with Stop, deterministic PDF and DXF.
  Mac and iPad Drawing workspaces.
- **A5, Make bundle.** `make/` crate: STEP per part, 3MF per printed part laid on its print
  face with hints inside, board Gerber, drill, pick and place and KiCad, priced `bom.csv`,
  drawings as PDF and DXF, assembly guide PDF in joint order with exploded steps and the pinned
  render as cover, manifest of hashed files, optional deterministic zip, and `verify` that
  rebuilds from the project inside the bundle to the same hashes. Checks (printability, DRC,
  ERC, unrouted, BOM coverage, revisions) block only on errors; every warning carries a fix.
  "Nothing is ordered automatically" stays visible. Mac Make workspace as in Fusion's
  Manufacture, iPad Make stage in Shapr3D's grammar. HandKit and drone flight controller
  bundles rebuild to the same hashes (`make/tests/samples.rs`, run with `--ignored`).

## Track A, still open

1. **External PCB gates.** `pcb/scripts/parity-gates.sh` runs gerbv, tracespace and
   `kicad-cli pcb drc`, and `make/tests/samples.rs` runs gerbv and `kicad-cli` on the drone
   bundle, but none of these tools is installed on this Mac, so every gate reports
   SKIP. The track's end criterion (Gerber opened without error in a public viewer) is not met
   until Quentin installs them and the gates pass (`pcb/PARITY.md`).
2. **4K render time.** 3840 x 2160 at 512 samples took 295 s against the 180 s target, measured
   on an M5 Max under heavy load (load average 180 to 260). Idle rerun and the M3 Pro run named
   by the criterion are open (`docs/render-acceptance.md`, VF-10). iPad renders on the simulator
   fall back to the CPU preview; no device run yet.
3. **Make screenshots.** Taken on 2026-11-27 (`docs/screenshots/make-mac.png`,
   `docs/screenshots/make-ipad.png`) once the apps stopped reading the checkout: the repository
   files they need ship in the bundle (`scripts/bundle-source-data.sh`), so the Desktop folder
   prompt is gone and the full iPad self test runs to ALL PASS.
4. **Hand checks.** The spec's section 7 asks Quentin to redo HandKit and the drone flight
   controller in the app on the Mac and the iPad by hand. Only the self tests ran; no
   hand-driven click checks were made.
5. **French strings.** The Make workspace and stage strings have no French translation yet.
6. **Drone board is partial.** `samples/drone.viaform` was migrated once to format 2 before
   PCBCraft left (2026-11-27) and kept 9 of its 12 parts. U1, U2 and U3 were PCBCraft library
   parts with no `viaform-pcb` counterpart, so they, their nets and the 108 track segments are
   gone; place and route them again in the app.
7. **IPC-2581 writer** (A-D4), when Quentin reopens it: `pcb/src/ipc2581.rs`, revision C,
   checked in a public viewer.
8. **PCB engine limits** carried into later work (`pcb/PARITY.md`, Known gaps): `route.auto`
   uses one track width for all nets, zone minimum width by area only, no hatch fill, one root
   sheet (no buses or hierarchy), no `.kicad_sch` import or export. The push and shove router
   (`router/`, VF-31) and the four-layer work (VF-1) are separate and not wired into the app
   yet.

## Front end, outside the tracks

1. **Drag handles** (VF-11). Shapr3D-style arrows on the picked face and the extrude profile,
   dragged to set the distance; the preview path exists (`applyPreview`).
2. **Profile picking** (VF-12). Click sketch profiles to extrude only some (`profiles:`
   parameter); extrude takes all profiles of the last sketch today.
3. **Sketch dimensions on the canvas** (VF-13). Dimension text from `sketch.glyphs`, edited in
   place, points dragged with `sketch.drag`. Automatic constraints and under-constrained
   geometry search are track B2.
4. **Background scene build** (VF-14). `sc_scene_build` runs on the main thread; move it to a
   worker and double-buffer for big STEP imports.
5. **Documents** (VF-18). `DocumentGroup` on iOS and macOS (Files, iCloud, recent files,
   autosave through `doc.recovery_*`), several windows on the Mac.
6. **Native dialogs for more commands.** Hole, pattern, mirror, sweep, loft and sheet metal
   still use generated forms; joints got their own dialog in A2, sheet metal is track B3.
7. **XCFramework and Swift package** for the bridge (VF-20), so the Soma iOS app or Matex can
   embed the CAD view.
8. **App icon** for Mac and iPad (VF-15; the Electron app was removed on 2026-11-27).
9. **GPU picking** (VF-17). Face and edge ids rendered to an offscreen target instead of the CPU
   ray cast, for large meshes.
10. **Section view** through the scene's `clip` field, exported by the engine and not drawn yet.

## Track B (CAD core and differentiators)

Selection by persistent names (B1), automatic constraints (B2), sheet metal (B3),
configurations (B4), zebra, draft, curvature and continuity analysis drawn in Metal (B5), Apple Pencil Pro squeeze, barrel roll and hover (B6, VF-19), board
and enclosure co-design with enclosure limits as DRC rules (B7), FEA on user parts with a Metal
preview (B8), thermal optimisation in Generate (B9).

## Track C (agent)

`agent/` crate with per-step command selection, a thin code layer compiled to commands, a
self-check loop with measurements and view renders, ghost preview through `applyPreview`,
grouped undo, an MCP server over the open project, and the start window field.

## Core (upstream, as pull requests to SolidCraft)

1. **An official C ABI crate.** The bridge needs `unsafe`, which upstream forbids outside an
   allowlist; `crates/ffi` with that entry would let every native front end share it.
2. **A scene diff.** The scene is rebuilt whole on each change; a revision per body would let
   front ends upload only what changed.
3. **iOS in CI.** The core builds for `aarch64-apple-ios` without changes; a CI job would keep
   it that way.

Upstream rules for any PR: clean room only, no GPL code read or copied, everything is a command
with schemas, `cargo xtask ci` before each commit (`engines/solidcraft/AGENTS.md`).
