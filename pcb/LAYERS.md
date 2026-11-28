# Multilayer boards (2026-11-27)

Two, four and six copper layer boards in `viaform-pcb`. Written for the HandKit elbow cap
motor driver boards (two 64 x 44 mm four-layer boards instead of eleven stacked two-layer
ones), as a general engine feature.

## What works

| Area | What it does | Where |
|---|---|---|
| Stackup | `Board.stackup`: copper layers top to bottom (F.Cu, In1.Cu.. In4.Cu, B.Cu) with role (signal, plane, mixed) and copper thickness, one dielectric (core or prepreg, thickness, material, er, loss tangent) between each pair, mask thickness, finish | `model.rs` |
| Commands | `board.stackup.set` (layers 2/4/6, thickness, outer_oz, inner_oz, roles, dielectrics, finish, mask_thickness), `board.stackup.get`, `plane.add`; `rules.set` takes `antipad` and `layer_clearance` | `engine.rs` |
| Inner copper | Tracks, zones and keep-outs on any stackup layer; planes are zones on plane layers (one per net, or several for split planes) with antipads and thermal reliefs | `engine.rs`, `zones.rs` |
| Vias | Through vias on every layer. Blind, buried and micro vias are refused with the error code `unsupported` (`via.add` with `type` or a partial `layers` span, and KiCad import) | `engine.rs`, `kicad.rs` |
| Router | Routes on every non plane layer by default; through vias change between any two layers. Plane nets: each island not touching its plane gets a short fanout track and a via into the plane fill (never on a pad), and the airwires the plane covers are dropped. Copper on layers it does not route on still blocks vias | `router.rs` |
| DRC | Clearance per layer (`layer_clearance`, message names the layer), `antipad`, `plane_missing`, `plane_empty`, `plane_split`, `plane_overlap`, `plane_unconnected`, `isolated_copper`; connectivity and airwires across layers through vias and through hole pads | `checks.rs` |
| Fab | A Gerber per copper layer (`<base>-In1_Cu.gbr`, X2 `Copper,L2,Inr,Plane`), Excellon `Plated,1,N,PTH`, `<base>-fab-readme.txt` (stackup table, layer files with Protel extensions, drill table, notes) and `<base>-job.gbrjob` (Gerber X2 job file with the material stackup) | `fab.rs` |
| KiCad | Export: copper layer list (plane layers as `power`), `(setup (stackup ...))`, through vias as `(layers "F.Cu" "B.Cu")`. Import: layer list and stackup read back; boards with other layer counts or blind vias refused | `kicad.rs` |
| 3D link | `link.geometry` returns copper for every layer and `copper_layers` | `engine.rs` |

## Decisions

1. **Layer names and counts.** 2, 4 or 6 copper layers named as KiCad does: F.Cu, In1.Cu..
   In4.Cu, B.Cu. Other counts (8 and up, odd counts) are refused; the model allows them later
   by extending `INNER_CU` and `LAYER_COUNTS`.
2. **Built-in builds.** Thickness is copper plus dielectric (mask excluded), 1.6 mm by
   default. Four layers: prepreg 0.2104 mm (7628 glass), core takes the rest; six layers:
   three prepregs of 0.1164 mm (2116), two equal cores. Outer copper 1 oz, inner 0.5 oz by
   default. These are typical values, not any one fab's stack: the fab readme says to keep
   the layer order and the dielectric table, or the fab's nearest standard build.
3. **Default roles.** Four layers: signal, plane, plane, signal (SIG, GND, PWR, SIG). Six
   layers: signal, plane, signal, signal, plane, signal. Roles change with
   `board.stackup.set {"roles": {...}}`.
4. **Planes are zones.** A plane is a zone on a plane layer; `plane.add` defaults its outline
   to the board outline. Split planes are several zones on one layer; the older zone wins an
   overlap and DRC warns (`plane_overlap`). No separate plane object, so inspect, Gerber, DRC,
   the 3D link and KiCad export needed no new shape type, and the `zones` part of `inspect()`
   is unchanged.
5. **Antipads and thermals.** On a plane layer the fill keeps `rules.antipad` (default
   0.25 mm, at least the clearance) from other nets' vias and through hole pads. Same-net
   vias join the plane solidly; same-net through hole pads by thermal spokes (default gap
   0.3 mm, spoke 0.4 mm for `plane.add`). Through hole pads keep their full pad on every
   inner layer (no unused pad removal).
6. **Through vias only.** Blind, buried and micro vias are refused, not approximated. The
   `Via` struct is unchanged; `inspect()` adds `"layers": ["F.Cu", "B.Cu"]` and
   `"type": "through"` to each via, and `board.stackup.get` lists `via_types: ["through"]`.
7. **Router on planes.** Plane layers are left out of `route.auto` by default. Fanout comes
   first, runs at most 5 mm from the pad, and its copper is never ripped up. A net whose plane
   is not filled, or a fanout that finds no room, falls back to ordinary airwire routing. If
   `layers` names a plane layer explicitly, it is routed like a signal layer and its zones are
   ordinary obstacles. Copper on non routed layers (other than zone fills, which are refilled
   after routing) blocks vias. `router::Options` and `router::plan` keep their shape.
8. **Per-layer clearance.** `rules.layer_clearance` maps a layer to a minimum clearance; the
   rule between two items is the largest of the net class rules and the layer rules of the
   layers they share. The router uses the largest of all, so it stays conservative.
9. **File format.** `.vfpcb` version 1 stays the two-layer format: a board with the default
   two-layer stackup writes no `stackup` key, and the default antipad and empty layer
   clearances are not written, so two-layer files are byte for byte what they were. A
   multilayer board is written as version 2, so an older engine refuses it instead of
   dropping its inner layers. Version 1 files load with the default two-layer build.
10. **Gerber names.** KiCad style names (`-F_Cu`, `-In1_Cu`, `-In2_Cu`, `-B_Cu`), which
    JLCPCB and other fabs recognise; `fab::protel_ext` maps them to GTL, G1.. G4, GBL for
    tools that want Protel names. Two-layer boards keep `Copper,L1,Top` and `Copper,L2,Bot`
    exactly; multilayer boards add the layer type (`Signal`, `Plane`, `Mixed`). Plane layers
    are drawn positive (the copper is drawn, antipads are holes in the regions).
11. **Job file without a date.** The `.gbrjob` omits `CreationDate` so the same board always
    gives the same files, as for the Gerbers.
12. **KiCad numbering.** Written as KiCad 8 (`version 20240108`): F.Cu 0, In1.Cu 1..,
    B.Cu 31. Two-layer exports keep the exact earlier layer list and add no stackup block.

## Refused or not done

- Blind, buried and micro vias (refused, code `unsupported`), via in pad, back drilling.
- 8 or more copper layers, odd layer counts.
- Impedance calculation and controlled impedance notes (the dielectric data is there for it).
- Per-net-class plane clearance, hatched planes, plane priority other than zone age.
- Unused inner pad removal on through hole pads and vias.
- Router: no plane fanout for pads that only reach a plane layer it routes on; no length or
  layer pairing preferences (any layer change costs one via).
- A public Gerber viewer has not opened the multilayer set yet (same open item as the
  two-layer Gerbers in `PARITY.md`); KiCad 9 has not opened the multilayer export.
