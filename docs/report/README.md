# viaform-report: automatic dossiers

`viaform-report` turns any ViaForm project into a technical dossier: drawing sheets, assembly
instructions, a bill of materials, checks, photoreal stills and films, one PDF and a
machine-readable `index.json`. It runs with no AI and no manual step. The same input gives the
same sheets and the same PDF bytes.

Crate: `report/` (package `viaform-report`), a library plus a CLI.

## What it generates

| Sheet or file | How it is made |
|---|---|
| Cover | Title, project stats, every check with its status, sheet index |
| Orthographic views | Principal views (or the views in the config) at one common ISO paper scale, overall and per-subtree dimensions, centre marks |
| Reference dimensions | Measured extents against the target values in the config, with tolerance and status |
| Sections | Stations along the longest axis (or given), hatched cut faces per part, a key view with section lines, balloons and an area table |
| Group mapping | X-ray of the parts that match each named group (for example muscle units), with a reference column |
| Routed paths | X-ray of polylines declared in the project (cables, tendons), one colour each |
| Exploded view | Parts moved along the planner's collision-free removal directions, balloons, parts and fasteners table |
| Assembly steps | Reverse of a disassembly plan: fasteners grouped per step, steps ordered to keep tool changes low, 6 panels per sheet, plus `assembly_steps.json` |
| BOM, plates, mass | `bom.csv`, print plates per material laid out on the bed, mass per link |
| Range of motion | Ghost sweeps per joint (or per config group of joints), moving subtree highlighted |
| Checks | One table per check with its worst items |
| FEA | Results table, safety factor bars against the required factor, the stress map images the FEA wrote |
| Charts | Line charts from any JSON file through JSON pointers (for example actuator torque-speed curves) |
| Episodes | Joint angles, contact gap with the allowed band, prop speed, aperture, extra series, contact forces, outcome |
| Photoreal | Stills (hero and any others), an episode freeze-frame, an episode film with overlays, or a turntable |
| `<title>-dossier.pdf` | Every sheet, A3 landscape, vector text from a system font |
| `sheets/NN_name.png` | Every sheet as a PNG (220 dpi, 100 dpi in preview) |
| `checks.json`, `mass_properties.json`, `index.json` | Machine-readable results |

## What it checks, on every project

| Check id | What fails it |
|---|---|
| `interference` | Two parts overlap deeper than `checks.interference_tol_mm` (default 0.2 mm) and the pair is not allowed by `checks.allow_overlap` name patterns |
| `mass` | Warns on parts with no density or open meshes; reports total mass, centre of mass, inertia |
| `rom` | Each joint is swept over its limits; warns when a joint stops on a collision before a limit |
| `dfm` | Printed parts: walls under `min_wall_mm` (default 0.8), overhangs above `max_overhang_deg` (default 50) in the print pose, holes under `min_hole_mm`, parts off the bed |
| `targets` | A measured dimension is outside its tolerance |
| `episode_cad:<episode>` | The episode declares the CAD it was recorded on (`cad_assembly`, a sha256 or a prefix of at least 8 hex digits) and it is not the sha256 of the project file. A failed episode is refused: no contact truth, sheet, film or still is made from it. An episode that declares nothing gets a warning. Turn off with `check_episode_cad: false` |
| `contact_truth:<episode>` | In any frame, the prop (ball) sinks into a rigid part, sinks into a soft part deeper than its allowed compression, or floats more than `gap_tol_mm` away while the episode says it is in contact |
| `fea` | A safety factor is under the required factor |

Contact truth also gates the film on the frames it shows. Every film frame (an interpolated
state between recorded frames) is checked against the same allowances before Blender starts; one
bad frame blocks the film and the freeze-frame of that episode, so nothing is rendered that
would show a ball passing through the hand. The block is a warning in `index.json`. Recorded
frames out of bounds that fall between the frames the film shows still fail the
`contact_truth` check (exit code 1), and the title card says how many there are.

## CLI

```
viaform-report <project or config> [--out DIR] [--config FILE] [--preview]
               [--only views,sections,...] [--no-photo] [--json]
```

- `<project>`: an assembly JSON, a GLB, an STL or a folder of them. STEP is not read: export
  GLB or STL first (the CAD engine does).
- A `*.report.json`, or any JSON with an `input` key, is a config.
- `--preview`: low resolution and low samples, for fast checks.
- `--only`: run some stages: `views sections groups xray exploded steps bom rom checks fea
  charts episodes photo` (the targets sheet comes with `views`).
- `--json`: print the report (same as `index.json`) on stdout. Progress goes to stderr.

Exit codes:

| Code | Meaning |
|---|---|
| 0 | Every output written, no check failed |
| 1 | Outputs written, at least one check failed |
| 2 | Bad input or config (nothing useful written) |
| 3 | A render backend failed (Blender, ffmpeg, PNG or PDF writing) |

## index.json (schema `viaform-report/1`)

