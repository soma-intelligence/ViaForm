# Parity checklist (RUST-ENGINES 3B.3), status 2026-11-27

Gate for swapping PCBCraft out of the bridge; the swap is done (track A, lot A1). Tests:
`cargo test --release -p viaform-pcb` (33 tests on 2026-11-22, 42 at commit 3907167 on
2026-11-27). Sample: `crate::sample` rebuilds the drone flight controller from
`electron/src/test/drone.ts` through the command facade.

| Item | Status | Test |
|---|---|---|
| Schematic drawn (12 parts, 12 nets, custom library parts) | Done | `sample_schematic_is_drawn_and_erc_clean` |
| ERC clean on the sample; ERC finds unconnected pins, conflicting drivers, undriven power pins, duplicate references, missing footprints | Done | same, `erc_finds_unconnected_and_conflicting_drivers` |
| Board updated from the schematic (footprints, pad nets) | Done | `sample_board_is_updated_and_placed` |
| Placed (move, rotate, flip) | Done | sample layout incl. J6 at 90 degrees; `kicad_export_round_trips` checks pad positions |
| Routed by the autorouter | Done: 23 of 23 connections, no vias needed, about 0.2 s | `sample_autoroutes_drc_clean` |
| DRC clean after routing | Done | same |
| DRC rules each detected (clearance, short, width, annular ring, drill, hole to hole, edge and cutout, outside board, unrouted, net class clearance) | Done | `drc_catches_each_rule`, `net_classes_widen_clearance` |
| Router: vias, rip-up and retry, walkaround `track.route`, keep-outs | Done | `router_uses_vias_to_cross_a_wall`, `router_rips_up_and_retries`, `track_route_walks_around` |
| Zones with clearance and thermal reliefs | Done | `zones_fill_with_clearance_and_thermals` |
| Gerbers that a public Gerber viewer opens without errors | **Open**: files are checked by a structural reader in the tests (header, apertures defined before use, regions closed, M02); no public viewer (gerbv, tracespace, Ucamco Reference Viewer) has opened them yet | `gerbers_and_drills_are_well_formed` |
| Excellon drill files | Done structurally (hit count matches pads plus vias); same viewer check open | same |
| KiCad export that KiCad 9 opens | **Open**: written as KiCad 8 (`version 20240108`) from the public docs, parsed back by our own reader with identical pads, tracks, vias, outline and zero DRC errors; KiCad is not installed here, so opening it in KiCad 9 is still to do. Zones are exported as outlines without fill (KiCad refills them) | `kicad_export_round_trips` |
| BOM and pick and place CSV | Done | `bom_and_pick_and_place` |
| Silkscreen (part outlines and references, built-in stroke font, back side mirrored) | Done structurally (2026-11-27): `F_SilkS` and `B_SilkS` pass the structural Gerber reader; the public viewer check is still open, as for the other Gerbers | `silkscreen_gerbers_carry_every_reference`, `font::tests` |
| Native file `board.vfpcb`, versioned, newer versions refused | Done | `save_and_open_vfpcb` |
| Undo and redo, atomic errors | Done | `undo_redo_and_atomic_errors` |
| Determinism (same input, same output) | Done for routing, file and Gerbers | `autoroute_is_deterministic` |
| Send to 3D | Done (2026-11-27): `core::link` builds the outline polygon, merged copper per side (`merged::copper_merged`), every hole cut at its diameter and front and back part boxes from `link.geometry` | `link_geometry_for_send_to_3d`, `copper_merged_unions_each_layer`, core `board_follows_a_non_rectangular_outline`, `holes_are_cut_at_their_true_diameter`, `back_side_parts_hang_under_the_board` |
| Mount on a Part | Done (2026-11-27): `vf_link_mount` mounts at the outline's centre on the viaform-pcb board | core `board_goes_to_3d_and_mounts_on_a_face` |
| Every PCB command used by the Apple and Electron UIs | **Mostly**: all ids found in the Swift UI and in `drone.ts` exist (`commands_listing_covers_the_swift_surface`). Not checked: the Electron UI sources beyond `drone.ts`, and whether `component.metadata` is a PCB command | listing test |

External gates (2026-11-27): `pcb/scripts/parity-gates.sh <out-dir>` writes the routed drone
(`cargo run -p viaform-pcb --release --example drone_fab`) and runs gerbv, tracespace and
`kicad-cli pcb drc` (KiCad 10) on it, one PASS, FAIL or SKIP line per gate. None of the three
tools is installed on this Mac yet, so every gate reports SKIP and the rows above stay Open.
`make/tests/samples.rs` (ignored by default, run with `cargo test -p viaform-make --test samples
-- --ignored`) runs gerbv and `kicad-cli pcb drc` on the drone Make bundle's board files the
same way, and skips them for the same reason.

## Track A closure (2026-11-27)

Closed by track A: silkscreen, Send to 3D from `link.geometry`, Mount on a Part, the bridge
and BOM on viaform-pcb, the one-way `board.pcbcraft` migration, Swift pad rotation, the
autoroute job with cancel and `route.apply`, and the board files inside the Make bundle.

