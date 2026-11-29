# Stress tests (FEA on any part)

ViaForm checks a finished part for strength on its real mesh: the STL voxelised, a printed
(layer-aware) material, fixtures and load cases (written in full, or inferred automatically
from the part and its assembly), solved with the same voxel finite elements and multigrid as the
generative studies. Results: per case the worst von Mises stress, an interlayer index, the
safety factor, the largest displacement, and where each happens; stress fields on the mesh's
vertices; pictures (PNG). No person or model is needed to run it: the automatic mode infers
every fixture and load and lists them for checking.

Code: `generative/src/solid/stress.rs` (study, solve, report), `stress_auto.rs` (automatic
cases), `stress_assembly.rs` (assembly file to per-part jobs), `voxelize.rs` (STL, voxels,
bores), `render.rs` (PNG maps), `bin/fea.rs` (CLI), `core/src/stress.rs` (job for the apps),
`bridge/src/stress.rs` + `bridge/include/viaform_stress.h` (C ABI), `apple/Shared/Generate/Stress*.swift`
(the Stress test mode of the Generate workspace on Mac, iPad and iPhone).

## 1. Library API (stable)

```rust
use viaform_generative::solid::stress::{stress_test, run_study, Options, PrintMaterial, Setup, StressResult};
use viaform_generative::solid::stress_auto::{AutoInput, AutoParams};
use viaform_generative::solid::voxelize::load_stl;

let mesh = load_stl(path)?;                                  // closed mesh, mm
let material = PrintMaterial::preset("PETG").unwrap();       // "PETG", "PLA+", "TPU 95A"
let r: StressResult = stress_test(&mesh, &material, &Setup::Auto(AutoInput::default()), &Options::default())?;
r.report.min_safety_factor;  // worst over the cases
r.report.passed;             // every case >= options.safety_target
r.report.inferred;           // what the automatic mode chose, with its rule
r.von_mises[case][vertex];   // MPa on the input mesh's vertices
r.utilisation[case][vertex]; // 1 / safety factor
```

- `stress_test(mesh, material, setup, options) -> Result<StressResult, String>`
- `stress_test_with(..., report: &mut dyn FnMut(&StressProgress) -> bool)`: progress, and
  cancel by answering false (error `"cancelled"`).
- `run_study(&StressStudy, dir) -> Result<StressResult, String>`: the same from JSON.
- `Setup::Cases { fixtures, cases }` (explicit) or `Setup::Auto(AutoInput)`.
- `stress_assembly::jobs(assembly.json, &AssemblyParams) -> Vec<PartJob>`: one automatic job per
  printed part of a CAD assembly file (`PartJob { name, stl, material, input, skip }`).
- `render::png(&Picture)`: a field on a mesh as a PNG (two views, scale bar, title, marker).
- Report types serialise with serde as in section 3.

Units: mm, N, N mm, MPa, g/mm3, s; mesh frame = the STL's (for a part from the CAD: print
orientation, build direction +Z).

## 2. Study JSON

```json
{
  "name": "bracket",
  "mesh_path": "parts/bracket.stl",
  "material": "PETG",
  "setup": {
    "mode": "cases",
    "fixtures": [{"name": "mount", "target": {"kind": "faces", "seeds": [[40, 8, 3]], "angle": 25}, "fix": [true, true, true]}],
    "cases": [
      {"name": "pin pull", "loads": [{"type": "bearing", "target": {"kind": "bore", "base": [8, 8, 0], "axis": [0, 0, 1], "radius": 2.5, "length": 6}, "force": [-80, 0, 0]}]},
      {"name": "drop", "acceleration": [0, 0, -490500], "loads": []}
    ]
  },
  "options": {"voxel": null, "target_elements": 250000, "min_voxel": 0.3, "build": [0, 0, 1], "safety_target": 2.0, "exclude_layers": 1, "tolerance": 1e-6, "min_contact_mm2": 4.0,
              "infill": {"skin": 1.2, "density": 0.15, "stiffness_exponent": 1.5, "strength_exponent": 1.5}}
}
```

`material` is a preset name or the values `{name, e_xy, e_z, nu_xy, nu_z, g_z, density,
yield_xy, yield_z, shear_z, source}`. `mesh` (inline `{positions, indices}`) can replace
`mesh_path`.

