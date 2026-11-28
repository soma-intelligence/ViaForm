# viaform-report in the apps: intended integration

Status: design only. `report/` is a library and a CLI today. The bridge (`bridge/`), the core
(`core/`) and the Swift apps (`apple/`) are owned by another workstream and are not changed by
this crate. This file is the contract they can build on.

## Library surface (already in `report/`)

```rust
pub fn generate(input: Option<&Path>, cfg: &Config, out: &Path) -> Report;
```

- `input`: an assembly JSON, a GLB, an STL or a folder (or `None` to use `cfg.input`).
- `cfg`: `Config::default()` gives a full dossier with automatic views, sections, plan, BOM,
  ROM and checks. A `*.report.json` adds titles, targets, groups, episodes, FEA and charts.
- `out`: a folder; everything is written there, `index.json` last.
- `Report` is the same data as `index.json` (schema `viaform-report/1`, see README.md).

Everything except the photo stage is pure Rust with no process, no network and no GPU: it
builds for macOS, iPadOS and iOS as it is.

## Reuse of `drawing/` (viaform-drawing)

`drawing/` is the apps' drawing engine (owned by the track A session; this crate never edits
it). It draws exact bodies read from a SolidCraft `Session`: exact hidden lines, ISO 5457
sheets, ISO 7200 title block, ISO 5455 scales, sections, details, dimensions on persistent
edge names, ISO 286 fits, parts lists, balloons, PDF and DXF.

**What report/ reuses.** `report/src/exact.rs` drives `viaform_drawing::call` (public command
API only): `doc.open` on the exact source, `drawing.new` (A3, ISO, first angle, mm),
`sheet.title`, `view.base` front plus three `view.projected` views, `export.pdf`,
`export.dxf`. When a project has an exact source (`exact_source` in the config, or an input
that is `.sc`, STEP, IGES, FreeCAD or Rhino), the orthographic sheet is that drawing
(`<title>-drawing.pdf` and `.dxf`, kind `drawing` in `index.json`) and the report's own mesh
views sheet is not drawn. Cargo feature `exact` (default on) pulls in `viaform-drawing` and
`solidcraft-engine`; `--no-default-features` builds the crate without them. Test:
`exact_source_uses_viaform_drawing` in `report/tests/generate.rs`.

**What drawing/ lacks for the dossier, so report/ keeps its own code for it.**

| Need | Why drawing/ does not cover it today | Kept in report/ |
|---|---|---|
| Views of mesh-only projects (GLB, STL, the HandKit pass 14 export) | `source.rs` skips bodies without an exact B-rep; HandKit's STEP (241 MB, mostly faceted) stops the hidden-line pass with "curve budget exceeded" | `raster.rs` (z-buffer edges), mesh views sheet |
| Raster content on sheets (shaded views, x-ray, ghost sweeps, photos, charts) | `Scene` items are paths, fills and text only | `canvas.rs`, `pdf.rs` with images |
| Sections through meshes, area tables | `section.rs` cuts kernel bodies | `section.rs` (mesh slicer) |
| Exploded views, assembly steps, disassembly planning | not in its command table | `plan.rs`, exploded and steps sheets |
| ROM ghost sweeps, contact truth, interference, DFM, mass | analysis, not drawing | `checks.rs` |
| Charts (episodes, actuator curves, FEA bars) | not in scope | `chart.rs` |

**Asks to the drawing owner (not blocking).** A `Scene` image item (or a raster underlay per
view) would let the report put shaded and x-ray views on drawing sheets; a mesh body path in
`BodySet` (silhouette and crease edges from the mesh, flagged inexact) would let mesh-only
projects use the drawing engine too; a scale-fit option on `view.base` (fit the views to the
drawing area) would replace the fixed placements in `exact.rs`. When these land, the report's
`raster.rs` views sheet can go.

## C ABI (to add in `bridge/src/report.rs` and `bridge/include/viaform_report.h`)

Same conventions as `viaform_stress.h`: a job handle running on its own thread, JSON in and
out, strings freed with `sc_string_free`.