Still open, in this order: install gerbv, tracespace and `kicad-cli`, then rerun
`pcb/scripts/parity-gates.sh` until the Gerber, drill and KiCad rows read Done (track A's end
criterion); check the Electron UI command ids beyond `drone.ts`; finish the drone migration
(U1, U2, U3 below); drop PCBCraft from the binary when Quentin confirms his projects are
migrated. No format beyond Gerber, Excellon, pick and place and KiCad in track A: ODB++ is
dropped and IPC-2581 deferred (decision A-D4, `CLEANROOM.md`).

## Known gaps and differences

- Pad rotation follows KiCad and `drone.ts` (offset turned by minus the angle on the y-down
  board). `PCBFootprint.padPosition` in Swift now does the same (mirror on the back, then minus
  the angle), checked against the engine's airwire ends in the Mac self test.
- `pcb_inspect` adds fields (`labels`, `vias`, `zones`, `outline`, pad `geometry`, `drill`); the
  Swift decoder ignores unknown keys. Pad `diameter` is the larger pad dimension.
- Legacy `board.pcbcraft` migration on open: Done (2026-11-27), one way, in `core::migrate`
  behind the default `pcbcraft-migration` feature; a failed migration opens the design without a
  board, says why and keeps the original bytes in the next save. `cargo check -p viaform-core
  --no-default-features` builds the core without PCBCraft, for the day the projects below are
  confirmed migrated.
- KiCad import: `.kicad_sym` symbols and `.kicad_mod` footprints, and `.kicad_pcb` boards. Not
  yet: `.kicad_sch` import and export, `.kicad_sym` and `.kicad_mod` export, IPC-356.
- Router: two layers only (4 layers and 150 nets not measured yet), no push and shove, no
  differential pairs, no length tuning. Track width per net class is used by `track.add` and
  `track.route`; `route.auto` uses one width for all nets.
- Zone fill: minimum width is enforced by area only (no erode and dilate), no hatch fill.
- Buses and hierarchical sheets (one root sheet) are not done. Long routes run as a
  `core::flow::Worker` job in the bridge (`pcb_route_*`, `bridge/src/pcb_route.rs`) with
  progress, cancel and `route.apply` against the revision they started from.
- The bridge runs on viaform-pcb (2026-11-27): `pcb_*` call `Session::execute`, `inspect`,
  `checks` and `commands`; `vf_link_*` and `vf_bom_call` read `Project`. PCBCraft stays linked
  only for the migration.

## Legacy projects to migrate (2026-11-27)

Found with `mdfind -name .viaform` (cross-checked with `find /`), keeping the files whose zip
holds `board.pcbcraft`:

- `samples/drone.viaform` (in this repository)

PCBCraft leaves the binary when Quentin confirms each of these opened and saved as `board.vfpcb`.

Checked 2026-11-27: `samples/drone.viaform` opens through the migration with 9 of its 12 parts
(J1 to J6, C1, R1, D1, on the viaform-pcb footprints of their kinds); U1, U2 and U3 are PCBCraft
library parts with no counterpart yet, so they and their nets and the 108 track segments come
back as warnings. The bundled `arm.viaform` and `hand.viaform` are already format 2 with
`board.vfpcb` (the "pcbcraft" text in the binary is not a legacy board).

## Multilayer boards (2026-11-27)

Two, four and six copper layers: stackup, inner layer copper, planes with antipads and
thermal reliefs, through vias, plane-aware autorouter, per-layer DRC, a Gerber per copper
layer, Excellon, fab readme and Gerber job file, KiCad stackup export and import. Decisions
and limits are in `LAYERS.md`. Tests: `tests/multilayer.rs`.

| Item | Status | Test |
|---|---|---|
| Stackup 2/4/6 layers (names, roles, copper weights, dielectrics), saved in `.vfpcb` version 2; two-layer files unchanged (version 1, no new keys) | Done | `stackup_commands_validate`, `two_layer_projects_are_unchanged` |
| Tracks, zones and planes on inner layers, net per plane, antipads, thermal reliefs | Done | `four_layer_board_end_to_end` |
| Through vias on any layer count; blind, buried and micro vias refused (`unsupported`) | Done (refusal) | `blind_and_buried_vias_are_refused` |
| Router on inner signal layers; plane nets joined by fanout vias, no tracks between plane pins | Done | `router_uses_inner_signal_layers`, `four_layer_board_end_to_end` |
| DRC: per-layer clearance, antipad, plane missing, empty, split, overlap, unconnected, isolated copper, connectivity across layers | Done | `drc_per_layer_antipads_and_planes`, `plane_splits_overlaps_and_missing_planes` |
| Gerbers per copper layer (KiCad names, X2 functions), Excellon layer span, fab readme, `.gbrjob` | Done structurally; public viewer check still open as above | `four_layer_board_end_to_end` |
| KiCad export of layers, stackup and vias, read back by our importer | Done; KiCad 9 check still open as above | `four_layer_board_end_to_end` |