Targets (`kind`): `faces` (picked points; each grows over connected triangles within `angle`
deg of its normal), `bore` (the wall round an axis segment; with no wall there, the surface
within 4 mm of the axis), `patch` (surface within `radius` of a point; a point up to 1.5 mm off the part slides onto
the surface keeping its radius), `region` (a generative Region: box, sphere, cylinder, tube),
`slab` (surface within `depth` behind a plane), `near` (surface within `reach`, default
0.6 mm, of any of `points`: where the part rests on another), `arc` (`center`, `axis`,
`radius`, `width`, `toward`, `half_angle` deg: the arc of contact of a cord on a drum, the
outermost surface under the circle within `half_angle` of `toward` and `width` along the axis;
the search widens from 1.5 voxels to 3 mm inside and outside the circle). No target falls back
to the one surface node nearest it: a target that finds no surface selects nothing. A load
that finds nothing, or lands only on material no fixture holds, makes its case ill posed (the
case is not judged and fails the part); a hold that is not `optional` and lands nowhere does
the same (the case is reported unsolved, `ill_posed` says which hold).

`infill` (optional): material deeper than `skin` mm is sparse infill of volume fraction
`density`, a homogeneous solid with stiffness x density^stiffness_exponent and strength x
density^strength_exponent (cellular solids, Gibson and Ashby: 1 stretch-dominated, 2
bending-dominated; 1.5 by default for gyroid and grid infill). Omitted: solid.

Loads (`type`): `force` (N, even over the target's surface nodes, at least `min_contact_mm2`),
`bearing` (N, cosine-weighted on the wall facing the force: a pin in a bore; on a `bore`
target only the wall, not the rims of the faces it crosses), `wrap` (N on an `arc` target: a
uniform pressure over the arc of contact, every node pushed toward the axis, so the resultant
acts through the drum's centre), `pressure` (MPa, on picked faces along each triangle's inward
normal), `torque` (N mm about `axis` through `center`). Bearing and wrap weigh each node by
the true surface it stands for (1 / (|nx| + |ny| + |nz|) of the face normal: a curved wall in
voxels is a staircase with more nodes where it runs across the grid). A case may carry its own `fixtures` and a body `acceleration` (mm/s2).

Automatic setup: `{"mode": "auto", "pins": [...], "anchors": [...], "fasteners": [...],
"params": {...}, "extra_cases": [...]}` (all optional), see section 4.

## 3. Report

```text
StressReport {
  name, material, build, voxel (mm), grid [nx, ny, nz], elements (solid voxels), fill (voxel
  volume / mesh volume), mesh_mm3, open_columns (mesh not closed there), pieces, floating_mm3
  (solid no fixture holds, left out), bores [{base, axis, radius, length}],
  inferred [{case, kind ("fixture" | "load" | "case" | "skipped"), what, rule}],
  cases [{name, note, max_von_mises, max_von_mises_raw, von_mises_at, max_interlayer,
          utilisation, safety_factor (capped at 999), mode ("in_layer" | "interlayer"),
          critical_at, max_displacement, displacement_at, applied, requested, iterations,
          residual, warnings, rigid_share, rigid_rotation_deg, pivot_share, ill_posed}],
  min_safety_factor, governing_case, safety_target, passed, seconds, warnings,
  infill_fraction (share of the solid modelled as infill)
}
```

Locations are element centres (or nodes for displacement) in the mesh frame, mm.
`max_von_mises` and the safety factor leave out the `exclude_layers` rings of voxels touching
loaded or held nodes (voxel contact peaks); `max_von_mises_raw` keeps them.

Well-posedness check (every case): `rigid_share` is the share of the displacement field that
the best rigid motion (translation plus small rotation) explains, `rigid_rotation_deg` that
rotation. When everything that holds the case is one pin (bore fixtures on one axis),
`pivot_share` is the share a turn about that pin's axis explains; over
`options.pivot_share_limit` (0.8) the case is ill posed: a pin cannot hold a turn about its own
axis, so the stress at its wall would judge the turn, not the walls. A solve that stops above a
relative residual of 1e-3 (a near-singular stiffness: a mechanism) is ill posed too.
`ill_posed` says why; an ill-posed case fails the part (`passed` false, and a report warning
names the cases). A cantilever held over a whole face is not flagged: its rigid share is high
but it is not held on one pin.

Fixtures carry `optional` (default false): an optional hold that lands on no surface (a
secondary pin or screw hole that misses the voxels) holds nothing instead of failing the case.

## 4. Automatic load cases (rules)

1. Pins (given, or bores found in the voxels, radius 0.6 to 8 mm along the grid axes): the first
   `support` pin, else the longest bore, is held on its wall in every case.
   1b. When every pin loads the part, the far end of the part (surface within `end_depth` of its
   farthest extent from the pins) is held; a direction within 25 deg of a print-frame axis is
   snapped to it, so the whole end face is held and not one rim corner.
   1c. `contacts` (the parts this one rests on, as surface points in its frame): the surface
   touching them is held too, in every case; hits and presses push the part onto them. With no
   pin, the contacts alone hold the part (a pad on its shell).
   1d. Secondary holds (`secondary_holds`, default true): every case but the screw preloads also
   holds the part's other pins (the nearest `max_pins` when they are bores found in the voxels;
   with fewer than two pins, the screw hole walls), and the pin, press and hit cases also hold
   `tendon_ends` (where a tendon ends on the part, 1.5 mm): a tendon's pull comes back through
   every joint it crosses and an actuator holds its position, so no case hangs the part on a
   single pin it could turn about. A bearing case does not hold the pin it loads; a tendon case
   does not hold tendon ends (it pulls on them). A case still held on one pin only then holds,
   in a tendon case, a 3 mm patch at the contact point (the object the part closes on: the
   rigid object of an impact transient), and in a pin, press or hit case the part's tendon
   sites (1.5 mm). A joint pin along a grid axis with no bore found in the part only passes by
   it: it takes no load and holds nothing. These holds are `optional`.
   Fallback: no pin and no bore: the bed face (lowest layer) is held; the report says it is a
   guess.