```json
{
  "schema": "viaform-report/1",
  "ok": false,
  "exit_code": 1,
  "project": { "name": "...", "parts": 211, "triangles": 22564354, "joints": 22, "links": 23, "paths": 0 },
  "out_dir": "/abs/path",
  "files": [ { "path": "sheets/01_cover.png", "kind": "sheet", "title": "Cover", "sheet": 1 } ],
  "checks": [ { "id": "interference", "name": "...", "status": "Fail", "summary": "...",
                "metrics": { "...": 0 }, "items": [ { "...": "..." } ] } ],
  "warnings": [ "..." ],
  "errors": [ "..." ],
  "timings_s": { "total": 5.7 }
}
```

`kind` is one of `sheet`, `pdf`, `drawing`, `photo`, `film`, `data`, `index`. `status` is `Pass`, `Warn`,
`Fail` or `Skip`. Paths are relative to `out_dir`.

## Inputs

### Assembly JSON

The format the CAD engine writes (`docs/handkit/cad/assembly.json` is an example): `links`,
`joints` (`parent`, `child`, `origin_in_parent_m`, `axis_in_joint_frame`, `limits_deg`, optional
coupling), `parts` with mesh files (GLB or STL), `occurrences` placing parts on links,
`poses_deg` (named poses), optional `paths` or `tendons` (polylines `{link, p_mm}`), optional
`part_no` and `mass_g` per part, optional `bed_file_to_hand` (print pose). glTF files are Y-up in
metres and are converted to the project frame (Z-up, mm).

Part classes come from names and materials: printed, soft (TPU, silicone, pad), fastener
(screw, nut, pin, insert), hardware, actuator, electronic. Fasteners drive the steps and the
fastener table.

### Episode JSON

One file per episode: `frames` with `t`, `q_deg` (or `hand_q_deg`), optional `root` or `links`
poses, the prop as `ball` or `prop` (`[x, y, z, qw, qx, qy, qz]` in metres, or `{pos, quat}`),
`contact`, and optional `contacts` (`p` or `pos`, `n`, `f_N` or `fn_n`, `depth_m` or `dist_mm`,
negative = compression; a missing normal points from the contact to the prop centre). Top
level: `ball.radius` or `ball.diameter_m`, `t_contact` or `outcome.first_contact`,
`outcome.success` and `outcome.cause` (a failed episode is labelled FAILURE on its sheet, film
and title card), `status`, and `cad_assembly` (see the `episode_cad` check). Every other numeric
map in a frame (for example `tendon_N`) becomes a chart series named `key.sub`; a numeric list
`x` is named by a top-level list `<stem>_names` of the same length (`unit_names` names
`unit_force_n`).

Body poses (format r5/1 and any simulator dump like it): top-level `body_names` with per frame
`xpos` (metres) and `xquat` (`[w, x, y, z]`) in the world frame. Bodies are matched to project
links by name, or through the episode's `link_map` (`{"sim body": "link"}`). A simulator body
origin need not sit where the CAD puts the link frame, so joint angles are read from body
orientations only; each body then proposes a placement of the whole project (its pose times the
inverse of its forward-kinematics pose), and the placement most bodies agree on (2 mm, 2
degrees; ties go to the link furthest from the root) becomes the frame's world placement. Bodies
that agree keep their recorded pose; the others and every unrecorded link are placed by forward
kinematics.

A folder in `episodes[].file` stands for every episode in it, in the order and with the labels
of its `index.json` (`episodes: [{file, label}]`), else every other `*.json` by name. The
folder entry's settings apply to each.

### FEA results

A JSON array, or `{ "results": [...] }`, or `{ "parts": [...] }`, with per row `part`,
`load_case`, `material`, `max_von_mises_MPa`, `yield_MPa`, `safety_factor` and optional `image`
(a stress map PNG drawn on the sheet). Top level `required_safety_factor` (default 2.0).
The viaform-fea summary (`{tool: "viaform-fea", run, safety_target, parts: [{name, status,
material, min_safety_factor, governing_case, min_primary_safety_factor, governing_primary_case,
ill_posed_cases, cases: [{case, kind, max_von_mises_mpa, safety_factor, rigid_share,
ill_posed}], images, report}]}`) gives one row per part: cases flagged `ill_posed` are left out of
the worst case and counted apart, `kind: "primary"` cases give a second safety factor (real
actuator and fastener loads), `status: "skipped"` parts count as without results, and `joint_`
entries are listed like parts. The check fails when any part is under the target on a
well-posed case; its metrics give `low`, `low_primary`, `ill_posed_cases`, `without_results`.
The ViaForm stress report (`vf_stress_write`: `<name>.json` with `cases`, `safety_target`, and
`<name>.png`) is read as it is. `fea` may be a file or a folder of such files.
viaform-report reads these results; it does not solve FEA.

### Config (`*.report.json`)

Every key is optional. Relative paths resolve against the config file.

