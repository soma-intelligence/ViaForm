# How is ViaForm built: the Rust core and the C ABI bridge

ViaForm is a Rust backend with native Swift apps for Mac, iPad and iPhone. One Rust core,
`viaform-core` (`core/`), holds a SolidCraft CAD session and a `viaform-pcb` PCB session side by
side and owns everything joining them: the board to 3D link, the assembly, the `.viaform` file
and the GPU-ready scene. One thin binding exposes it: `viaform-ffi` (`bridge/`, a C ABI static
library) for the SwiftUI apps. Front ends do every edit by sending command ids with JSON
parameters to the engines. (An N-API addon, `node/`, served the Electron app until both were
removed on 2026-11-27.)

## Diagram

```
 SwiftUI apps (apple/)
 Desk (macOS)  Touch (iPad, iPhone)
        |  Metal
        v
 bridge/  viaform-ffi
 staticlib, C headers bridge/include/viaform*.h
        |
        v
 core/  viaform-core
 Workspace { cad, pcb }, asm/, flow/, link.rs, project.rs, scene.rs
        |                                  |
 engines/solidcraft (git submodule)   pcb/ (viaform-pcb, in this repo)
 solidcraft-engine
```

## Cargo workspace

The root `Cargo.toml` is one workspace: `core`, `bridge`, `pcb` and the other engine crates
(`generative`, `sim`, `kin`, `phys`, `drawing`, `make`, `bom`, `library` and more), version
`0.2.0`, edition 2024, license `GPL-3.0-or-later`. The engines under `engines/` are excluded
(they are workspaces of their own) and pulled in by path.

## core/ (viaform-core)

| File | Role |
|---|---|
| `src/lib.rs` | `Workspace { cad: solidcraft_engine::Session, pcb: viaform_pcb::Session }`; `cad_execute`, `pcb_execute`, `pcb_revision`, `link_state` |
| `src/link.rs` | Board to 3D: `push` builds or rebuilds the board component, `mount` seats it on a face with a rigid group, `linked_revision` reads the tag |
| `src/project.rs` | The `.viaform` zip: `save`, `open`, `FORMAT_VERSION = 2` |
| `src/scene.rs` | Flattens SolidCraft's render scene to `f32` and `u32` buffers (positions, normals, indices, per-triangle B-rep face ids, edge polylines) for Metal |
| `src/asm/`, `src/flow/` | Assembly (mates, mass, interference, export) and the stage flow jobs |

## bridge/ (viaform-ffi, for Swift)

A `staticlib` with the headers in `bridge/include/` (`viaform.h` and one per module) and a
Clang module map, built by `scripts/build-bridge.sh` for `aarch64-apple-darwin`,
`aarch64-apple-ios` and `aarch64-apple-ios-sim`. Prefixes: `sc_*` for CAD and the scene,
`pcb_*` for the PCB session, `vf_link_*` for the board to 3D link, `vf_*` for the other modules
(assembly, flow, generate, drawing, make, BOM, library, kinematics, physics, render, sim).
`sc_string_free` frees every `char*` the library returns.

Conventions: strings cross as UTF-8 C strings; commands answer JSON `{"ok": ...}` or
`{"error": ...}`; every entry point catches panics so an engine panic never unwinds into Swift;
scene pointers stay valid until `sc_scene_free`.

## Why the commands-only design matters

Every action, from a toolbar click to the command search, is an engine command id plus JSON
parameters. That keeps the Swift front ends thin, lets `sc_commands` drive a searchable
command list, and keeps the board to 3D link identical on Mac, iPad and iPhone because it
lives in the core.

## Testing

- `cargo test --release --workspace`: every crate, including the project round trip, newer
  format refused, link push, mount and update keeping the joint, and the bridge smoke tests.
- The apps' `--selftest` launch flag runs the tool paths end to end through the bridge.
- CI runs the Rust tests and builds the Mac and iOS apps on macOS (`.github/workflows/ci.yml`).

## Related

- [The .viaform file format](viaform-file-format.md)
- [Link a PCB to the 3D model](link-pcb-to-3d-model.md)
- [Build ViaForm from source](build-from-source.md)
- [README](../../README.md)
