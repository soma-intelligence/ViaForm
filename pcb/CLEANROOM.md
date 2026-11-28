# Clean-room log: `pcb` (viaform-pcb)

Rules followed (RUST-ENGINES 3B.1): no file under `engines/` was opened, read, searched or
listed; no KiCad source code and no GPL or LGPL source was read; PCBCraft was not looked up on
the web. The implementation is new and written from the sources below only.

## Task 1: first version (2026-11-22)

Sources consulted, all allowed by 3B.1 rule 2:

| Source | What it gave |
|---|---|
| `docs/specs/RUST-ENGINES.md` sections 0 to 2 and 3B | Scope v1, parity checklist 3B.3, conventions (errors with codes, determinism, licences, allowed crates) |
| `docs/specs/VIAFORM-SPEC.md` section 7.4 | Electronics stage purpose and acceptance additions |
| `bridge/include/viaform.h`, the `pcb_*` and `vf_link_*` declarations only | The C ABI surface: `pcb_execute(id, params_json)`, `pcb_inspect`, `pcb_checks`, `pcb_commands`, reply shape `{"ok"}` / `{"error"}` |
| `apple/Shared/Engine/PCBEngine.swift`, `apple/Shared/Model/PCBModel.swift` (ViaForm UI code) | Command ids and parameters the UI sends, the JSON shapes of `pcb_inspect` and `pcb_checks` the UI decodes |
| `apple/Shared/Library/LibraryModel.swift`, `apple/Desk/StageActions.swift`, `apple/Desk/DeskSamples.swift` (ViaForm UI code, PCB call sites only) | `component.place_library`, `footprint.assign`, `component.add` with `value`, Send to 3D and mount flow |
| `electron/src/test/drone.ts` (ViaForm's own sample and test) | The drone flight controller sample (parts, nets, layout, board size, holes), the commands it uses, the pad rotation convention it relies on |
| dev-docs.kicad.org, "Board File Format" and "S-Expression Format" pages (public documentation) | `.kicad_pcb` structure: header, layers, nets, footprint, pad, segment, via, zone, Edge.Cuts graphics, uuid; `.kicad_sym` pin syntax and electrical types |
| General knowledge of the public Gerber X2 specification (Ucamco) and the Excellon drill format | Gerber header (FS, MO, TF attributes), apertures with TA attributes, D01/D02/D03, regions G36/G37, arcs G75/G03, object attributes TO.N and TO.P; Excellon header, tools, M30 |
| KiCad 8 layer ordinal table (public format knowledge) | Layer numbers in the `layers` block |
| crates.io metadata (`cargo info`) and the `i_overlay` README and public API docs (MIT OR Apache-2.0 crate) | Integer overlay API, contour conventions, coordinate limits |

Third-party crates (licence checked with `cargo info` and `cargo tree -f '{p} {l}'`, none links
C or C++):

| Crate | Licence | Use |
|---|---|---|
| `rstar` 0.14 | MIT OR Apache-2.0 | R-tree over copper items, holes and board edges (DRC, connectivity) |
| `i_overlay` 9.2 | MIT OR Apache-2.0 | Polygon union, difference, intersection on i64 nanometre coordinates (zones, Gerber fracturing) |
| `i_float`, `i_shape`, `i_tree`, `i_key_sort` | MIT | Dependencies of `i_overlay` |
| `heapless`, `hash32`, `num-traits`, `smallvec`, `stable_deref_trait` | MIT OR Apache-2.0 | Dependencies of `rstar` |
| `ordered-float`, `libm`, `zmij` | MIT | Transitive |
| `byteorder`, `memchr` | Unlicense OR MIT | Transitive |
| `serde`, `serde_json` | MIT OR Apache-2.0 | Facade and files |

Not consulted: `engines/pcbcraft/` (any file), the bridge implementation (`bridge/src`), KiCad
source, any GPL or LGPL code, any `board.pcbcraft` file.

## Task 2: silkscreen (2026-11-27)

Glyphs drawn new on a 4 x 6 grid from general knowledge of stroke lettering; no font file and
no third-party glyph table read (in particular not `handkit/pcb/src/silk.rs`, which is under
another licence). The Gerber legend layers follow the same general knowledge of the public
Gerber X2 specification as Task 1 (`FileFunction,Legend,Top|Bot`). No new crate.

## Task 3: ODB++ licence check (2026-11-27), stopped

The ODB++ Design Format Specification (release 8.1) was **not** downloaded and not read: the
check used Siemens' public web pages and public search results only. What they say:

- Siemens' ODB++ FAQ: the specification is free for anyone to download after signing up as a
  user on the website (https://www.siemens.com/en-us/products/pcb/odb-plus-plus/).
- The front matter of the 8.1 specification (August 2024, as quoted by search results, not
  opened here) marks it as unpublished work holding trade secrets or confidential
  information, and puts its use under a signed licence agreement or, failing one, the Siemens
  Universal Customer Agreement.
- The earlier v7 format description states that downloading the specification does not grant
  a licence to develop software interfaces based on it, and points developers to the ODB++
  Solutions Alliance (a partner programme, free to join, whose development licence is limited
  to interfaces with the partner's own products).

Summary: access to the text is free, but nothing public clearly grants the right to write and
distribute an independent open source (MIT OR Apache-2.0) implementation, and the terms that
govern the text point to a Siemens customer agreement. Per the plan, `pcb/src/odb.rs` is not
written. Fallback for Quentin to decide (spec section 8): an IPC-2581C writer
(`pcb/src/ipc2581.rs`, `export.ipc2581`) from the public IPC-2581 standard.

### IPC-2581 fallback (2026-11-27)

Quentin chose IPC-2581 after the ODB++ check, then deferred it past track A. Checked from public
web pages only, nothing downloaded or read:

- Implementations look allowed: the IPC-2581 Consortium features KiCad's GPL-3.0 exporter as
  an open source implementation (https://www.ipc2581.com/?p=2349), permissive readers exist
  (MIT, Apache-2.0), and no IPC licence or patent statement restricting implementations was
  found.
- The revision C text (November 2020, 268 pages) is sold by IPC (198 USD, 139 USD for members,
  https://shop.ipc.org/ipc-2581/ipc-2581-standard-only/Revision-c/english); no free official
  copy was found. Some resellers forbid AI processing of standards, so only a copy bought from
  IPC, with its terms read by a person first, may be used.
- Free macOS check: the in-browser viewer at https://ipc2581.tools/ipc2581.

Decision: no IPC-2581 writer in track A. Gerber, Excellon, pick and place and KiCad cover the
target fabs. Revisit when an assembler requires it, starting with buying the text from IPC.

### Multilayer boards (2026-11-27)

Written from ViaForm's own design notes and public format descriptions only, nothing
downloaded: the Gerber X2 file function and job file layout (Ucamco's public Gerber
specification and job format description), the KiCad 8 board file layer list and
`(setup (stackup ...))` block (public KiCad s-expression documentation), and common
fabrication knowledge for the default dielectric thicknesses (7628 and 2116 prepreg). No
other engine's source was read. Decisions are in `LAYERS.md`.
