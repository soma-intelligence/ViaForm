# What is a .viaform file and how do I read one?

A `.viaform` file is a ViaForm project: a standard zip archive holding `viaform.json` (a
manifest with the format name and version), `design.solidcraft` (the 3D design, saved by the
SolidCraft engine), `board.vfpcb` (the schematic and board, saved by `viaform-pcb`) and the
project's sidecars (`assembly.json`, `make.json`, `flow.json`, `bom.json`, one
`drawings/*.json` per drawing). Any zip tool can list and extract it. The current format version
is `2`; a file with a higher version is refused with a message to update ViaForm, and a format 1
file (the old PCBCraft board) is refused with a message to convert it in an older ViaForm.

The format is defined in `core/src/project.rs` (`viaform-core`); the Mac and iPad apps save and
open it through the bridge.

## Layout

```
project.viaform  (zip, Deflate)
├── viaform.json       manifest
├── design.solidcraft  SolidCraft design file
├── board.vfpcb        viaform-pcb project (schematic, board, rules)
├── assembly.json      assembly (when the project has one)
├── make.json          Make settings
└── drawings/*.json    one file per drawing
```

Renders are not inside the zip: they live beside it in `Name.viaform-data/renders`.

The manifest, written with pretty JSON:

```json
{
  "format": "viaform",
  "version": 2,
  "app": "0.2.0",
  "pcb_revision": 12
}
```

| Field | Meaning |
|---|---|
| `format` | Always `"viaform"`. Anything else is rejected with "not a ViaForm project". |
| `version` | Format version (`FORMAT_VERSION` in `core/src/project.rs`, currently `2`). |
| `app` | The `viaform-core` crate version that wrote the file. |
| `pcb_revision` | The board revision, so a reopened 3D board still reads as in sync. |

## How saving works

`project::save` asks SolidCraft to write the design (`file.save_as`, falling back to
`file.save`) into a scratch folder, writes the board as `board.vfpcb`, zips the entries into a
sibling file with the extension `.viaform-part`, then renames it over the target. A crash
mid-save leaves the old file in place. `project::finish_save` carries along the entries a save
did not write (from a newer ViaForm, or sidecars the window could not read).

## How opening works

`project::open` checks, in order:

1. The file is a zip (otherwise "not a ViaForm project: ...").
2. `viaform.json` exists and `format` is `"viaform"`.
3. `version` is not above `FORMAT_VERSION`. A newer file gets: "this project was saved by a
   newer ViaForm (format N); update ViaForm to open it".
4. `version` is at least 2 and the file holds no `board.pcbcraft`. Otherwise: "This project
   uses the old PCBCraft board format; open it in an older ViaForm to convert". The one-way
   PCBCraft migration was removed on 2026-11-27, so such a file is refused rather than opened
   without its board.
5. `design.solidcraft` and `board.vfpcb` both exist ("... is missing from the project").

It then loads both into a fresh workspace and swaps it in, so a failed open leaves the current
project untouched. The board to 3D link survives a round trip because the link state lives in
the design (component metadata), as the core test `a_project_round_trips` checks.

## Inspect a file from the command line

```bash
unzip -l project.viaform
unzip -p project.viaform viaform.json
```

## Use it from code

From Rust, through `viaform-core`:

```rust
let mut ws = viaform_core::Workspace::default();
viaform_core::project::open(&mut ws, std::path::Path::new("project.viaform"))?;
viaform_core::project::save(&mut ws, std::path::Path::new("/tmp/copy.viaform"))?;
```

## Related

- [Architecture of the Rust core and FFI](architecture-rust-core-ffi.md)
- [Link a PCB to the 3D model](link-pcb-to-3d-model.md)
- [Build ViaForm from source](build-from-source.md)
- [README](../../README.md)
