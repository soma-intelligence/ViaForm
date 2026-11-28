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
| `contact_truth:<episode>` | In any frame, the prop (ball) sinks into a rigid part, sinks into a soft part deeper than its allowed compression, or floats more than `gap_tol_mm` away while the episode says it is in contact |
| `fea` | A safety factor is under the required factor |

A failed `contact_truth` blocks the film and freeze-frame of that episode: nothing is rendered
that would show a hand passing through a ball. The block is a warning in `index.json`.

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
poses, the prop as `ball` or `prop` (`[x, y, z, qw, qx, qy, qz]` in metres), `contact`, and
optional `contacts` (`p`, `n`, `f_N`, `depth_m`). Top level: `ball.radius`, `t_contact`,
`outcome`. Every other numeric map in a frame (for example `tendon_N`) becomes a chart series
named `key.sub`.

### FEA results

A JSON array, or `{ "results": [...] }`, or `{ "parts": [...] }`, with per row `part`,
`load_case`, `material`, `max_von_mises_MPa`, `yield_MPa`, `safety_factor` and optional `image`
(a stress map PNG drawn on the sheet). Top level `required_safety_factor` (default 2.0).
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
| `episodes` | `{file, label, gap_tol_mm, film, slow, after_contact_s, aperture_links, series, still_t}` |
| `soft` | `{matches, compression_mm}`: allowed compression for soft parts in contact truth |
| `fea` | Path to the FEA results |
| `charts` | `{title, file, pointer, x, y, x_label, y_label, kind, series: [{name, pointer, x, y, dashed, x_scale, y_scale}], note}` |
| `checks` | `interference_tol_mm`, `allow_overlap`, `min_wall_mm`, `max_overhang_deg`, `min_hole_mm`, `rom_steps`, `skip` |
| `photo` | `enabled`, `blender`, `ffmpeg`, `stills: [{name, pose, dir, up, lens_mm, fstop, frame, margin, width, height}]`, `turntable`, `background`, `frame_parts` (parts films and freeze-frames keep in frame; stills use their own `frame`), `width`, `height`, `samples`, `film_samples` |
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
