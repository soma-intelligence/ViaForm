# Track A4: Full Associative Drawings Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A new crate `drawing/` (`viaform-drawing`, MIT OR Apache-2.0) makes associative 2D drawings of the open design (sheets, views, hidden lines, sections, details, dimensions with ISO 286 tolerances, BOM and balloons, PDF and DXF), called from Swift through `bridge/src/drawing.rs` (`vf_drawing_call`), with a Fusion-style Drawing workspace on the Mac and a Shapr3D-grammar Drawing mode on the iPad.

**Architecture:** `drawing/` owns the drawing document (`drawings/<id>.json`, `viaform-drawing/1`), its commands and every computation. It reads the design in process from a `solidcraft_engine::Session` (bodies, exact B-rep records, persistent edge names, meshes) and reuses SolidCraft's MIT/Apache geometry layer for exact hidden lines (`geom::hlr`), sheets (`geom::drawing_sheet`), title blocks (`geom::title_block`), view scales (`geom::drawing_view`), half-space cuts (`kernel::ops`) and the DXF writer (`io::write_dxf_drawing`). Each sheet compiles to a paper scene of 2D primitives that Swift draws as is and that the PDF and DXF writers write as is, so screen, PDF and DXF never disagree.

**Tech Stack:** Rust 2024 (`serde`, `serde_json`, `solidcraft-engine` workspace dep, `solidcore-record` at the engine's pinned rev, `zip` 9, `miniz_oxide` 0.9; dev: `lopdf`), C ABI bridge (`viaform-ffi`), SwiftUI `Canvas` on macOS 26 and iPadOS 26, Apple Pencil.

**Spec:** `docs/specs/2026-11-27-track-a-full-chain.md`, lot A4 (sections 3/A4, 4, 5, 6, 8). Parent: `docs/specs/2026-11-27-sota-redesign.md`.

## Global Constraints

- Never the em dash character, in code, docs, commits or UI strings.
- No Claude attribution anywhere (no `Co-Authored-By`, no "Generated with").
- Main checkout of `/Users/quentin/Desktop/Soma/Soma_Tools/ViaForm`, branch `fusion-layout`. No worktree, never switch branch, never `git add -A` or `git add .`.
- Commit only your own paths: `git add <paths>` then `git commit -m "<message>" -- <paths>`. Other sessions edit this checkout at the same time.
- Shared files take one-line registration edits only, each committed immediately on its own: `bridge/src/lib.rs`, `bridge/Cargo.toml`, root `Cargo.toml`, `apple/project.yml`, `apple/Desk/ProjectWindow.swift`. This plan treats `bridge/include/module.modulemap`, `bridge/tests/smoke.rs`, `apple/Desk/DeskCommands.swift`, `apple/Touch/TouchRootView.swift`, `apple/Shared/Flow/ProjectFiles.swift` and `apple/Shared/Model/SelfTest.swift` the same way (lots A1 to A3 edit them in parallel).
- Commit messages: plain English sentences, the style of `git log --oneline -20` (no `feat:` prefixes).
- Crate licence `MIT OR Apache-2.0` (`license = "MIT OR Apache-2.0"` in `drawing/Cargo.toml`, as `pcb/` and `kin/`); every dependency permissive (check with `cargo tree -p viaform-drawing -f '{p} {l}'`).
- Every user action is a schema'd command (id plus JSON params, listed by `commands` with its params text). No geometry logic in Swift.
- Mac and iPad ship together: no milestone is done until both apps have its UI and the self test passes on both.
- Mac follows Fusion's Drawing workspace (`docs/research/cad-ui/fusion-desktop.md` section 2.10); iPad follows Shapr3D's grammar (tool column, parameter cards, Pencil), SF Symbols and ViaForm names only, no copied icons.
- Errors are atomic: a failing command leaves the drawing unchanged and answers `{"error", "code"}`; the Swift dialog shows the message in its `InlineError`.
- An orphan dimension or balloon turns red and is listed in "Review"; it is never deleted silently.
- Long work (hidden lines on a big part) runs off the main thread with progress and cancel (Stop button and Command-.).
- `cargo test --workspace --exclude viaform-node` stays green at every commit.
- Units: model millimetres, paper millimetres, degrees in the JSON; PDF points only inside the PDF writer.
- Docs and comments plain English.

## Review Focus

1. **A design edit that renames or splits a dimensioned edge** (fillet on that edge, a feature suppressed, a body without exact history whose names are "unverified"): the dimension must turn orphan (red, listed), never silently jump to another edge. Test in Task 20 (`fillet_on_dimensioned_edge_orphans_it`, `unverified_name_is_flagged`).
2. **Bodies placed through component occurrences** (an assembly drawing, a moved component): views must draw bodies where the world puts them, and dimensions must measure placed geometry. Test in Task 3 (`occurrence_body_is_drawn_where_the_world_puts_it`).
3. **Freeform faces** (spline surfaces, variable blends on the HandKit palm) that `geom::hlr` reports as unsupported or uncertain: lines must still be drawn, classified by the mesh ray fallback, never dropped. Test in Task 11 (`freeform_face_lines_are_resolved_not_dropped`).
4. **Big or slow parts and cancel:** a hidden-line job on the HandKit palm must report progress, stop within one second of cancel and leave the last good views in place. Test in Task 12 (`cancel_keeps_previous_views`).
5. **Text the PDF cannot encode** (a title with characters outside WinAnsi, e.g. CJK) and special symbols (diameter, depth, counterbore): symbols are drawn as strokes everywhere; other unencodable text fails the export with a message naming the character, never writes `?`. Test in Task 5 (`pdf_refuses_text_outside_winansi_by_name`).

---

## Decisions made in this plan

**D1. Reuse SolidCraft's geometry layer, do not reimplement it.** The spec says the engine only has a flat DXF export. The submodule at `engines/solidcraft` in fact ships (MIT OR Apache-2.0, crate `solidcraft-geom`, layer L0):
`geom::hlr::{prepare, hidden_lines, View, Placement, Options, Drawing, Line, Piece, Visibility, Source}` (exact orthographic hidden lines for planes, cylinders, cones, spheres, tori; freeform faces reported, see `engines/solidcraft/docs/drawing-hlr.md`), `geom::drawing_sheet::{Sheet, DrawingBorderProfile::iso, SheetLayout}` (ISO 216 A0-A5, ANSI A-F, ISO 5457 borders), `geom::title_block::{TitleBlock, Cell}`, `geom::drawing_view::{Scale, Scale::fit, NamedView, basis_looking, ViewFrame}` (ISO 5455 scales), `kernel::ops::{half_space, boolean, BoolOp}`, `kernel::build::{box_solid, extrude}`, `io::{write_dxf_drawing, DxfLayer, DxfLinetype, DxfEntity, DxfShape}`. All are reachable through `solidcraft_engine::{geom, kernel, io, doc}` re-exports (`engines/solidcraft/crates/engine/src/lib.rs:55-62`). `drawing/` depends on `solidcraft-engine` (workspace dep) and adds nothing to the engine.

**D2. No upstream SolidCraft PR is needed (zero contact with track B).** Exact edges are read in process, not through a command: `session.world_state()?.bodies` gives `ModelBody { name, body, .. }`; `body.record()` (`kernel/src/body.rs:538`) is the exact `solidcore_record::brep::Brep` (`edges[i].curve`: `Line`, `Circle`, `Ellipse`, `Spline`, ...); `solidcraft_doc::naming::edge_names(&ModelBody)` (`doc/src/naming.rs:1002`) gives persistent edge names in the same index order (`kernel/src/history.rs` header: record order = mesh edge order); `ModelBody::mesh()` gives the occlusion mesh; `Session::body_visible(name)` filters hidden bodies. The contingency, only if Task 3's tests show records are not placed or names not aligned, is in the appendix.

**D3. Exact first, mesh second.** Hidden lines come from `geom::hlr` (exact curves, rays against trimmed faces). Pieces it marks `Uncertain` and silhouettes of unsupported faces are classified by the spec's method: occlusion against the body mesh with rays batched per segment, inside `drawing/src/hidden.rs`. This honours SolidCraft's rule that model decisions use exact geometry and the spec's mesh occlusion where exact is missing.

**D4. PDF: a hand-written minimal writer, not a crate.** The drawing PDF needs a tiny subset of ISO 32000-1: one page per sheet, `MediaBox`, line width, dash, stroke and fill of lines and cubic Béziers, and Helvetica (one of the standard 14 fonts, `WinAnsiEncoding`, nothing embedded). Hand-writing it (about 300 lines in `drawing/src/pdf.rs`) gives byte-identical output for the same drawing (no dates, no random `/ID`, fixed object order), which A5's `manifest.json` fingerprints need; keeps the licence trivially clean; adds no dependency (`miniz_oxide`, already in `Cargo.lock`, compresses content streams). `lopdf` (MIT) is a dev-dependency only, to read the file back in tests. `printpdf` and `pdf-writer` were considered: both are permissive and good, but they bring font and layout machinery the drawing does not use, and their output stability across versions would become a reproducibility dependency.

**D5. DXF through SolidCraft's writer.** `io::write_dxf_drawing(&[DxfLayer], &[DxfEntity])` already writes layers, linetypes `Continuous`, `Hidden`, `Dashed`, exact arcs, ellipses, splines and text. Layers by line type: `VISIBLE`, `HIDDEN`, `CENTER` (linetype `Dashed`, the writer has no centre linetype), `HATCH`, `DIM`, `TEXT`, `BORDER`, `TITLE`, `SECTION`, `ORPHAN` (colour 1, red).

**D6. Drawing is a document mode, not a tenth pipeline stage.** `Workspace` (`apple/Shared/Flow/Workspace.swift`) holds the nine pipeline stages tied to the core flow graph and Command-1 to Command-9. Fusion opens a drawing from File > New Drawing > From Design as its own document; Shapr3D offers Create Drawing on a body selection. So the Mac opens the Drawing workspace from the File menu and draws it over the project window's detail column; the iPad opens it from a Create Drawing verb in the selection column. Registration is one line in each host.

**D7. Text metrics and symbols are the crate's.** `drawing/src/font.rs` carries Helvetica advance widths (Adobe Core 14 AFM metrics, freely usable) for the WinAnsi set, so layout (dimension text, title block fitting) is computed once. Swift draws text with the system `Helvetica`. Diameter, depth, counterbore, countersink and square symbols are stroke glyphs in `drawing/src/symbols.rs`, identical on screen, in PDF and in DXF.

**D8. Storage is additive.** `drawings/<id>.json` sits beside `assembly.json` in the `.viaform` zip, written the way `core/src/asm/store.rs` writes `assembly.json` (copy every other entry raw, rename into place). An older app ignores the entry, so `FORMAT_VERSION` (`core/src/project.rs:12`) does not move. `core::project::save` rewrites the zip with three entries only, so drawings are written again after every project save, as `FlowFile.write` already is (`apple/Shared/Flow/ProjectFiles.swift:126`).

**D9. Line styles (ISO 128, paper mm).** Visible `width 0.5`; hidden `width 0.25, dash [3.0, 0.75]`; centre `width 0.25, dash [6.0, 0.75, 0.125, 0.75]`; dimension, hatch, thread `width 0.25`; section line ends `width 0.7`; border `0.7`; orphan colour red `#E5322D`. Precision: chord tolerance `0.01` paper mm (`Options` and `CurveAccuracy` scaled by the view scale).

---

## File Structure

```
drawing/                         new crate viaform-drawing, MIT OR Apache-2.0
  Cargo.toml
  CLEANROOM.md                   sources consulted (standards, SolidCraft API, PDF and DXF references)
  data/iso286.json               IT grades and fundamental deviations, 0 to 500 mm
  src/lib.rs                     module list, `call` facade, `commands()`
  src/error.rs                   DrawError {code, message}, Result
  src/model.rs                   Drawing, Sheet, View, Dim, Ref, Tol, Table, Balloon (viaform-drawing/1), validate, ids
  src/engine.rs                  Draw: document + undo/redo + view cache; dispatch of every command
  src/commands.rs                command table: id, title, params text
  src/source.rs                  the only file that touches Session: BodySet from the design
  src/sheet.rs                   paper sizes, border, title block, projection symbol, into the scene
  src/scene.rs                   Scene, Item, Layer, Style: the paper primitives
  src/views.rs                   base, projected, iso: orientation, first/third angle, scale fit, frames
  src/hidden.rs                  hlr wrapper, uncertain resolution by mesh rays, styles, threads
  src/job.rs                     background update job: progress, cancel, Send inputs
  src/section.rs                 planar and stepped sections, hatching, section line and label
  src/detail.rs                  detail and partial views (2D clip)
  src/refs.rs                    Ref resolution by persistent name, exact edge geometry, pick
  src/dims.rs                    linear, aligned, angular, radius, diameter, ordinate, chain; layout
  src/tolerance.rs               ISO 286 lookup and tolerance text
  src/annot.rs                   centre marks, centrelines, hole callouts, notes
  src/bom.rs                     BOM table and balloons
  src/font.rs                    Helvetica widths
  src/symbols.rs                 stroke glyphs for drawing symbols
  src/pdf.rs                     minimal PDF writer
  src/dxf.rs                     scene to DxfEntity on layers
  src/store.rs                   drawings/<id>.json inside the .viaform
  tests/fixtures.rs              shared Session builders (box, plate with holes, shaft)
  tests/sheet_views.rs           M1
  tests/hidden_lines.rs          M2
  tests/sections.rs              M3
  tests/dimensions.rs            M4
  tests/bom.rs                   M5
  tests/export.rs                PDF and DXF read back
bridge/src/drawing.rs            VfDrawing handle, vf_drawing_* (C ABI), job handle
bridge/include/viaform_drawing.h header
apple/Shared/Drawing/DrawingEngine.swift   vf_drawing_* wrapper
apple/Shared/Drawing/DrawingModel.swift    @Observable state, registry per design, jobs, revision sync
apple/Shared/Drawing/DrawingTools.swift    pure click-to-command state machines (testable)
apple/Shared/Drawing/SheetCanvas.swift     Canvas renderer, zoom and pan, pick
apple/Shared/Drawing/DrawingFile.swift     save and open with the project
apple/Shared/Drawing/DrawingSelfTest.swift checks for --selftest
apple/Desk/DeskDrawingWorkspace.swift      Mac: ribbon DRAWING | MANAGE, browser, sheet strip, dialogs, Review
apple/Touch/TouchDrawingWorkspace.swift    iPad: tool column, cards, Pencil
```

Shared one-line edits: root `Cargo.toml` (member, workspace dep), `bridge/Cargo.toml` (dep), `bridge/src/lib.rs` (`mod drawing;`), `bridge/include/module.modulemap` (header), `bridge/tests/smoke.rs` (one test fn plus externs), `apple/Desk/ProjectWindow.swift` (host overlay), `apple/Desk/DeskCommands.swift` (File menu item), `apple/Touch/TouchRootView.swift` (host overlay, Create Drawing verb), `apple/Shared/Flow/ProjectFiles.swift` (save and open hooks), `apple/Shared/Model/SelfTest.swift` (checks line). `apple/project.yml` needs no edit: its targets source the whole `Shared`, `Desk` and `Touch` folders; run `cd apple && xcodegen generate` after adding files.

**Command surface** (ids are final; `commands` lists them with params text, Task 1 fixes the table):
`drawing.new`, `drawing.get`, `drawing.settings`, `undo`, `redo`, `commands`, `update`, `orphans`,
`sheet.add`, `sheet.edit`, `sheet.delete`, `sheet.title`, `sheet.scene`, `sheet.pick`,
`view.base`, `view.projected`, `view.section`, `view.detail`, `view.partial`, `view.move`, `view.edit`, `view.delete`,
`dim.add`, `dim.edit`, `dim.move`, `dim.delete`, `dim.reattach`,
`annot.center_mark`, `annot.centerline`, `annot.hole_callout`, `annot.text`, `annot.delete`,
`table.bom`, `table.edit`, `balloon.add`, `balloon.renumber`,
`export.pdf`, `export.dxf`, `save`, `open`, `list`.

**Build and run commands used by every task:**
- Rust: `cargo test -p viaform-drawing --test <file> <name>`; full: `cargo test --workspace --exclude viaform-node`.
- Bridge for Apple: `scripts/build-bridge.sh`.
- Mac: `cd apple && xcodegen generate && xcodebuild -project ViaForm.xcodeproj -scheme ViaForm-macOS -configuration Debug -derivedDataPath ../target/xcode build`, then `../target/xcode/Build/Products/Debug/ViaForm.app/Contents/MacOS/ViaForm --selftest` (exit 0 = all checks pass).
- iPad: `xcodebuild -project ViaForm.xcodeproj -scheme ViaForm-iOS -destination 'platform=iOS Simulator,name=iPad Pro 13-inch (M5)' -derivedDataPath ../target/xcode build`, `xcrun simctl install booted ../target/xcode/Build/Products/Debug-iphonesimulator/ViaForm.app`, `xcrun simctl launch --console booted me.somalabs.viaform --selftest`.

---

## Milestone M1: sheet and views (usable alone: a sheet with title block and orthographic and iso views, exported to PDF and DXF, on Mac and iPad)

### Task 1: Crate, document model and command facade

**Files:**
- Create: `drawing/Cargo.toml`, `drawing/CLEANROOM.md`, `drawing/src/lib.rs`, `drawing/src/error.rs`, `drawing/src/model.rs`, `drawing/src/engine.rs`, `drawing/src/commands.rs`, `drawing/tests/sheet_views.rs`
- Modify (shared, one line each, own commit): root `Cargo.toml` members list gets `"drawing"`; `[workspace.dependencies]` gets `viaform-drawing = { path = "drawing" }`

**Interfaces:**
- Produces:
  - `pub struct DrawError { pub code: String, pub message: String }`, `pub type Result<T> = std::result::Result<T, DrawError>`; codes `invalid_params`, `not_found`, `format`, `geometry`, `io`, `cancelled`.
  - `pub struct Drawing { format: String /* "viaform-drawing/1" */, id: String, name: String, standard: Standard /* Iso|Ansi */, projection: Projection /* First|Third */, units: Units /* Mm|In */, sheets: Vec<Sheet>, next_id: u64 }` with `Drawing::from_json(&Value) -> Result<Drawing>` (refuses a newer format by name), `to_json(&self) -> Value` (same bytes each save, maps sorted), `validate(&self) -> Result<()>` (every reference resolves, 1 to 200 sheets, names 1 to 256 bytes).
  - `pub struct Sheet { id, name, size: SheetSize, orientation: Orientation, scale: String /* "1:1" */, title: BTreeMap<String,String>, views: Vec<View>, dims: Vec<Dim>, annots: Vec<Annot>, tables: Vec<Table>, balloons: Vec<Balloon> }`; `pub enum SheetSize { A4, A3, A2, A1, A0, AnsiA, AnsiB, AnsiC, AnsiD, AnsiE }` serialised `"A4"`, `"ANSI-A"`.
  - `pub struct View { id, kind: ViewKind, parent: Option<String>, bodies: Vec<String>, orientation: Orientation3 /* front|back|top|bottom|left|right|iso_* | {dir:[f64;3], up:[f64;3]} */, scale: Option<String>, at: [f64;2], style: ViewStyle { hidden: bool, tangent: bool, threads: bool }, label: Option<String>, section: Option<SectionDef>, detail: Option<DetailDef>, partial: Option<Vec<[f64;2]>> }`; `ViewKind { Base, Projected, Section, Detail }`.
  - `Dim`, `Ref`, `Tol`, `Annot`, `Table`, `Balloon`: declared here with the fields of Tasks 13, 17 to 24 (serde only, logic later), so the format is fixed once.
  - `pub struct Draw { pub doc: Drawing, .. }` with `Draw::new() -> Draw`, `Draw::call(&mut self, cad: Option<&mut solidcraft_engine::Session>, op: &str, p: &Value) -> Result<Value>`; every editing op snapshots `doc` for `undo`/`redo` (bounded at 200), failing ops restore it.
  - `pub fn commands() -> Value` (`[{id, title, params}]`), `pub fn call(d: &mut Draw, cad: Option<&mut Session>, op: &str, p: &Value) -> Value` answering `{"ok": ..}` or `{"error": message, "code": code}` (the `kin::call` shape).

- [ ] **Step 1: Write the failing tests** in `drawing/tests/sheet_views.rs`:

```rust
#[test] fn new_drawing_has_one_a3_sheet_and_round_trips() {
    let mut d = Draw::new();
    let r = d.call(None, "drawing.new", &json!({"name": "Palm", "size": "A3", "orientation": "landscape", "standard": "iso", "projection": "first"})).unwrap();
    assert_eq!(r["drawing"]["sheets"].as_array().unwrap().len(), 1);
    let text = d.doc.to_json().to_string();
    assert_eq!(Drawing::from_json(&serde_json::from_str(&text).unwrap()).unwrap().to_json().to_string(), text);
}
#[test] fn newer_format_is_refused_by_name() { /* format "viaform-drawing/2" -> Err code "format", message contains "newer" */ }
#[test] fn failing_command_leaves_document_unchanged() { /* sheet.edit with size "B7" -> error; doc JSON identical before/after */ }
#[test] fn undo_redo_restore_documents() { /* sheet.add, undo -> 1 sheet, redo -> 2 */ }
#[test] fn every_command_is_listed_with_params() { /* commands() ids == the Command surface list above, each params non-empty */ }
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p viaform-drawing --test sheet_views`
Expected: FAIL to compile (crate does not exist).

- [ ] **Step 3: Create the crate.** `drawing/Cargo.toml`: name `viaform-drawing`, description "Associative 2D drawings of the open design: sheets, views, hidden lines, sections, dimensions, BOM, PDF and DXF", `version.workspace`, `edition.workspace`, `license = "MIT OR Apache-2.0"`, `publish = false`; deps `serde.workspace`, `serde_json.workspace`, `solidcraft-engine.workspace`, `solidcore-record = { git = "https://github.com/tangency-labs/solidcore", rev = "f5e8e9a29e0c9b7cf6c4040a5bc8878382b3c62f" }` (the rev pinned in `engines/solidcraft/Cargo.toml:41`, so one copy in the graph), `zip = { version = "9", default-features = false, features = ["deflate"] }`, `miniz_oxide = "0.9"`; dev-dep `lopdf = "0.38"` (check the current version with `cargo info lopdf`, MIT). `CLEANROOM.md` in the `pcb/CLEANROOM.md` shape: sources = SolidCraft public API used as a library (MIT OR Apache-2.0), general knowledge of ISO 128, 129-1, 286-1, 5455, 5456-2, 5457, 6410, 7200, 7083 and ASME Y14.1/Y14.5 public summaries, ISO 32000-1 (Adobe public PDF reference), Autodesk's public DXF reference, Adobe Core 14 AFM metrics; no commercial CAD code read or driven. Commands go through one `match` in `engine.rs`; `commands.rs` holds `const COMMANDS: &[(&str, &str, &str)]` (id, title, params).

- [ ] **Step 4: Run the tests**

Run: `cargo test -p viaform-drawing --test sheet_views`
Expected: PASS (5 tests).

- [ ] **Step 5: Register the crate (shared file, own commit)**

```bash
git add drawing/Cargo.toml drawing/CLEANROOM.md drawing/src drawing/tests/sheet_views.rs
git commit -m "Drawing crate: the viaform-drawing/1 document, its commands with undo and redo, MIT or Apache licensed" -- drawing/Cargo.toml drawing/CLEANROOM.md drawing/src drawing/tests/sheet_views.rs
# then the two registration lines in root Cargo.toml, alone:
git commit -m "Workspace builds the drawing crate" -- Cargo.toml
```

`Cargo.lock` changes with the new crate: commit it with the registration only if `git diff Cargo.lock` shows nothing but the drawing crate and its deps; if other sessions' lock changes are present, leave the lock uncommitted and say so in the task report.

### Task 2: Sheets, title block and the paper scene

**Files:**
- Create: `drawing/src/scene.rs`, `drawing/src/sheet.rs`, `drawing/src/font.rs`, `drawing/src/symbols.rs`
- Test: `drawing/tests/sheet_views.rs`

**Interfaces:**
- Consumes: `Sheet`, `SheetSize`, `Drawing` (Task 1); `solidcraft_engine::geom::drawing_sheet::{Sheet as GSheet, DrawingBorderProfile}`, `geom::title_block::TitleBlock`.
- Produces:
  - `pub struct Scene { pub size_mm: [f64;2], pub items: Vec<Item>, pub views: Vec<ViewBox>, pub orphans: Vec<String> }`, `pub struct ViewBox { id: String, bbox: [f64;4] }`.
  - `pub enum Item { Path { layer: Layer, segs: Vec<Seg>, closed: bool, owner: Owner }, Fill { layer: Layer, rings: Vec<Vec<[f64;2]>>, owner: Owner }, Text { layer: Layer, at: [f64;2], height: f64, angle_deg: f64, anchor: Anchor, text: String, owner: Owner } }`; `pub enum Seg { Line([f64;2],[f64;2]), Arc { c: [f64;2], r: f64, a0: f64, a1: f64 }, Cubic([f64;2],[f64;2],[f64;2],[f64;2]) }`; `pub enum Layer { Visible, Hidden, Center, Hatch, Dim, Text, Border, Title, Section, Thread, Orphan }` with `Layer::style() -> Style { width_mm: f64, dash_mm: &'static [f64] }` holding D9's values; `pub enum Owner { Sheet, View(String), Dim(String), Annot(String), Table(String), Balloon(String) }` (pick and highlight use it).
  - `pub fn sheet_scene(d: &Drawing, sheet: &Sheet) -> Result<Scene>` (border, zone labels, title block filled from `sheet.title` plus computed Scale, Sheet n/N, projection symbol).
  - `pub fn text_width(text: &str, height_mm: f64) -> f64` (`font.rs`), `pub fn glyph(sym: Symbol, at: [f64;2], height: f64) -> Vec<Seg>` with `Symbol { Diameter, Depth, Counterbore, Countersink, Square, Degree, PlusMinus }`.
  - Title block fields (keys of `sheet.title`): `title`, `number`, `revision`, `drawn_by`, `date`, `checked_by`, `material`, `mass`, `company`; ViaForm's own cell layout (ISO 7200 field set), not a copy of any product's block.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn sheet_sizes_match_iso_216_and_ansi() { /* A4 landscape 297x210, A0 1189x841, ANSI-A 279.4x215.9, ANSI-E 1117.6x863.6 (scene.size_mm) */ }
#[test] fn border_sits_inside_iso_margins() { /* a Border path bbox == [10,10,287,200] on A4 landscape */ }
#[test] fn title_block_shows_fields_scale_and_sheet_count() { /* Text items include "Palm", "1:1", "1/2" when two sheets */ }
#[test] fn projection_symbol_follows_the_drawing() { /* first vs third angle: the symbol's circle sits right vs left of the cone (compare x of the Arc centre to the Line bbox) */ }
#[test] fn helvetica_width_is_known() { /* text_width("H", 10.0) == 7.22 (722 units / 1000 * 10) */ }
#[test] fn sheet_edit_rejects_unknown_size() { /* "B7" -> invalid_params, message lists the allowed sizes */ }
```

- [ ] **Step 2: Run them to see them fail** (`cargo test -p viaform-drawing --test sheet_views`; FAIL: `sheet_scene` not found).
- [ ] **Step 3: Implement** `sheet_scene` on `DrawingBorderProfile::iso().layout(..)` and `TitleBlock::layout(..)`; map `SheetSize` to `drawing_sheet` sizes (only the ten listed; A5, Letter, Legal and ANSI F stay out, per the spec). Wire `sheet.add`, `sheet.edit`, `sheet.delete` (refuses the last sheet), `sheet.title`, `sheet.scene` (answers the `Scene` as JSON).
- [ ] **Step 4: Run the tests** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/scene.rs drawing/src/sheet.rs drawing/src/font.rs drawing/src/symbols.rs` then `git commit -m "Drawing sheets: ISO and ANSI sizes, ISO 5457 border, title block with scale, sheet count and projection symbol" -- drawing/src drawing/tests/sheet_views.rs`

### Task 3: Reading the design (the only Session contact)

**Files:**
- Create: `drawing/src/source.rs`, `drawing/tests/fixtures.rs`
- Test: `drawing/tests/sheet_views.rs`

**Interfaces:**
- Consumes: `solidcraft_engine::Session` (`world_state()`, `body_visible()`), `doc::naming::edge_names`, `doc::ModelBody::mesh()`, `kernel::Body::record()`.
- Produces:
  - `pub struct BodySrc { pub name: String, pub record: solidcore_record::brep::Brep, pub edge_names: Vec<String>, pub exact_names: bool, pub mesh: std::sync::Arc<solidcraft_engine::geom::Mesh>, pub placement: geom::hlr::Placement }` (Send + Clone).
  - `pub struct BodySet { pub bodies: Vec<BodySrc>, pub revision: u64 }`; `pub fn read(cad: &Session, wanted: &[String], revision: u64) -> Result<BodySet>` (empty `wanted` = every visible body; an unknown name is `not_found` naming it; a mesh body with an empty record is skipped and reported in `BodySet::skipped`).
  - `exact_names` is false when `doc::naming::face_name_exact` is false for any face of the body (names then marked unverified for Task 20).
  - `tests/fixtures.rs`: `pub fn box_part() -> Session` (`solid.box` 30 x 20 x 10, `body_name: "Block"`), `pub fn plate_with_holes() -> Session` (80 x 50 x 6 plate, corner at the origin, two `solid.hole` of 6.6 mm through at (15, 25) and (65, 25), one M6x1 threaded 10 deep at (40, 35), so holes sit on two rows), `pub fn shaft() -> Session` (`solid.cylinder` r 10 h 60 on the plate's axis), `pub fn moved_component() -> Session` (the box made a component and moved by `[100, 0, 0]` with the component commands listed by `sc_commands`).

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn box_reads_twelve_named_edges() { let s = fixtures::box_part(); let b = source::read(&s, &[], 1).unwrap();
    assert_eq!(b.bodies.len(), 1); assert_eq!(b.bodies[0].record.edges.len(), 12);
    assert_eq!(b.bodies[0].edge_names.len(), 12); assert!(b.bodies[0].edge_names.iter().all(|n| n.contains('|'))); }
#[test] fn names_follow_record_order() { /* for each i, the mesh edge i polyline endpoints lie on record edge i's curve within 1e-6 */ }
#[test] fn hidden_body_is_left_out() { /* body.hide (or the visibility command sc_commands lists) then read(&[]) -> 0 bodies */ }
#[test] fn unknown_body_is_named() { /* read(&["Nope"]) -> not_found, message contains "Nope" */ }
#[test] fn occurrence_body_is_drawn_where_the_world_puts_it() { /* moved_component: every record vertex x in [100,130] (records placed), or placement.translation.x == 100 when the record stays local: pin which one holds, then keep it */ }
```

- [ ] **Step 2: Run them to see them fail** (`cargo test -p viaform-drawing --test sheet_views box_reads`).
- [ ] **Step 3: Implement `read`.** `Placement` is identity when `world_state` bodies carry placed records; otherwise built from `ModelBody::source_transform`. If `names_follow_record_order` fails, stop and apply the appendix contingency before going on.
- [ ] **Step 4: Run the tests** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/source.rs drawing/tests/fixtures.rs` then `git commit -m "Drawing reads the design in process: exact B-rep records, persistent edge names and meshes of the visible bodies" -- drawing/src/source.rs drawing/src/lib.rs drawing/tests/fixtures.rs drawing/tests/sheet_views.rs`

### Task 4: Base, projected and isometric views

**Files:**
- Create: `drawing/src/views.rs`, `drawing/src/hidden.rs` (visible lines only in this task)
- Modify: `drawing/src/engine.rs` (view commands, cache)
- Test: `drawing/tests/sheet_views.rs`

**Interfaces:**
- Consumes: `BodySet` (Task 3), `Scene`, `Item`, `Layer` (Task 2), `geom::hlr::{prepare, hidden_lines, View as HView, Options}`, `geom::drawing_view::{Scale, NamedView}`.
- Produces:
  - `pub fn view_basis(o: &Orientation3) -> Result<HView>`; `pub fn projected_orientation(parent: &Orientation3, dir: Dir4 /* above|below|left|right|diagonal(corner) */, p: Projection) -> Orientation3` (first angle: the view from the left is placed on the right; third angle: on the left; a diagonal placement gives the iso view of that corner).
  - `pub struct ViewLines { pub view: String, pub lines: Vec<Line2> }`, `pub struct Line2 { pub layer: Layer, pub segs: Vec<Seg>, pub body: usize, pub edge: Option<usize> }` (paper mm, after the frame).
  - `pub fn compute_view(v: &View, set: &BodySet, scale: &Scale, cancel: &dyn Fn() -> bool) -> Result<ViewLines>`.
  - `Draw` keeps `cache: BTreeMap<String /*view id*/, (u64 /*revision*/, ViewLines)>`; `update {revision}` recomputes views whose revision differs; `sheet.scene` appends cached view lines.
  - Commands: `view.base {sheet, bodies?, orientation, scale?, at, style?}` (scale `None` = `Scale::fit` into 60 percent of the drawing area when it is the first view, else the sheet scale), `view.projected {parent, at}` (direction from `at` relative to the parent: within 30 degrees of horizontal or vertical = orthographic, else diagonal iso), `view.move {view, at}` (projected children keep alignment with their parent along their axis), `view.edit {view, scale?, style?, orientation?}`, `view.delete {view, with_children?}` (refused with children unless `with_children: true`).

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn front_view_of_box_is_a_30_by_10_rectangle() { /* view.base front scale 1:1 at [100,100]; Visible lines bbox width 30.0, height 10.0 within 1e-6; 4 lines after merging collinear duplicates */ }
#[test] fn scale_halves_the_view() { /* scale "1:2" -> bbox 15 x 5 */ }
#[test] fn first_angle_puts_left_view_on_the_right() { /* view.projected at parent.x + 80 gives orientation left under first angle, right under third */ }
#[test] fn diagonal_projection_is_isometric() { /* view.projected at [+60,+60] -> orientation iso_*; bbox aspect matches the iso projection of 30x20x10 within 1e-6 */ }
#[test] fn moving_base_drags_aligned_children() { /* view.move base dx=10 -> child above moves dx=10, keeps its y */ }
#[test] fn deleting_a_parent_with_children_needs_consent() { /* view.delete base -> error code invalid_params naming the children; with_children:true -> 0 views */ }
#[test] fn first_view_fits_the_sheet() { /* plate 80x50 on A4 with no scale -> chosen scale is an ISO 5455 preset and bbox fits 60 percent of drawing area */ }
```

- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement.** `hidden.rs` in this task: `prepare` each `BodySrc.record` once per revision (keep `Prepared` in the cache), `hidden_lines(..)`, keep pieces with `Visibility::Visible && !covered`; map `Seg2` to `Seg` through the view frame (`ViewFrame::paper_map`). Tangent edges are skipped unless `style.tangent`.
- [ ] **Step 4: Run the tests** (PASS).
- [ ] **Step 5: Commit**: `git commit -m "Drawing views: base, projected and isometric views of the design from exact edges, first or third angle, scale fit" -- drawing/src drawing/tests/sheet_views.rs` (after `git add drawing/src/views.rs drawing/src/hidden.rs`).

### Task 5: PDF and DXF export

**Files:**
- Create: `drawing/src/pdf.rs`, `drawing/src/dxf.rs`, `drawing/tests/export.rs`

**Interfaces:**
- Consumes: `Scene`, `Item`, `Layer::style()` (Task 2), `font.rs`, `symbols.rs`.
- Produces:
  - `pub fn write_pdf(scenes: &[(String /*sheet name*/, Scene)]) -> Result<Vec<u8>>`: PDF 1.7, one page per scene, `MediaBox [0 0 w h]` in points (`mm * 72 / 25.4`), content streams Flate-compressed with `miniz_oxide::deflate::compress_to_vec_zlib(.., 6)`, Helvetica as `/F1` (`/Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding`), no `/CreationDate`, no `/ID`, objects in a fixed order. Arcs written as cubic Béziers (at most 90 degrees each). Text outside WinAnsi: `Err(DrawError{code:"format"})` naming the first such character.
  - `pub fn write_dxf(scene: &Scene) -> Result<String>` through `solidcraft_engine::io::write_dxf_drawing` with D5's layers; fills become closed polylines on their layer.
  - Commands: `export.pdf {sheets?: [id], path?}` and `export.dxf {sheet, path?}`: with `path`, write atomically (temp file then rename) and answer `{path, bytes}`; without, answer base64 for PDF and text for DXF.

- [ ] **Step 1: Write the failing tests** in `drawing/tests/export.rs`:

```rust
#[test] fn pdf_has_one_page_per_sheet_with_iso_size() { /* lopdf::Document::load_mem: 2 pages; first MediaBox == [0,0,841.89,595.28] (A4 landscape) within 0.01 */ }
#[test] fn pdf_is_byte_identical_twice() { /* write_pdf twice == */ }
#[test] fn pdf_hidden_lines_use_the_dash_pattern() { /* decoded content stream contains the Visible width "1.417 w" (0.5 mm in pt, 3 decimals); from Task 11 on it also asserts the hidden dash "[8.504 2.126] 0 d" (3.0 and 0.75 mm) */ }
#[test] fn pdf_refuses_text_outside_winansi_by_name() { /* title "零件" -> Err code "format", message contains "零" */ }
#[test] fn dxf_reads_back_with_layers() { /* write_dxf -> text has "VISIBLE", "BORDER", "TITLE" layer tables; read back with SolidCraft's read_dxf (engines/solidcraft/crates/io/src/dxf.rs:59) gives as many line and arc entities as the scene's Visible segments */ }
#[test] fn export_with_path_is_atomic() { /* path in a temp dir: file exists, no leftover *.part; a path in a missing folder -> io error, nothing written */ }
#[test] fn qpdf_accepts_the_file_when_installed() { /* skip when `qpdf` is not on PATH; else `qpdf --check` exit 0 */ }
```

- [ ] **Step 2: Run them to see them fail** (`cargo test -p viaform-drawing --test export`).
- [ ] **Step 3: Implement `write_pdf` and `write_dxf`.** Numbers printed with at most 3 decimals, trailing zeros trimmed, so output is stable.
- [ ] **Step 4: Run the tests** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/pdf.rs drawing/src/dxf.rs drawing/tests/export.rs` then `git commit -m "Drawing export: a small deterministic PDF writer with one page per sheet, and DXF with a layer per line type" -- drawing/src drawing/tests/export.rs`

### Task 6: Bridge `vf_drawing_*` and header

**Files:**
- Create: `bridge/src/drawing.rs`, `bridge/include/viaform_drawing.h`
- Modify (shared, one line each, each its own immediate commit): `bridge/Cargo.toml` (`viaform-drawing.workspace = true`), `bridge/src/lib.rs` (`mod drawing;` in the sorted `mod` list after `mod bom;`), `bridge/include/module.modulemap` (`header "viaform_drawing.h"`), `bridge/tests/smoke.rs` (externs plus `drawing_handle_answers_json`)

**Interfaces:**
- Consumes: `viaform_drawing::{Draw, call, commands}`; bridge helpers `guard`, `out`, `text`, `ScSession` (`bridge/src/lib.rs`).
- Produces (C ABI, `viaform_drawing.h`):
  - `VfDrawing *vf_drawing_new(void);` `void vf_drawing_free(VfDrawing *);`
  - `char *vf_drawing_call(VfDrawing *h, ScSession *sc, const char *op, const char *params_json);` (`sc` may be null for ops that do not read the design; replies `{"ok": ..}` or `{"error", "code"}`, freed with `sc_string_free`), the `vf_asm_call` pattern in `bridge/src/asm.rs`.
  - `char *vf_drawing_commands(void);`
  - The header comment lists every op with its params, as `viaform_asm.h` does.

- [ ] **Step 1: Write the failing smoke test** in `bridge/tests/smoke.rs`: `drawing_handle_answers_json` makes a handle, calls `drawing.new` with null session, asserts `ok.drawing.sheets.len() == 1`, calls `view.base` with null session and asserts an `error` mentioning the design, frees it, and frees null.
- [ ] **Step 2: Run it to see it fail**: `cargo test -p viaform-ffi --test smoke drawing_handle_answers_json` (FAIL: unresolved symbol).
- [ ] **Step 3: Implement** `bridge/src/drawing.rs` on the `asm.rs` model (panics caught, null handles answered with `{"error": "no drawing"}`).
- [ ] **Step 4: Run** `cargo test -p viaform-ffi --test smoke` (PASS) and `scripts/build-bridge.sh` (builds the three Apple targets).
- [ ] **Step 5: Commit**, own files first, then each shared line alone:

```bash
git add bridge/src/drawing.rs bridge/include/viaform_drawing.h
git commit -m "Bridge: vf_drawing_call runs drawing commands against the open design" -- bridge/src/drawing.rs bridge/include/viaform_drawing.h
git commit -m "Bridge depends on the drawing crate" -- bridge/Cargo.toml
git commit -m "Bridge compiles the drawing module" -- bridge/src/lib.rs
git commit -m "Swift module map exports the drawing header" -- bridge/include/module.modulemap
git commit -m "Smoke test opens and frees a drawing handle" -- bridge/tests/smoke.rs
```

### Task 7: Drawings saved inside the project

**Files:**
- Create: `drawing/src/store.rs`, `apple/Shared/Drawing/DrawingFile.swift`
- Modify (shared, one line each): `apple/Shared/Flow/ProjectFiles.swift` (after `FlowFile.write` in `save`, `await DrawingFile.writeAll(into: url, design: c.design)`; after `FlowFile.read` in `open`, `await DrawingFile.readAll(from: url, design: c.design)`)
- Test: `drawing/tests/sheet_views.rs`

**Interfaces:**
- Produces: `pub fn write_into(path: &Path, d: &Drawing) -> Result<()>` (entry `drawings/<id>.json`, every other entry raw-copied, `.viaform-drw-part` then rename, the `core/src/asm/store.rs::write_into` pattern; refuses a file without `viaform.json`), `pub fn read_all(path: &Path) -> Result<Vec<Drawing>>`, `pub fn remove_from(path: &Path, id: &str) -> Result<()>`; commands `save {path}`, `open {path, id}`, `list {path}` (`[{id, name, sheets}]`).
- Swift: `enum DrawingFile { static func writeAll(into: URL, design: DesignModel) async; static func readAll(from: URL, design: DesignModel) async }` (off the main actor, errors to the drawing model's message).

- [ ] **Step 1: Write the failing tests**: `drawing_survives_save_and_keeps_other_entries` (zip with `viaform.json`, `assembly.json`; write; both entries still there byte for byte, drawing reads back equal), `not_a_project_is_refused`, `two_drawings_live_side_by_side`.
- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement `store.rs`** and the Swift file.
- [ ] **Step 4: Run the tests** (PASS).
- [ ] **Step 5: Commit** own files, then `git commit -m "Project save and open carry the drawings" -- apple/Shared/Flow/ProjectFiles.swift` alone.

### Task 8: Swift engine wrapper, model and sheet canvas (shared by Mac and iPad)

**Files:**
- Create: `apple/Shared/Drawing/DrawingEngine.swift`, `apple/Shared/Drawing/DrawingModel.swift`, `apple/Shared/Drawing/DrawingTools.swift`, `apple/Shared/Drawing/SheetCanvas.swift`, `apple/Shared/Drawing/DrawingSelfTest.swift`
- Modify (shared, one line): `apple/Shared/Model/SelfTest.swift` (`for (ok, what) in MainActor.assumeIsolated({ DrawingSelfTest.checks() }) { check(ok, what) }` beside the `BomSelfTest` line)

**Interfaces:**
- Consumes: `vf_drawing_new`, `vf_drawing_call`, `vf_drawing_free` (Task 6); `DesignModel.engine` session pointer and `DesignModel.snapshot.revision`; `RustFlow.take` (as in `AssembleEngine.swift`).
- Produces:
  - `final class DrawingEngine { func call(_ op: String, _ params: [String: Any] = [:], design: DesignModel?) throws -> [String: Any] }`.
  - `@Observable @MainActor final class DrawingModel { static func of(_ design: DesignModel) -> DrawingModel; var isOpen: Bool; var sheetID: String?; var scene: SheetScene?; var selection: Set<String>; var tool: DrawingTool; var message: String?; var orphans: [Orphan]; func open(bodies: [String] = []); func close(); func run(_ op: String, _ params: [String: Any]); func syncRevision() }` (registry keyed by `ObjectIdentifier(design)`, weak; `run` refreshes `scene` from `sheet.scene`; `syncRevision` calls `update {revision}` when the design's revision moved).
  - `struct SheetScene: Decodable` mirroring `Scene` (Task 2) field for field.
  - `enum DrawingTool: Equatable { case select, baseView, projectedView, sectionView, detailView, partialView, dimension(DimKind), centerMark, centerline, holeCallout, text, bomTable, balloon }` and `struct ToolMachine` (pure: `mutating func click(at: CGPoint /*paper mm*/, hit: PickHit?) -> ToolStep` where `ToolStep` is `.needMore(String /*hint*/)`, `.command(String, [String: Any])` or `.cancel`).
  - `struct SheetCanvas: View` (SwiftUI `Canvas`: paper, items by layer style, dash from `Layer` style, text in `Helvetica` at `height` mm, orphans red, selection tint; zoom by pinch or scroll and pan by drag with a `paperToView` affine; picks through `sheet.pick` in Task 17, plain bbox hit of `views` until then).

- [ ] **Step 1: Write the failing self test checks** in `DrawingSelfTest.checks()`: a `DesignModel` with `solid.box` 30 x 20 x 10; `DrawingModel.of(m).open()` makes an A3 drawing; `run("view.base", front at [120, 150])` gives a scene with one view box 30 x 10; `ToolMachine` for `.projectedView` turns one click right of the base into `view.projected`; `SheetScene` decodes the Rust JSON.
- [ ] **Step 2: Build and run** the Mac self test (commands in "Build and run"); expect FAIL (types missing, then checks false).
- [ ] **Step 3: Implement** the five files.
- [ ] **Step 4: Run** the Mac and iPad self tests: exit 0, the new lines print "ok".
- [ ] **Step 5: Commit** own files (`git add apple/Shared/Drawing`), then `git commit -m "Self test covers drawings" -- apple/Shared/Model/SelfTest.swift` alone.

### Task 9: Mac Drawing workspace (Fusion)

**Files:**
- Create: `apple/Desk/DeskDrawingWorkspace.swift`
- Modify (shared, one line each): `apple/Desk/ProjectWindow.swift` (on the detail `VStack`, `.overlay { DeskDrawingHost(design: model) }`), `apple/Desk/DeskCommands.swift` (in `CommandGroup(replacing: .newItem)`, `Button("New Drawing from Design") { if let d = desk?.design { DrawingModel.of(d).open() } }`)

**Interfaces:**
- Consumes: `DrawingModel`, `SheetCanvas`, `DrawingTool`, `ToolMachine` (Task 8); theme tokens `theme.fusion`, `FusionTokens`, `FusionTabs` (as `StageRibbon.swift` uses them); `ShaprControls` controls for dialogs.
- Produces: `struct DeskDrawingHost: View` (empty when `!isOpen`, else the workspace covering the detail column); the workspace = ribbon with tabs `DRAWING | MANAGE`, panels `CREATE` (Base View, Projected View, Section View, Detail View, Partial View), `MODIFY` (Move, Delete), `GEOMETRY` (Center Mark, Centerline), `DIMENSIONS` (Dimension, Ordinate, Chain, Hole Callout), `TEXT` (Text), `TABLES` (Table, Balloon), `EXPORT` (PDF, DXF); `CLOSE DRAWING` on the trailing edge; browser on the left (Document Settings: standard, projection, units; Sheets with their views); sheet strip at the bottom with `+`; Base View dialog (orientation, style hidden or tangent, scale, bodies) with `InlineError`; panels and dialogs that later milestones fill are shown disabled with their name, never hidden.

- [ ] **Step 1: Write the failing self test checks** (in `DrawingSelfTest`, `#if os(macOS)`): the ribbon model lists the seven panels in order; `DeskDrawingRibbon.panels(enabled:)` marks Section, Detail, Partial, Dimension and Table disabled before their milestones; the File menu item opens the model (`DrawingModel.of(m).isOpen`).
- [ ] **Step 2: Run** the Mac self test (FAIL).
- [ ] **Step 3: Implement** the workspace. Place Base View: dialog, then click on the sheet; Projected View: click around a selected view.
- [ ] **Step 4: Run** the Mac self test (PASS); launch the app, open a sample, File > New Drawing from Design, place a base view and two projected views, take a screenshot to `docs/screenshots/drawing-mac-m1.png`.
- [ ] **Step 5: Commit** own file and the screenshot; then `git commit -m "Project window hosts the Drawing workspace" -- apple/Desk/ProjectWindow.swift`; then `git commit -m "File menu opens a new drawing from the design" -- apple/Desk/DeskCommands.swift`.

### Task 10: iPad Drawing mode (Shapr3D grammar, Pencil)

**Files:**
- Create: `apple/Touch/TouchDrawingWorkspace.swift`
- Modify (shared, one line each): `apple/Touch/TouchRootView.swift` (`.overlay { TouchDrawingHost(design: model) }` on `stageView`; in the extras list next to `"stress"` and `"fly"`, `ContextAction(id: "drawing", title: String(localized: "Create Drawing"), symbol: "doc.richtext") { DrawingModel.of(model).open(bodies: Array(model.selectedBodies)) }`)

**Interfaces:**
- Consumes: Task 8 types; `TouchColumnRow`, `TouchInspectorCard` (Touch UI kit); `.pencilDoubleTapTogglesTool` pattern.
- Produces: `struct TouchDrawingHost: View`; the mode = left tool column (Search, Views group: Base, Projected, Section, Detail, Partial; Annotate group: Dimension, Center Mark, Centerline, Hole Callout, Text; Tables group: Table, Balloon; Export; Done), a parameter card on the right for the armed tool (Base View card: orientation chips, scale field with `TouchKeypad`, hidden and tangent switches), a sheet strip at the bottom; Pencil: a tap places, a drag moves a view, Pencil double tap returns to Select; a finger pans and pinches.

- [ ] **Step 1: Write the failing self test checks** (`#if os(iOS)`): the column items for the drawing mode in order; the Create Drawing extra appears when one body is selected and opens the model with that body.
- [ ] **Step 2: Run** the iPad self test (FAIL).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the iPad self test (PASS); screenshot from the simulator to `docs/screenshots/drawing-ipad-m1.png` (`xcrun simctl io booted screenshot`).
- [ ] **Step 5: Commit** own file and screenshot; then `git commit -m "iPad root view hosts the Drawing mode and offers Create Drawing on a body" -- apple/Touch/TouchRootView.swift`.

**M1 gate:** `cargo test --workspace --exclude viaform-node` green; Mac and iPad self tests exit 0; a PDF of the box drawing opens in Preview with the right page size.

---

## Milestone M2: hidden lines (usable alone: dashed hidden lines, optional tangent edges, cosmetic threads, computed in the background)

### Task 11: Hidden line styles and the mesh fallback for uncertain pieces

**Files:**
- Modify: `drawing/src/hidden.rs`
- Test: `drawing/tests/hidden_lines.rs` (create)

**Interfaces:**
- Consumes: `geom::hlr::{Piece, Visibility, Drawing::unsupported}`, `BodySrc.mesh`.
- Produces: `pub fn classify_uncertain(pieces: &mut [Line2Piece], set: &BodySet, view: &HView, eps_mm: f64)`: each uncertain piece is split into chunks of at most 0.5 paper mm, a ray batch per chunk is cast toward the viewer against every body's mesh triangles (BVH per body, built once per revision), a chunk is hidden when its midpoint ray hits a triangle nearer than the piece by more than `eps_mm` (0.01 paper mm scaled to model mm); `pub fn silhouettes_of_unsupported(..)` draws silhouettes of faces `hlr` lists as unsupported from the mesh (edges whose two triangles face opposite ways to the view). Hidden pieces go on `Layer::Hidden` when `style.hidden`, are dropped otherwise; `covered` pieces are never drawn; tangent edges (`Source::Edge { tangent: true }`) drawn thin on `Visible` only with `style.tangent`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn hole_through_plate_shows_dashed_in_front_view() { /* plate_with_holes, front view, style.hidden: 4 Hidden vertical lines (two per hole) of length 6.0 */ }
#[test] fn hidden_off_drops_hidden_lines() { /* style.hidden false -> 0 Hidden items */ }
#[test] fn tangent_edges_follow_the_style() { /* box with a 3 mm fillet on one vertical edge, top view: tangent:true adds 2 lines, false adds 0 */ }
#[test] fn freeform_face_lines_are_resolved_not_dropped() { /* a lofted or spline body (fixture loft from sc_commands); every hlr Uncertain piece ends Visible or Hidden; total drawn length within 2 percent of the mesh-only reference */ }
#[test] fn precision_is_in_paper_mm() { /* shaft r 10 at scale 1:1 and 5:1: max chord deviation of the drawn circle from r*scale <= 0.01 mm */ }
```

- [ ] **Step 2: Run them to see them fail** (`cargo test -p viaform-drawing --test hidden_lines`).
- [ ] **Step 3: Implement** in `hidden.rs`.
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/tests/hidden_lines.rs` then `git commit -m "Drawing hidden lines: dashed hidden edges, optional tangent edges, and uncertain pieces settled against the mesh" -- drawing/src/hidden.rs drawing/tests/hidden_lines.rs`

### Task 12: Cosmetic threads and the background update job (Rust and both apps)

**Files:**
- Create: `drawing/src/job.rs`
- Modify: `drawing/src/hidden.rs` (threads), `drawing/src/engine.rs` (`update` through the job), `bridge/src/drawing.rs`, `bridge/include/viaform_drawing.h`, `apple/Shared/Drawing/DrawingModel.swift`, `apple/Desk/DeskDrawingWorkspace.swift`, `apple/Touch/TouchDrawingWorkspace.swift`, `apple/Shared/Drawing/DrawingSelfTest.swift`
- Test: `drawing/tests/hidden_lines.rs`

**Interfaces:**
- Consumes: `world_state().threads` (`ThreadInfo { body, major_diameter, pitch, internal, axis_point, axis, start, end }`) read in `source.rs` into `BodySet::threads`.
- Produces:
  - Threads: per ISO 6410, a thin `Layer::Thread` line at the minor diameter (`major - 1.0825 * pitch` for internal and external ISO metric) along the threaded length in side views, and a three-quarter thin arc in end views.
  - `pub struct UpdateJob` (`Send`): `UpdateJob::start(set: BodySet, views: Vec<View>, sheet_scale: Scale) -> UpdateJob` (std thread), `poll(&self) -> JobPoll { done: u64, total: u64, label: String, finished: Option<Result<Vec<ViewLines>>> }`, `cancel(&self)` (an `AtomicBool` read by `hidden_lines`' cancel closure). `Draw::begin_update(cad, revision) -> Result<UpdateJob>` reads the design on the caller's thread (Session is not shared); `Draw::finish_update(lines)` swaps the cache only on success, so a cancelled or failed job keeps the last good views.
  - C ABI: `VfDrawingJob *vf_drawing_update_start(VfDrawing *, ScSession *, const char *params_json, char **error);` `char *vf_drawing_update_poll(VfDrawingJob *);` (`{done, total, label, finished?: {ok}|{error}}`) `void vf_drawing_update_cancel(VfDrawingJob *);` `char *vf_drawing_update_finish(VfDrawing *, VfDrawingJob *);` `void vf_drawing_update_free(VfDrawingJob *);` (the `vf_generate_*` pattern in `bridge/src/generate.rs`). The `Poll`/`cancel` shape matches `viaform_core::flow::Worker` so A5 can attach it to a `make.drawings` job.
  - Swift: `DrawingModel.syncRevision()` starts the job when the revision moved, polls it every 100 ms on a `Task`, shows "Updating views 3 of 7" in the workspace status, Stop button with `.keyboardShortcut(".", modifiers: .command)` on Mac, a Stop tile on iPad.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn threaded_hole_draws_thread_line() { /* plate_with_holes M6x1: one Thread circle arc of radius (6 - 1.0825)/2 * scale in the top view, 270 degrees */ }
#[test] fn job_reports_progress_and_finishes() { /* 3 views: poll until finished; done == total == 3 */ }
#[test] fn cancel_keeps_previous_views() { /* update once (rev 1), start rev 2, cancel at once: finished == Err(code cancelled) within 1 s; sheet.scene still shows rev 1 lines */ }
```

Swift self test: `syncRevision` after `solid.box` edit sets `isUpdating`, then clears it with views refreshed.

- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement** Rust, bridge, Swift.
- [ ] **Step 4: Run** `cargo test -p viaform-drawing --test hidden_lines`, `cargo test -p viaform-ffi --test smoke`, `scripts/build-bridge.sh`, Mac and iPad self tests (all PASS). Time the HandKit palm update on the Mac (`samples/` HandKit project, drawing with base, two projected and iso) and write the measured seconds in the task report.
- [ ] **Step 5: Commit**: `git add drawing/src/job.rs` then `git commit -m "Drawing views update in the background with progress and Stop, cosmetic threads drawn per ISO 6410" -- drawing/src bridge/src/drawing.rs bridge/include/viaform_drawing.h apple/Shared/Drawing apple/Desk/DeskDrawingWorkspace.swift apple/Touch/TouchDrawingWorkspace.swift drawing/tests/hidden_lines.rs`

**M2 gate:** as M1, plus the PDF of the plate shows dashed hidden holes (`pdf_hidden_lines_use_the_dash_pattern` now asserts the dash operator).

---

## Milestone M3: sections and details (usable alone)

### Task 13: Planar section views

**Files:**
- Create: `drawing/src/section.rs`, `drawing/tests/sections.rs`
- Modify: `drawing/src/engine.rs`, `drawing/src/views.rs`

**Interfaces:**
- Consumes: `kernel::ops::half_space(&Body, &Plane, positive) -> Result<(Option<Body>, Body)>`; `BodySet` (the section needs the kernel `Body`, so `BodySrc` gains `body: solidcraft_engine::kernel::Body`, cloned from `ModelBody.body`).
- Produces:
  - `pub struct SectionDef { pub line: Vec<[f64;2]> /* paper mm on the parent */, pub label: String /* "A" */, pub flip: bool }`.
  - `pub fn section_bodies(set: &BodySet, cut: &[Plane], keep: KeepRegion) -> Result<BodySet>` and `pub fn hatch(cut_faces: &[Vec<Vec<[f64;2]>>], angle_deg: f64, pitch_mm: f64) -> Vec<Seg>` (45 degrees, 2.5 mm pitch by default, alternating 45 and 135 degrees between adjacent bodies, even-odd scanline clipping against the cut-face loops).
  - Command `view.section {parent, line: [[x,y],[x,y]], label?, at, flip?}`: line of two points = planar section; the view looks along the line's normal in the parent, placed aligned like a projected view; parent shows the section line (thick ends `Layer::Section`, arrows, letters); the view label reads "A-A" under it; letters taken in order skipping I, O, Q.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn section_through_holes_hatches_material_only() { /* plate, line across both holes: hatch segments lie inside the plate outline and outside both 6.6 mm gaps (sample points) */ }
#[test] fn section_line_and_label_are_drawn() { /* parent has 2 Section paths with arrow Fills and Text "A" twice; view Text "A-A" */ }
#[test] fn adjacent_bodies_hatch_in_opposite_directions() { /* shaft inside plate: two hatch angle sets */ }
#[test] fn section_follows_a_design_change() { /* change hole diameter param, update: gap width follows */ }
#[test] fn line_missing_the_part_is_an_error() { /* line outside bbox -> geometry error "the section line does not cross the part" */ }
```

- [ ] **Step 2: Run them to see them fail** (`cargo test -p viaform-drawing --test sections`).
- [ ] **Step 3: Implement.** Cut faces are the faces of the kept body lying on the cut plane (within the record tolerance); their loops projected to paper give the hatch regions.
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/section.rs drawing/tests/sections.rs` then `git commit -m "Drawing section views: cut by a plane through the exact solid, hatched, with section line and A-A label" -- drawing/src drawing/tests/sections.rs`

### Task 14: Stepped sections (coupe brisée)

**Files:**
- Modify: `drawing/src/section.rs`
- Test: `drawing/tests/sections.rs`

**Interfaces:**
- Consumes: `kernel::build::extrude(&Plane, &[Region2], start, end)`, `kernel::ops::boolean(.., BoolOp::Intersect)`.
- Produces: `view.section` with `line` of 3 or more points = stepped section: the kept region is the polygon closed far behind the polyline (on the side away from `flip`), extruded through the part along the parent's view direction and intersected with each body; the cut faces of every segment are hatched with one pattern; the section line shows thick corners at each step.

- [ ] **Step 1: Write the failing tests**: `stepped_section_cuts_both_offset_holes` (plate_with_holes, top view, polyline (0, 25) to (30, 25) to (30, 35) to (80, 35): the 6.6 mm hole at (15, 25) and the threaded hole at (40, 35) both appear as gaps in one view), `stepped_line_with_a_backtrack_is_refused` (a polyline that turns back on itself: invalid_params naming the segment).
- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git commit -m "Drawing stepped sections: a section line with steps cuts through offset features in one view" -- drawing/src/section.rs drawing/tests/sections.rs`

### Task 15: Detail and partial views

**Files:**
- Create: `drawing/src/detail.rs`
- Modify: `drawing/src/engine.rs`
- Test: `drawing/tests/sections.rs`

**Interfaces:**
- Produces:
  - `pub struct DetailDef { pub centre: [f64;2] /* paper mm on parent */, pub radius_mm: f64, pub label: String }`; `pub fn clip_to_circle(lines: &[Line2], c: [f64;2], r: f64) -> Vec<Line2>`, `pub fn clip_to_polygon(lines: &[Line2], poly: &[[f64;2]]) -> Vec<Line2>` (exact for lines and arcs; cubic pieces split at crossings by bisection to 1e-6 mm).
  - `view.detail {parent, centre, radius_mm, scale, label?, at}`: the parent's lines recomputed at the detail's scale (so precision stays 0.01 paper mm), clipped to the circle, boundary drawn thin; the parent shows the circle and letter; the view label reads "B (2:1)".
  - `view.partial {view, boundary: [[x,y]...]}`: keeps only what lies inside the boundary polygon (3 to 64 points); the boundary is drawn as a thin freehand line where it cuts geometry.

- [ ] **Step 1: Write the failing tests**: `detail_magnifies_and_clips` (box corner, 2:1: every segment within the circle radius * 2 of the detail centre; a corner of length 10 mm shows as 20 mm), `detail_label_carries_scale` (Text "B (2:1)"), `partial_view_keeps_inside_only`, `partial_boundary_needs_three_points`.
- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/detail.rs` then `git commit -m "Drawing detail and partial views: magnified circle details and views cropped to a boundary" -- drawing/src drawing/tests/sections.rs`

### Task 16: Sections and details in both apps

**Files:**
- Modify: `apple/Shared/Drawing/DrawingTools.swift`, `apple/Desk/DeskDrawingWorkspace.swift`, `apple/Touch/TouchDrawingWorkspace.swift`, `apple/Shared/Drawing/DrawingSelfTest.swift`

**Interfaces:**
- Consumes: commands of Tasks 13 to 15.
- Produces: `ToolMachine` for `.sectionView` (Mac: click two or more points on a parent, Return or double click ends, then click to place; iPad: one Pencil stroke on the parent, straightened into segments at corners sharper than 30 degrees, then tap to place), `.detailView` (Mac: click centre, drag radius, click to place; iPad: Pencil circle around the area, fitted to a circle), `.partialView` (polygon clicks on Mac, closed Pencil stroke on iPad); Section View and Detail View dialogs (Mac) and cards (iPad): label, scale, flip, hatch pitch.

- [ ] **Step 1: Write the failing self test checks**: a fed Pencil stroke of 40 points with one corner yields `view.section` with a 3-point line; a fed closed stroke yields `view.detail` with the fitted radius within 5 percent.
- [ ] **Step 2: Run** Mac and iPad self tests (FAIL).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** both self tests (PASS); screenshots `docs/screenshots/drawing-mac-m3.png`, `docs/screenshots/drawing-ipad-m3.png`.
- [ ] **Step 5: Commit**: `git commit -m "Section, detail and partial views placed from the ribbon on the Mac and with the Pencil on the iPad" -- apple/Shared/Drawing apple/Desk/DeskDrawingWorkspace.swift apple/Touch/TouchDrawingWorkspace.swift docs/screenshots/drawing-mac-m3.png docs/screenshots/drawing-ipad-m3.png` (after `git add` of the two screenshots).

---

## Milestone M4: associative dimensions (usable alone)

### Task 17: References, exact edge geometry and picking

**Files:**
- Create: `drawing/src/refs.rs`, `drawing/tests/dimensions.rs`
- Modify: `drawing/src/engine.rs` (`sheet.pick`)

**Interfaces:**
- Consumes: `BodySrc { record, edge_names, exact_names }`, `ViewLines.lines[..].edge`, `solidcore_record::brep::Curve`, `solidcraft_engine::geom::brep::eval` (curve evaluation at the edge interval ends).
- Produces:
  - `pub struct Ref { pub body: String, pub edge: String /* persistent name */, pub point: Option<RefPoint> /* start|end|centre|mid */, pub view: String }`.
  - `pub enum EdgeGeom { Line { a: [f64;3], b: [f64;3] }, Circle { centre: [f64;3], normal: [f64;3], radius: f64, a: [f64;3], b: [f64;3], full: bool }, Other { points: Vec<[f64;3]> } }`; `pub fn edge_geom(rec: &Brep, index: usize) -> Result<EdgeGeom>` (exact for `Line` and `Circle`, sampled to 0.001 mm otherwise).
  - `pub enum Resolved { Found { body: usize, edge: usize, geom: EdgeGeom, verified: bool }, Orphan { why: String } }`; `pub fn resolve(r: &Ref, set: &BodySet) -> Resolved` (exact name match; a name with a `~k` suffix that now has fewer pieces is an orphan, never the nearest piece).
  - `sheet.pick {sheet, at, tolerance_mm}` → `{hits: [{owner, kind: "edge"|"view"|"dim"|"annot"|"table"|"balloon", ref?: Ref, distance_mm}]}` sorted by distance (edges from the view's cached lines, tolerance default 1.0 paper mm).

- [ ] **Step 1: Write the failing tests**: `pick_finds_the_front_top_edge_of_the_box` (pick on the top line of the front view returns a Ref whose `edge` equals `source.read` edge name for that edge), `edge_geom_of_box_edge_is_a_30_mm_line`, `edge_geom_of_hole_edge_is_a_3_3_mm_circle`, `missing_name_resolves_to_orphan`.
- [ ] **Step 2: Run them to see them fail** (`cargo test -p viaform-drawing --test dimensions`).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/refs.rs drawing/tests/dimensions.rs` then `git commit -m "Drawing references: edges named by the kernel's persistent names, exact edge geometry and sheet picking" -- drawing/src drawing/tests/dimensions.rs`

### Task 18: Linear, aligned, angular, radius and diameter dimensions

**Files:**
- Create: `drawing/src/dims.rs`
- Modify: `drawing/src/engine.rs`
- Test: `drawing/tests/dimensions.rs`

**Interfaces:**
- Consumes: `Ref`, `resolve`, `EdgeGeom` (Task 17); `font::text_width`, `symbols::glyph`.
- Produces:
  - `pub struct Dim { pub id: String, pub kind: DimKind, pub view: String, pub refs: Vec<Ref>, pub at: [f64;2], pub orient: Option<Orient> /* horizontal|vertical|aligned */, pub tol: Option<Tol>, pub text: Option<String> /* override, "<>" stands for the value */, pub decimals: u8 /* default 2, trailing zeros dropped per ISO 129 */ }`; `DimKind { Linear, Aligned, Angular, Radius, Diameter, Ordinate, Chain }`.
  - `pub fn measure(d: &Dim, set: &BodySet, view: &HView) -> Result<Measured>` with `Measured { value: f64 /* model mm or degrees */, orphan: Option<String> }`: Linear = distance of the two points projected on the paper axis chosen by `orient`; Aligned = true projected distance; Angular = angle of two line edges in the view plane; Radius and Diameter from a `Circle` edge (an edge seen edge-on is refused "pick the circle where it shows round").
  - `pub fn layout(d: &Dim, m: &Measured, frame: &ViewFrame) -> Vec<Item>` per ISO 129-1: extension lines with 1 mm gap from the part and 2 mm overshoot, filled arrows 3 mm by 1 mm (open 30 degree arrows option later), text 3.5 mm high centred above the dimension line, moved outside when it does not fit between arrows; orphan dims on `Layer::Orphan`, text keeps the last value.
  - Commands `dim.add {kind, view, refs, at, orient?, tol?, text?, decimals?}`, `dim.edit {dim, ..}`, `dim.move {dim, at}`, `dim.delete {dim}`; `dim.add` answers `{dim, value}`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn linear_dim_reads_30() { /* front view of box, refs = the two vertical edges, orient horizontal: value 30.0, Text "30" */ }
#[test] fn aligned_dim_on_iso_view_reads_true_projected_length() { }
#[test] fn angular_dim_reads_90_on_box_corner() { /* Text "90°" with the degree glyph */ }
#[test] fn diameter_dim_on_hole_reads_6_6() { /* Text starts with the Diameter glyph strokes then "6.6" */ }
#[test] fn radius_on_edge_on_circle_is_refused() { }
#[test] fn text_moves_outside_when_arrows_crowd() { /* a 4 mm linear dim: text bbox lies outside the extension lines */ }
```

- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/dims.rs` then `git commit -m "Drawing dimensions: linear, aligned, angular, radius and diameter, measured on exact edges and laid out per ISO 129" -- drawing/src drawing/tests/dimensions.rs`

### Task 19: Ordinate and chain dimensions

**Files:**
- Modify: `drawing/src/dims.rs`
- Test: `drawing/tests/dimensions.rs`

**Interfaces:**
- Produces: `Ordinate`: `refs[0]` is the origin, each further ref one ordinate; values measured from the origin along `orient`, a 0 at the origin, staggered leader jogs when texts would overlap (minimum 1 mm between text boxes). `Chain`: refs in order, one dimension segment per consecutive pair sharing one dimension line; both are one `Dim` with several values (`Measured::values: Vec<f64>` added, `value` = the first); an orphan ref turns only its own segment red.

- [ ] **Step 1: Write the failing tests**: `ordinate_from_left_edge_reads_0_15_40_65` (plate_with_holes top view, origin = left edge, then the three hole centres), `chain_reads_consecutive_gaps`, `ordinate_texts_never_overlap`, `one_orphan_segment_turns_red_alone`.
- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git commit -m "Drawing ordinate and chain dimensions" -- drawing/src/dims.rs drawing/tests/dimensions.rs`

### Task 20: Associativity, orphans and the Review list

**Files:**
- Modify: `drawing/src/engine.rs`, `drawing/src/dims.rs`
- Test: `drawing/tests/dimensions.rs`

**Interfaces:**
- Produces: on every `update`/`finish_update`, every dim, annotation and balloon is re-resolved; `orphans {}` → `[{owner, kind, why, last_value}]`; `dim.reattach {dim, refs}` replaces refs and clears the orphan; a dim resolved through an unverified name (`exact_names == false`) is drawn normally but listed in `orphans` with `why: "unverified name"`; nothing ever removes a dim except `dim.delete`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn dimension_follows_a_parameter_change() { /* box length = user parameter w = 30 mm; dim reads 30; parameters.change {name: "w", expression: "40 mm"}; update rev+1; dim reads 40, same id, not orphan */ }
#[test] fn unrelated_fillet_keeps_dimension() { /* fillet a vertical edge not dimensioned: still 30, not orphan */ }
#[test] fn fillet_on_dimensioned_edge_orphans_it() { /* fillet the dimensioned edge: orphan, Layer::Orphan, listed by orphans, dim still in doc */ }
#[test] fn undo_in_the_design_heals_the_orphan() { /* edit.undo (the undo command sc_commands lists), update: not orphan */ }
#[test] fn reattach_clears_the_orphan() { }
#[test] fn unverified_name_is_flagged() { /* a body imported from STL or made by an op without history: dim listed with why "unverified name" */ }
```

- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git commit -m "Drawing dimensions stay associative: they follow design changes, and one whose edge is gone turns red and waits in Review" -- drawing/src drawing/tests/dimensions.rs`

### Task 21: ISO 286 tolerances and fits

**Files:**
- Create: `drawing/src/tolerance.rs`, `drawing/data/iso286.json`
- Test: `drawing/tests/dimensions.rs`

**Interfaces:**
- Produces:
  - `pub enum Tol { Symmetric { value: f64 }, Deviation { upper: f64, lower: f64 }, Limits, Fit { class: String /* "H7", "g6", "H7/g6" */, show: FitShow /* class|deviations|both */ } }`.
  - `pub fn deviations(nominal_mm: f64, class: &str) -> Result<(f64, f64)>` (upper, lower in mm) for holes `H, JS, K, M, N, P` and shafts `f, g, h, js, k, m, n, p, s`, grades IT5 to IT11, nominal 0 (exclusive) to 500 mm; unknown class or size out of range: invalid_params naming it.
  - `iso286.json` = size bands, `IT` values in µm, fundamental deviations in µm; generated once by `cargo test -p viaform-drawing --test dimensions iso286_table_matches_formulas -- --ignored` from the public formulas (standard tolerance factor `i = 0.45 * D^(1/3) + 0.001 * D` µm with `D` the geometric mean of the band, IT multipliers 7, 10, 16, 25, 40, 64, 100 for IT5 to IT11, the fundamental deviation formulas per letter) and the standard's rounding, then checked in; `CLEANROOM.md` records the source.
  - Tolerance text: `+0.021` over `0` stacked at 0.7 times the text height, `±0.1`, `25 H7`, `25 H7 (+0.021/0)`.

- [ ] **Step 1: Write the failing tests** with values pinned from common engineering references:

```rust
#[test] fn h7_at_25_mm() { assert_eq!(deviations(25.0, "H7").unwrap(), (0.021, 0.0)); }
#[test] fn g6_at_25_mm() { assert_eq!(deviations(25.0, "g6").unwrap(), (-0.007, -0.020)); }
#[test] fn h6_at_25_mm() { assert_eq!(deviations(25.0, "h6").unwrap(), (0.0, -0.013)); }
#[test] fn h7_at_50_mm() { assert_eq!(deviations(50.0, "H7").unwrap(), (0.025, 0.0)); }
#[test] fn f7_at_10_mm() { assert_eq!(deviations(10.0, "f7").unwrap(), (-0.013, -0.028)); }
#[test] fn band_edges_belong_to_the_lower_band() { /* 30.0 uses 18-30, 30.001 uses 30-50 */ }
#[test] fn fit_text_shows_class_and_deviations() { /* Tol::Fit "H7", show both, 25 -> texts "25 H7", "+0.021", "0" */ }
#[test] fn unknown_class_is_named() { /* "Z9" -> invalid_params containing "Z9" */ }
```

- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement** and generate the table; values that disagree with a pinned test are fixed in the generator's rounding, never by hand-editing one cell.
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/tolerance.rs drawing/data/iso286.json` then `git commit -m "Drawing tolerances: symmetric, deviations, limits and ISO 286 fits for holes and shafts up to 500 mm" -- drawing/src drawing/data drawing/tests/dimensions.rs drawing/CLEANROOM.md`

### Task 22: Hole callouts, centre marks and centrelines

**Files:**
- Create: `drawing/src/annot.rs`
- Test: `drawing/tests/dimensions.rs`

**Interfaces:**
- Consumes: `Ref`, `resolve`; the hole feature: the face names in an edge's persistent name start with `F<feature id>:`; the feature in `cad.design().features` with `FeatureKind::Hole { diameter, depth, hole, thread, thread_depth, .. }` (`engines/solidcraft/crates/doc/src/document.rs:871`); evaluated values from `parameters.list {filter: "feature"}` rows of that feature; `BodySet::threads`.
- Produces:
  - `pub enum Annot { CenterMark { id, refs: Vec<Ref> }, Centerline { id, refs: [Ref; 2] }, HoleCallout { id, r: Ref, at: [f64;2] }, Text { id, at: [f64;2], text: String, height: f64 } }`.
  - Callout text: simple `⌀6.6 THRU` (diameter glyph), blind `⌀6.6 ↧12` (depth glyph), counterbore `⌀6.6 THRU` newline `⌴⌀11 ↧6.4`, countersink `⌵⌀12 x 90°`, threaded `M6x1 ↧10` newline `⌀5 ↧12`; a circle edge that is not from a Hole feature gets `⌀<diameter>`; the leader starts on the circle, its arrow pointing to the centre; the callout keeps several identical holes as `2x ⌀6.6 THRU` when the feature drilled several points.
  - Commands `annot.center_mark {view, refs}` (cross with 2 mm overshoot, `Layer::Center`), `annot.centerline {view, refs}` (between two parallel line edges or along a cylinder's axis seen side on), `annot.hole_callout {view, ref, at}`, `annot.text {sheet, at, text, height?}`, `annot.delete {annot}`. Callouts and marks go orphan like dims.

- [ ] **Step 1: Write the failing tests**: `through_hole_callout_reads_diameter_thru`, `threaded_hole_callout_reads_m6x1_depth_10`, `two_holes_one_feature_read_2x`, `center_mark_on_hole_is_centered`, `centerline_of_shaft_side_view_runs_its_length_plus_2mm`.
- [ ] **Step 2: Run them to see them fail**.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/annot.rs` then `git commit -m "Drawing hole callouts from the hole features, centre marks, centrelines and notes" -- drawing/src drawing/tests/dimensions.rs`

### Task 23: Dimensions in both apps

**Files:**
- Modify: `apple/Shared/Drawing/DrawingTools.swift`, `apple/Shared/Drawing/DrawingModel.swift`, `apple/Shared/Drawing/SheetCanvas.swift`, `apple/Desk/DeskDrawingWorkspace.swift`, `apple/Touch/TouchDrawingWorkspace.swift`, `apple/Shared/Drawing/DrawingSelfTest.swift`

**Interfaces:**
- Consumes: `sheet.pick`, `dim.*`, `annot.*`, `orphans`, `dim.reattach`.
- Produces: `ToolMachine` for `.dimension(kind)`: Mac = Fusion's one Dimension tool that infers the kind from the picks (one circle: diameter, or radius for an arc; two parallel lines: linear; two non-parallel lines: angular; two points: linear with orientation from the mouse), then click to place; iPad = Pencil tap on each edge, then tap to place, the inferred kind shown on the card with chips to change it; tolerance section on the dialog and card (kind, values, fit class picker listing `H7`, `g6` and the others of Task 21); "Review" panel on Mac (browser section) and iPad (sheet in the More menu) listing orphans with Reattach and Delete; orphans red on the canvas with the red badge count on the workspace title.

- [ ] **Step 1: Write the failing self test checks**: picks fed for a circle infer `.diameter`; two parallel edges infer `.linear`; after a design edit that removes the dimensioned edge, `DrawingModel.orphans.count == 1` and the scene item is on the `orphan` layer.
- [ ] **Step 2: Run** Mac and iPad self tests (FAIL).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** both self tests (PASS); screenshots `docs/screenshots/drawing-mac-m4.png`, `docs/screenshots/drawing-ipad-m4.png`.
- [ ] **Step 5: Commit**: `git commit -m "Dimensions on the Mac and the iPad: one Dimension tool that infers its kind, tolerances and fits, orphans listed in Review" -- apple/Shared/Drawing apple/Desk/DeskDrawingWorkspace.swift apple/Touch/TouchDrawingWorkspace.swift docs/screenshots/drawing-mac-m4.png docs/screenshots/drawing-ipad-m4.png` (after `git add` of the screenshots).

---

## Milestone M5: BOM table and balloons (usable alone, on assembly drawings)

### Task 24: BOM table and balloons

**Files:**
- Create: `drawing/src/bom.rs`, `drawing/tests/bom.rs`
- Modify: `drawing/src/engine.rs`

**Interfaces:**
- Consumes: rows passed by the caller from the project BOM (`vf_bom_call` list rows, Swift `BomModel`), `Ref`, `resolve`.
- Produces:
  - `pub struct Table { pub id: String, pub at: [f64;2] /* top-left */, pub rows: Vec<BomRow>, pub columns: Vec<Column> /* item, part, description, material, qty */ }`; `pub struct BomRow { pub item: u32, pub part: String, pub description: String, pub material: String, pub qty: f64, pub bodies: Vec<String> }`.
  - `pub struct Balloon { pub id: String, pub view: String, pub r: Ref, pub item: u32, pub at: [f64;2] }`.
  - Commands `table.bom {sheet, at, rows}` (ISO 7573 parts list: header row at the bottom when placed on the title block, else at the top; 7 mm rows, 3.5 mm text; a `qty` of 0 is refused), `table.edit {table, rows?, columns?}`, `balloon.add {view, ref, item?, at}` (item from the table row whose `bodies` holds the ref's body; a body in no row is invalid_params naming it), `balloon.renumber {table}` (items renumbered in balloon order clockwise from the top, table and balloons together).
  - Balloons: 10 mm circle, item number 5 mm text, leader ending in a 1 mm dot on the body's edge; a balloon whose ref is orphan turns red; a body removed from the design leaves its row in the table, marked red, never removed.

- [ ] **Step 1: Write the failing tests**: `bom_table_lists_rows_with_iso_columns`, `balloon_takes_item_from_the_row_holding_its_body`, `renumber_goes_clockwise_from_top`, `balloon_on_deleted_body_turns_red_and_stays`, `body_in_no_row_is_named`.
- [ ] **Step 2: Run them to see them fail** (`cargo test -p viaform-drawing --test bom`).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** (PASS).
- [ ] **Step 5: Commit**: `git add drawing/src/bom.rs drawing/tests/bom.rs` then `git commit -m "Drawing parts list from the project BOM, with balloons that follow their bodies" -- drawing/src drawing/tests/bom.rs`

### Task 25: BOM in both apps, end-to-end check and closing the lot

**Files:**
- Modify: `apple/Shared/Drawing/DrawingTools.swift`, `apple/Shared/Drawing/DrawingModel.swift`, `apple/Desk/DeskDrawingWorkspace.swift`, `apple/Touch/TouchDrawingWorkspace.swift`, `apple/Shared/Drawing/DrawingSelfTest.swift`, `bridge/include/viaform_drawing.h` (op list complete)

**Interfaces:**
- Consumes: `table.*`, `balloon.*`; the window's `BomModel` rows.
- Produces: Table tool (Mac: TABLES panel, click to place; iPad: Tables group, tap to place) filling `rows` from the project BOM; Balloon tool (pick a body edge in a view, click to place); Renumber in the table's context menu; the full workflow self test.

- [ ] **Step 1: Write the failing self test checks**: a two-body design (box and shaft) with a two-row BOM: placing a table gives two rows; a balloon on the shaft reads item 2; Renumber flips them when the shaft balloon is placed above; `export.pdf` writes a file whose size is above zero and whose first bytes are `%PDF-1.7`.
- [ ] **Step 2: Run** Mac and iPad self tests (FAIL).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Verify the lot end to end, on the Mac then on the iPad simulator:** open the HandKit project from `samples/` (or `handkit/` as its README says), make the palm drawing (A3, base front, top, right, iso, one section through the screw bosses, one 2:1 detail, five dimensions with one H7 fit, two hole callouts), export PDF and DXF into `target/drawing-e2e/`, then change one palm parameter and confirm the dimensions follow and none is orphan; confirm `cargo test --workspace --exclude viaform-node` is green; screenshots `docs/screenshots/drawing-mac-palm.png`, `docs/screenshots/drawing-ipad-palm.png`. Hand checks for Quentin are listed in the task report (spec 7.1: "mise en plan cotée de la paume").
- [ ] **Step 5: Commit**: `git commit -m "Parts list and balloons on the Mac and the iPad; the HandKit palm drawing made end to end" -- apple/Shared/Drawing apple/Desk/DeskDrawingWorkspace.swift apple/Touch/TouchDrawingWorkspace.swift bridge/include/viaform_drawing.h docs/screenshots/drawing-mac-palm.png docs/screenshots/drawing-ipad-palm.png` (after `git add` of the screenshots).

**M5 gate (end of A4):** all Rust tests green; Mac and iPad self tests exit 0; the palm PDF passes `qpdf --check` when installed and opens in Preview; the DXF reads back through SolidCraft's `read_dxf` with no error and opens in a DXF viewer installed for the test (nothing sent online).

---

## Appendix: contingency upstream PR (only if Task 3 fails)

Trigger: `names_follow_record_order` or `occurrence_body_is_drawn_where_the_world_puts_it` fails and the in-process API cannot give placed records or aligned names. Then, and only then, one SolidCraft PR, the single contact point with track B (tell track B's session before claiming):

- Command `inspect.edge_curves {bodies?: [name]} → {bodies: [{name, placement: 4x4, edges: [{name, curve: Curve (solidcore record serde form), interval: [t0, t1], faces: [face names], kind: sharp|tangent|seam}]}]}`, read only (`noundo`, `doc_only`), input and output schemas (`skills/solidcraft-commands/SKILL.md`), in `engines/solidcraft/crates/engine/src/cmd/inspect.rs`, tests in the area's existing test file.
- Follow `engines/solidcraft/AGENTS.md`: clean room (no GPL code read), no unwrap/expect/panic in non-test code, hostile params never panic, look at open PRs and claim with a draft PR, `cargo xtask ci` green before every commit, PR title understandable without this plan.
- Work happens in the SolidCraft upstream repository, never by editing `engines/solidcraft` in this checkout (AGENTS.md "Do not touch"); the submodule moves only with `scripts/engine-sync.sh` after merge. `drawing/src/source.rs` then switches to the command, behind the same `BodySet` interface, so no later task changes.

## Spec issues found while planning

1. The spec says the engine has only a flat `drawing.dxf`. The submodule has exact hidden lines (`geom::hlr`), sheets, title blocks, view scales, section geometry, `kernel::ops::half_space` and `file.export_view_dxf` (hidden lines dashed); the command is `file.export_view_dxf`, not `drawing.dxf`. D1 reuses them.
2. The spec reads edges "par commandes SolidCraft". In-process Rust access is available and exact (D2), so no upstream PR and no track B contact; the PR is a contingency only.
3. The spec clips hidden lines against the mesh. SolidCraft's rule is exact geometry for model decisions and `geom::hlr` is exact; mesh rays are kept for uncertain pieces only (D3).
4. The spec plans a coordinated `.viaform` version bump. Drawings are an additive entry (no bump), but `core::project::save` drops every entry it does not write, so drawings must be rewritten after each save (D8). `assembly.json` has the same exposure today.
5. The spec puts every long job on `core::flow::Worker`. The flow graph (`core/src/flow/graph.rs`) has no drawing artifact to attach a job to; the update job has the `Worker` shape and A5 adds `make.drawings`.
6. "Atelier Drawing" cannot be a tenth `Workspace` without touching the pipeline, Command-1 to 9 and every stage switch; D6 makes it a document mode. Quentin may prefer a stage: decide before Task 9.
7. ISO 286 is a paid standard; Task 21 computes its tables from the published formulas and pins well-known values. Confirm this is acceptable for an open-source crate.
8. SolidCraft upstream runs its own Drawing programme (`docs/drawing-foundations.md`, plan #860, `solidcraft-drawing/1` documents, future `drawing.view`). A4's own `viaform-drawing/1` format will diverge from it; worth a note to track B.
9. Hole and thread data live in `FeatureKind::Hole` and `ModelState.threads`; persistent names give the feature id. If A2 or B changes naming, Task 22's callouts follow those names.
