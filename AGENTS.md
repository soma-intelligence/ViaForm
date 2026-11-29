# AGENTS.md

Notes for coding agents and contributors working in this repository.

## What this repo is

ViaForm: 3D CAD and PCB design in one app. A Rust backend and native Swift apps for Mac, iPad
and iPhone (SwiftUI in `apple/`), which call one Rust core (`core/`, crate `viaform-core`)
through a C ABI bridge (`bridge/`, crate `viaform-ffi`). The Electron app (`electron/`) and its
N-API addon (`node/`) were removed on 2026-11-27. The
engine is a git submodule in `engines/solidcraft`; the PCB engine is `pcb/` (`viaform-pcb`) in
this repo. PCBCraft (`engines/pcbcraft`) was removed on 2026-11-27.

## Setup

```bash
git submodule update --init --recursive
```

Nothing builds without the submodules: the root `Cargo.toml` depends on crates and vendored
patches inside them.

## Build and test

| Task | Command |
|---|---|
| Core tests | `cargo test --release -p viaform-core` |
| Workspace tests | `cargo test --release --workspace` |
| Apple bridge | `scripts/build-bridge.sh` (needs Rust targets `aarch64-apple-darwin`, `aarch64-apple-ios`, `aarch64-apple-ios-sim`) |
| Xcode project | `cd apple && xcodegen generate` (the `.xcodeproj` is generated from `apple/project.yml`) |
| Stale bridge check | `scripts/check-ffi-libs.sh`: `xcodebuild` links `target/<triple>/release/libviaform_ffi.a` and never rebuilds it, so rebuild it (`scripts/build-bridge.sh`, or `cargo build --release -p viaform-ffi --target <triple>`) before any app self test; the script fails when a library is older than the Rust sources |
| Apple self-test | launch the app with `--selftest`; `--compat-selftest` runs only the versions and compatibility checks |

CI (`.github/workflows/ci.yml`) runs `cargo test --release --workspace` on macOS (five
wall-clock tests skipped, listed in the workflow), builds the bridge, generates the Xcode
project and builds `ViaForm-macOS` and `ViaForm-iOS` (simulator) unsigned. Run the same, plus
the app's `--selftest`, before proposing a change.

## Layout

```
core/src/lib.rs      Workspace { cad, pcb }, PCB file commands
core/src/link.rs     board to 3D link (push, mount, linked_revision)
core/src/project.rs  .viaform zip (save, open, FORMAT_VERSION)
core/src/compat/     compat stage, record and engine ops (items, versions, edges); extractors in asm/compat.rs
compat/              viaform-compat: item model, contracts, comparators, firmware reader, graph queries (MIT OR Apache-2.0)
core/src/scene.rs    GPU-ready scene buffers
bridge/              C ABI for Swift; headers in bridge/include/viaform*.h
apple/Shared         engine wrappers, Metal renderer, models, shared UI
apple/Desk           macOS layout
apple/Touch          iPad and iPhone layout
scripts/             build-bridge.sh, engine-sync.sh
docs/                screenshots, research/cad-ui/, guides/
```

## Conventions

- Every user action is an engine command (id plus JSON params). Do not add geometry logic to
  the front ends; put anything that joins the two engines in `core/`.
- Keep the C headers (`bridge/include/viaform*.h`) in step with `bridge/src/lib.rs`. Every
  `char*` returned is freed with `sc_string_free`; every entry point catches panics.
- Bump `FORMAT_VERSION` in `core/src/project.rs` for any incompatible `.viaform` change; older
  apps must refuse newer files.
- UI layouts follow public descriptions of other CAD tools (`docs/research/cad-ui/`) but use
  SF Symbols and ViaForm's own names, colors and artwork. Never copy another product's icons,
  logos or assets.
- Docs and comments are plain English; no em dashes.

## Do not touch

- `engines/`: submodules. Changes go upstream as pull requests to SolidCraft
  (see `IMPROVEMENTS.md`); move them only with `scripts/engine-sync.sh`.
- `apple/ViaForm.xcodeproj`: generated; edit `apple/project.yml`.
- Release signing secrets.

## Licence

GPL-3.0-or-later. New code must be compatible with it.