2. Every other pin (nearest `max_pins`) takes a bearing load of its force (else
   `actuator_force`) along the part and across it. 2b: `torques` on named pins.
3. Anchors take their force along their direction; anchors sharing a `group` load the part
   together in one case (one tendon's sites on the part). A plain site (no `wrap`) with two
   `legs` (the cord's segments leaving it) is a bend: a `wrap` load over the arc of contact of
   a virtual drum, the circle tangent to both legs that touches the real surface (its rim
   found by marching from the legs' corner along the resultant to the first solid voxel, so a
   rounded lip gives its own radius; at least half the cord width, at most 10 mm; the cord
   turns 180 deg minus the angle between the legs). With one leg (the cord ends there) the
   knot bears on a patch of radius `cord_width`; without legs, a 1.5 mm patch. An anchor with a
   `wrap` (`center`, `axis`, `radius`, `angle_deg`, optional `pin`) is a cord on a cylinder:
   on a drum of the part it is a `wrap` load over its arc of contact (half angle half the wrap
   angle, at least 1 mm of arc, at most 90 deg; `cord_width`, default 2 mm, along the axis);
   on a bought pin (`pin`: `center`, `length`, optional `radius`) it is a `bearing` load on the
   part's bores along the pin (radius of the bore found on that axis, else the given one).
4. Press: `press_force` on a 2 mm patch at the contact point, across the part (perpendicular to
   the support axis and the support-to-tip line). Contact point: `contact_at` = `farthest`
   (exposed part) or `between_pins` (a core under a shell).
5. Hits (balls, drops): peak force `F = (pi / 2) m v (1 + e) / t` (half-sine pulse of contact
   time `t`; a drop takes `v = sqrt(2 g h)`), quasi-static, on a patch of the contact radius.
6. Fasteners: the preload is reacted inside the clamped stack, never by the part's pins. Along
   the screw from its head end (`base`), the material round the hole says which member the part
   is: from the head on, the bolt-head footprint (1.75 hole radii) pushes into it and its far
   face (the clamped face, out to 2.5 mm past the hole) is held, or the thread near the tip
   when the screw ends in it; past the head with the screw ending in it, or an `insert`, the
   thread is pulled toward the head and the face toward the head is held; past the head with
   the screw going through, it is a middle member pressed between its two faces. A hole with
   no material round it along the screw is skipped (reported).
7. `extra_cases` run as given (with the support when they hold nothing).

`AutoParams` defaults: actuator_force 60 N, press_force 20 N, no hits, fastener_preload 300 N,
detect_bores true, max_pins 4, end_depth 5 mm, contact_at "farthest", secondary_holds true,
cord_width 2 mm.

Assembly files (`stress_assembly::jobs`, CAD `assembly.json`): a joint whose child is the part's
link is a support pin, whose parent is the part's link a load pin, the seat spans the part along
the axis; joints whose axis misses the part's box by more than 3 mm are left out, and so are
joints whose axis runs along the part (seat longer than twice the part's width across it: a
pronation bearing at one end, not a pin through it; the part then hangs at its end away from
its load pins, rule 1b); the part's
material picks the preset; cores with a shell or pad on their link take contacts between pins;
`bed_file_to_hand` is read either as mapping the STL as written (CAD R5) or the STL moved to
its lowest corner (pass 14): the reading that puts more of each link's joints inside its part's
box wins. `studies/<part>.json` beside the assembly adds the CAD's own generative study cases (moved from
the link frame to the print frame). Tendons (`tendons[].branches[].elements`, sites and
wrapping cylinders per link): every site of a tendon on the part's link, inside its box, pulls
with T (u_prev + u_next) / divisor (the resultant of the two tendon segments there), one case
per tendon and pose (`tendon <name> <T> N (<pose>)`), T from `tendon_forces` by unit or name.
A wrapping cylinder (`centre_link_mm`, `axis_link`, `radius_mm`) is loaded where the tendon
meets the part, not at its `sidesite_link_mm` (off the surface): when a bought pin of the link
(`bought[]`, kind pin) is coaxial with it (within 0.6 mm) and the cylinder is that pin (radius
within 0.6 mm of the pin's, from a "D x L" spec, or 2 mm and under without one) or a bought
bearing riding it, the resultant bears on the part's bores along the pin, and only on a part
whose surface rings that pin (within 1 mm of its radius, on at least four of eight 45 degree
sectors): a pin that only passes by a part loads the part that holds it, and the part it
passes is noted `skipped` (rule 3). Otherwise it is a
pressure over its arc of contact on the drum (wrap angle from the two segments). Any other
site passes its two segments' directions as `legs` (one at the tendon's end), loaded by rule 3.
Fasteners (`fasteners[]`, kind screw or insert) in the part take their preload (rule 6, hole
radius from the spec: M3 1.6 mm; kind insert marks the part as holding the thread). A part with look Pad or Skin, or a Shell on a link with a
Mech part, rests on its link's stiffer parts (Mech over Shell over Pad and Skin): their surface
in this part's frame becomes a contact (rule 1c). The last site of each tendon branch on the
part's link (home pose) becomes a tendon end (rule 1d). A mate (`mates[]`, `part` onto `onto`)
between two printed parts of one link and one stiffness rank (a frame split in two for the bed,
joined by a spigot) adds a job `joint_<part>_on_<onto>`: both meshes in the first part's frame,
voxelised as one body (bonded at the mate), with every load and support either part would get
(its tendons, pins, screws, the set screws of the joint): the joint carries the full loads with
the real supports, and is reported as its own entry (`PartJob::mesh` holds the merged mesh).
`AssemblyParams { params, pin_force, rules
[{matches, hits, torques [{joint, moment, name}], press_force, skip, material, infill}],
options, cad_studies, tendon_forces [{matches, force}], tendon_poses, contacts }`.

## 5. Material model

Transversely isotropic about the build direction (Bond rotation of the 6 x 6 elasticity), so
the stiffness follows the layers. Failure index per voxel: max(von Mises / yield_xy,
sqrt((max(sigma_n, 0) / yield_z)^2 + (tau / shear_z)^2)) with sigma_n and tau the normal and
shear traction on the layer plane (Camanho and Davila 2002 quadratic criterion). Safety factor
= 1 / index. Presets and their sources: `PrintMaterial::presets()` (`source` field).

## 6. CLI: `viaform-fea`

```text
viaform-fea <part.stl | assembly.json | study.json> [--auto] [--json] [--out DIR]
            [--params FILE] [--part NAME]... [--material NAME] [--voxel MM]
            [--target-elements N] [--build X,Y,Z] [--target SF] [--threads N] [--no-images]
```

- `part.stl --auto`: automatic cases from the part alone (`--params`: AutoParams JSON).
- `assembly.json --auto`: every printed part (`--params`: AssemblyParams JSON; `--part` limits).
- `study.json`: a study in full.
- `--json`: the summary on stdout. `--out DIR`: `<part>.json` (full report), `<part>.png`
  (safety map, worst case, critical point ringed), `<part>_von_mises.png`, `results.json`.

Summary document (`schema` 1):

```text
{tool: "viaform-fea", schema: 1, input, safety_target, passed, exit_code,
 parts: [{name, status ("pass" | "fail" | "error" | "skipped"), material, min_safety_factor,
          governing_case, voxel_mm, elements, fill, seconds,
          cases: [{name, max_von_mises_mpa, max_von_mises_raw_mpa, max_interlayer,
                   safety_factor, mode, location_mm, von_mises_at_mm, max_displacement_mm,
                   displacement_at_mm, rigid_share, pivot_share, ill_posed, warnings}],
          inferred, warnings, files, error?, reason?}],
 worst: [{part, safety_factor}] (ten lowest)}
```

Exit codes: 0 every part keeps the target; 1 some part is under it or has an ill-posed case;
2 bad arguments or input;
3 some part could not be solved (the rest are still reported).

## 7. C ABI and apps

`bridge/include/viaform_stress.h`: `vf_stress_start` (mesh arrays or a sample or file, request
JSON as section 2 without the mesh), `vf_stress_progress`, `vf_stress_cancel`,
`vf_stress_report`, `vf_stress_field` (per-vertex von Mises or utilisation, a case or the
worst), `vf_stress_write` (report + PNGs into a folder), `vf_stress_materials`,
`vf_stress_sample`, `vf_stress_pick_face`, `vf_stress_free`. In the app: Generate workspace,
"Stress test" mode (pick a part, tap faces for fixtures and loads or turn on Automatic, Run,
colour map, report).

## 8. Limits

See `docs/handkit/GAPS.md`, lines starting "FEA:".