```c
typedef struct VfReportJob VfReportJob;

// Starts a dossier. request_json: {input, out, config? (inline config object), config_path?,
// preview?, only?: ["views", ...], photo?: false}. NULL when it does not start; *error gets
// {"error": ...}.
VfReportJob *vf_report_start(const char *request_json, char **error);
// {running, stage ("checks" | "plan" | "views" | ... | "photo" | "pdf" | "done"),
//  stages_done, stages, fraction, seconds, last_file}.
char *vf_report_progress(const VfReportJob *job);
// Stops after the current stage; the report then has "cancelled" in warnings.
void vf_report_cancel(const VfReportJob *job);
// Waits: {"ok": report} (index.json contents) or {"error": ...}.
char *vf_report_result(const VfReportJob *job);
// Cancels if running and frees the handle.
void vf_report_free(VfReportJob *job);
// Checks only, no sheets, fast (seconds): {"ok": [CheckResult]}.
char *vf_report_check(const char *request_json);
// The default config as JSON, for a settings sheet.
char *vf_report_default_config(void);
```

Work needed in `report/` for this ABI: a progress callback in `generate` (the stage loop already
times each stage, so it is one closure argument) and a cancel flag checked between stages.

For an open project that lives in a `ScSession` rather than on disk, the bridge exports the
session's assembly to a temporary folder (assembly JSON plus GLB per part, the format the CAD
engine already writes) and passes that folder as `input`. A later step can add
`generate_project(&Project, ...)` to skip the export.

FEA: when the app has run stress tests (`vf_stress_write` writes `<name>.json` and `<name>.png`
per part), the request sets `config.fea` to that folder. `report` reads those files as they are;
it never solves FEA itself.

## Photoreal stage on each platform

- **Mac**: the headless Blender backend runs when Blender is installed (found on PATH,
  `/Applications/Blender.app`, or `photo.blender`). Without it the stage is skipped with a
  warning and the rest of the dossier is complete.
- **iPad and iPhone**: no external process. The photo stage is off (`photo: false`) and the
  dossier uses the line-art sheets only. A later on-device path can render the stills with the
  app's Metal viewport from the same scene JSON that `photo.rs` writes for Blender.

## "Generate dossier" flow

### Mac (apple/Desk)

1. Menu **File > Generate Dossier...** (shortcut Shift-Cmd-D), also in the command palette and
   the Assemble ribbon.
2. A sheet shows: output folder (default `<project>/dossier`), preset (Full, Preview, Checks
   only), photoreal on or off (greyed out with "Blender not found" when absent), optional config
   file, and the sections to include as toggles.
3. **Generate** starts `vf_report_start`. The sheet becomes a progress list of stages with a
   bar from `vf_report_progress`, polled every 250 ms, and a Cancel button.
4. When done: a summary with every check as a coloured row (Pass, Warn, Fail) and its summary
   line, and buttons **Open PDF**, **Show in Finder**, **Open sheets**. Clicking a failed check
   selects the parts named in its items in the browser sidebar and frames them in the viewport.
5. The exit code drives the badge on the project tab: green (0), orange (1, a check failed), red
   (2 or 3, with the error text).

### iPad (apple/Touch, regular width)

1. **Generate Dossier** in the project's share menu and in the tool column under Assemble.
2. A form sheet with the preset and section toggles; no photoreal switch.
3. Progress inline in the sheet; generation keeps running when the sheet is dismissed and posts
   a local notification when done.
4. Result: a list of checks (tap a failed check to select and frame its parts) and the PDF in a
   Quick Look preview with the system share sheet (Files, AirDrop, Mail).

### iPhone (apple/Touch, compact width)

1. Same entry in the share menu.
2. A full-screen sheet with only the preset (Full or Checks only).
3. Progress as a single bar with the current stage name.
4. Result: the check list first (it is what fits on a phone), then **Open PDF** in Quick Look
   and **Share**.

### Xcode project

`apple/ViaForm.xcodeproj/project.pbxproj` is regenerated with xcodegen by the track A session.
Any app integration (new Swift files for the sheet, linking the bridge's report symbols) goes
through `apple/project.yml`, not the generated project, and is done by the session that owns
`apple/`.

## Tests the integration should add

- Bridge: `vf_report_start` on the fixture assembly from `report/tests/generate.rs`, poll to
  done, compare `vf_report_result` with the CLI's `index.json`.
- Apps: a UI test that runs Generate Dossier on the sample hand with the Checks only preset and
  reads the check rows.