| Key | Use |
|---|---|
| `input`, `meshes`, `exclude` | Project path, mesh folder, part name patterns to leave out |
| `title`, `subtitle`, `part_prefix`, `drawing_no`, `revision`, `organisation`, `date` | Title block |
| `accent` | The one accent colour, `[r, g, b]` |
| `view_pose`, `views` | Pose for the drawings; views as `{name, dir, up}` |
| `sections` | `{axis, stations or count, links, labels}` |
| `targets` | `{name, value, axis, parts or links, tolerance, source}` |
| `groups` | `{name, label, reference, match_names, color}` |
| `rom` | `{name, joints, range, steps, view, up, pose, links}` |
| `episodes` | `{file, label, gap_tol_mm, film, slow, after_contact_s, aperture_links, series, still_t, link_map}`; `file` may be a folder |
| `soft` | `{matches, compression_mm, ignore, reason}`: allowed prop penetration in contact truth for parts whose name or material contains `matches`; `"*"` matches every part (a tolerance between simulator collision shapes and CAD meshes); the largest match wins; `ignore: true` leaves the parts out (no collision body in the simulator) |
| `film_banner` | Text drawn in the corner of every film frame and on the episode sheets (for example an INTERIM label) |
| `title_card`, `title_card_s` | Lines on a title card before each film (default 2.5 s), under the title, the episode label and its outcome |
| `check_episode_cad` | `false` turns off the `episode_cad` check (default on) |
| `fea` | Path to the FEA results |
| `charts` | `{title, file, pointer, x, y, x_label, y_label, kind, series: [{name, pointer, x, y, dashed, x_scale, y_scale}], note}` |
| `checks` | `interference_tol_mm`, `allow_overlap`, `min_wall_mm`, `max_overhang_deg`, `min_hole_mm`, `rom_steps`, `skip` |
| `photo` | `enabled`, `blender`, `ffmpeg`, `stills: [{name, pose, dir, up, lens_mm, fstop, frame, margin, width, height}]`, `turntable`, `background`, `frame_parts` (parts films and freeze-frames keep in frame; stills use their own `frame`), `hide_posed` (parts, by name or material, left out of any image whose pose is not home: parts modelled in their home shape that bend in reality, such as tendons), `width`, `height`, `samples`, `film_samples` |
| `exact_source`, `exact_max_mb` | Exact B-rep file for the orthographic drawing (viaform-drawing); sources over `exact_max_mb` (default 300) are skipped |
| `only`, `quality`, `notes`, `exploded_view` | Stage filter, `preview` or `final`, free notes on the cover |

Nothing in the crate is specific to one product. HandKit settings live in
`handkit/render/handkit.report.json`.

## Library

```rust
let cfg = viaform_report::Config::load(path)?;          // or Config::default()
let rep = viaform_report::generate(Some(project), &cfg, out_dir);
// rep.exit_code, rep.files, rep.checks: the same data as index.json
```

See `docs/report/INTEGRATION.md` for the app integration.

## Renderer choice

- **Technical sheets: own software renderer** (`raster.rs`, `canvas.rs`, `pdf.rs`). A z-buffer
  rasterizer with id and depth buffers extracts silhouette, crease and hidden edges, ghosts and
  x-ray passes; tiny-skia draws the sheets; the PDF writer draws text as glyph outlines. Reasons:
  deterministic bytes, no external process, runs on iPad and iPhone, about 0.1 s per view on a
  22 million triangle project.
- **Exact drawings: viaform-drawing** (`drawing/`, the apps' drawing engine). When the project
  has an exact B-rep source (`exact_source`, or a `.sc`, STEP, IGES, FreeCAD or Rhino input),
  the orthographic sheet is made by that crate (exact hidden lines, PDF and DXF) and the mesh
  views sheet is skipped. Details and the gaps that keep the mesh renderer: INTEGRATION.md.
- **Photoreal: generic headless Blender backend** (`photo.rs`, `backends/blender_render.py`,
  embedded in the binary). Rust writes a scene JSON (meshes, per-frame part matrices, prop,
  cameras, procedural materials and studio), Blender renders with Cycles on the GPU (Metal), and
  Rust draws the film overlays on each frame before ffmpeg encodes. Reasons: path tracing quality
  without writing a path tracer; the script knows nothing about any product. Only one Blender
  process runs at a time: the backend waits when another is running. Without Blender, the photo
  stage is skipped with a warning and every other output is still written. On iOS this stage is
  not available (see INTEGRATION.md).
- No downloads: studio light, backdrop and materials are procedural.

## Tests

```
cargo test -j 4 --offline -p viaform-report
```

Unit tests cover math, meshes, BVH queries, the rasterizer, sections, checks, the planner, the
canvas and the PDF writer. `report/tests/generate.rs` builds small assemblies from code (a base,
an arm on a revolute joint, a pin, a screw, a soft pad, an episode) and runs `generate` end to
end: every check present, every listed file on disk, PDF bytes identical across two runs, exit
code 1 on a built-in interference, exit code 2 on a missing input. The HandKit test runs once
`docs/handkit/cad/FROZEN` exists.
