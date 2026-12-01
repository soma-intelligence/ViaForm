# Track A5: Make bundle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From a saved `.viaform` project, ViaForm writes one reproducible manufacturing bundle (STEP per part, 3MF per printed part with print hints, Gerber, Excellon, pick and place, `.kicad_pcb`, drawings PDF and DXF, `bom.csv`, assembly guide PDF, `manifest.json`), runs the printability, DRC, ERC, BOM coverage and revision checks first, blocks only on errors, and shows it all in a Make workspace on the Mac (Fusion) and the iPad (Shapr3D).

**Architecture:** A new Rust crate `make/` (`viaform-make`) does all of it from the saved project file: it opens the `.viaform` into a fresh `viaform_core::Workspace` on a worker thread, reads `assembly.json`, `bom.json`, `drawings/*.json`, `flow.json` and the new `make.json`, runs the checks, then writes every file into a sibling `.part` folder and renames it into place. Every writer is deterministic (sorted entries, no dates except the recorded build date, fixed zip times), so `verify` rebuilds from the project copy inside the bundle and compares hashes. The bridge exposes it as a job (`vf_make_*`) attached to the pipeline artifact `make.bundle`; Swift only gathers settings, starts, polls, lists checks and navigates.

**Tech Stack:** Rust 2024 (`viaform-core`, `viaform-pcb`, `viaform-bom`, `viaform-drawing`, `viaform-generative`, `solidcraft-engine`, `serde_json`, `zip` 9, `sha2` 0.10, `png` 0.17, `miniz_oxide` 0.9; dev: `lopdf` 0.47), C ABI (`bridge/include/viaform_make.h`), SwiftUI on macOS 26 and iPadOS 26 generated with xcodegen.

**Spec:** `docs/specs/2026-11-27-track-a-full-chain.md`, lot A5, decision A-D4, sections 4 to 8. `docs/specs/VIAFORM-SPEC.md` section 7.8 (without `policy.mpk`, Train is out of scope). Interfaces consumed from `docs/superpowers/plans/2026-11-27-track-a1-pcb-engine.md` (Tasks 4, 6, 7), `2026-11-27-track-a2-assemble.md` (`assembly.json`, joints), `2026-11-27-track-a3-render.md` (renders folder and index), `2026-11-27-track-a4-drawings.md` (drawing store, PDF and DXF).

## Global Constraints

- Never write the em dash character (U+2014): code, comments, docs, commit messages, UI strings. Before every commit: `git diff --cached | grep -n $'\xe2\x80\x94'` prints nothing.
- No Claude attribution in commits (no `Co-Authored-By`, no "Generated with", no robot emoji). Commit messages are plain English sentences in the style of `git log --oneline -20` (no `feat:` prefix).
- Main checkout `/Users/quentin/Desktop/Soma/Soma_Tools/ViaForm`, branch `fusion-layout`. No worktree, never switch or create a branch, never `git stash`, never `git add -A` or `git add .`, never rebase.
- Commit only your own paths: `git commit -m "..." -- <paths>`. For a shared file that holds other sessions' hunks (`git diff -- <file>` shows them): `git diff -U0 -- <file> > /tmp/a5.patch`, delete the foreign hunks from the patch, check `git diff --cached` is empty, `git apply --cached --unidiff-zero /tmp/a5.patch`, `git commit -m "..."` with no paths.
- Shared files take one-line registration edits only, committed right after they compile: root `Cargo.toml`, `Cargo.lock`, `bridge/Cargo.toml`, `bridge/src/lib.rs`, `bridge/include/module.modulemap`, `apple/project.yml`, `apple/Desk/ProjectWindow.swift`, `apple/Touch/TouchRootView.swift`, `apple/Shared/Flow/ProjectFiles.swift`, `apple/Shared/Model/SelfTest.swift`, `apple/Shared/Resources/Localizable.xcstrings`, `drawing/src/pdf.rs` (owned by A4, see Task 7).
- Other sessions have uncommitted work in `pcb/`, `generative/`, `handkit/`, `core/` (A1 Task 4 in progress): never commit, revert or reformat it. A5 changes nothing in `pcb/`, `generative/`, `handkit/`, `core/` or `engines/`.
- A-D4: the bundle's board outputs are Gerber, Excellon, pick and place and `.kicad_pcb` only. No ODB++, no IPC-2581.
- R-1: the Make workspace always shows "Nothing is ordered automatically" (French "Rien n'est commandé automatiquement") on Mac and iPad, whatever the state. Nothing in A5 places an order, opens a supplier cart or uploads anything.
- Export is blocked only by an error, never by a warning. Every warning and every error carries a non-empty fix hint.
- Determinism: the same project file, settings and build date give byte-identical files. No wall clock, random id, absolute path, user name or hash-map iteration order in any written file. `BTreeMap` everywhere a map is written.
- Long work runs on a thread with progress and cancel (Stop button and Command-period), never on the main thread; it registers as a job on `make.bundle` in the pipeline.
- Mac and iPad ship together: a UI task is not done until both exist and the self test passes on both. Mac follows Fusion's Manufacture workspace (`docs/research/cad-ui/fusion-desktop.md` sections 1.4, 1.5, 1.9, 2.12); iPad follows Shapr3D's Export sheet and tool column (`docs/research/cad-ui/shapr3d-ipad.md` section 2.8 and the tool column grammar). SF Symbols and ViaForm words only.
- After adding Swift files: `cd apple && xcodegen generate`. Xcode builds use their own folders: `SYMROOT=$PWD/../target/dd-a5/sym OBJROOT=$PWD/../target/dd-a5/obj`. App binary `ViaForm`, simulator "ViaForm iPad".
- `cargo test --workspace --exclude viaform-node` and `cargo check -p viaform-node` green at every commit.

### Commands used throughout

| What | Command |
|---|---|
| Make crate tests | `cargo test -p viaform-make` |
| Whole workspace | `cargo test --workspace --exclude viaform-node && cargo check -p viaform-node` |
| Bridge | `cargo test -p viaform-ffi make` then `scripts/build-bridge.sh` |
| Xcode project | `cd apple && xcodegen generate` |
| Mac build and self test | `cd apple && xcodebuild -project ViaForm.xcodeproj -scheme ViaForm-macOS -configuration Debug SYMROOT=$PWD/../target/dd-a5/sym OBJROOT=$PWD/../target/dd-a5/obj build && ../target/dd-a5/sym/Debug/ViaForm.app/Contents/MacOS/ViaForm --selftest` (no `FAIL` line, exit 0) |
| iPad self test | `cd apple && xcodebuild -project ViaForm.xcodeproj -scheme ViaForm-iOS -configuration Debug -destination 'platform=iOS Simulator,name=ViaForm iPad' SYMROOT=$PWD/../target/dd-a5/sym OBJROOT=$PWD/../target/dd-a5/obj build`, `xcrun simctl boot "ViaForm iPad"` (ignore "already booted"), `xcrun simctl install "ViaForm iPad" ../target/dd-a5/sym/Debug-iphonesimulator/ViaForm.app`, `xcrun simctl launch --console "ViaForm iPad" me.somalabs.viaform --selftest` (no `FAIL` line) |

## Review Focus

1. **A project whose saved file lacks an entry the pipeline knows about** (unsaved edits, or `core::project::save` dropped `assembly.json`, `drawings/` or `make.json` because the app wrote them before the save, A4 note D8). Expected: an error "The saved file has no assembly, although Assembly v4 exists" with the hint "Save the project again, then build", never a bundle that silently mixes revisions. Test: Task 8 `missing_entry_the_flow_knows_is_an_error`.
2. **Part names that collide once made file-safe** (`Arm/Left`, `Arm Left`, `arm left` on a case-insensitive disk, `Böse Klammer`, an empty name). Expected: unique, stable, ASCII file names, the same on every build. Test: Task 1 `file_names_are_unique_case_insensitive_and_stable`.
3. **A printed part that fits the bed only once laid on its print face, or has no print face, or a print face cut away by a later feature.** Expected: orientation from the print face when it exists, "as modelled" with a warning otherwise; the bed check runs on the laid part. Tests: Task 3 `part_without_print_face_is_written_as_modelled_with_a_warning`, Task 4 `bed_fit_uses_the_laid_orientation`.
4. **Output folder trouble and cancel**: the chosen folder exists with old files, is not a bundle, or the user stops half way. Expected: build in `<dir>.part`, rename on success; replace an existing folder only if it holds a `viaform-make` manifest; a cancel leaves no folder at all. Tests: Task 8 `cancel_leaves_no_partial_bundle`, `refuses_to_overwrite_a_folder_that_is_not_a_bundle`.
5. **A pure print project** (no board, no assembly, no drawing) or a board-only project. Expected: the bundle exports the sections that exist, the others are listed as skipped (Info), no error. Test: Task 8 `design_only_project_exports_parts_and_bom`.

---

## Decisions made in this plan

**M1. A new crate, not `core`.** `viaform-bom` depends on `viaform-core` (`bom/Cargo.toml`), so the bundle cannot live in `core` and read the BOM without a cycle. `make/` depends on `core`, `bom`, `drawing`, `pcb` and `generative`; nothing depends on it except the bridge. It also keeps A5 out of `core/`, which A1 is editing now. Licence `license.workspace = true` (it links `viaform-core`, which is GPL-3.0-or-later through the workspace).

**M2. The bundle is built from the saved file, on its own workspace.** The job opens the `.viaform` path with `viaform_core::project::open` into a fresh `Workspace` on its thread. No live session crosses threads, the UI stays responsive, and the build reads exactly what `verify` will read later. Swift saves before building (Task 10: the button reads "Save and Build" when the project has edits).

**M3. Reproducibility = the project travels in the bundle.** `source/<stem>.viaform` is a byte copy of the project file, plus `source/renders/<file>.png` for the guide cover. `manifest.json` records each source artifact's revision (number, name, status, fingerprint from `flow.json`), the SHA-256 of every zip entry of the project, the settings, the build date and every output's SHA-256. `verify(bundle)` rebuilds from `source/` with the recorded date and settings into a scratch folder and compares. The build date (`built_on`, `YYYY-MM-DD`) is an input, because the BOM rollup ages prices against it (`viaform_bom::rollup(bom, today)`).

**M4. Exploded views are line art from the drawing engine; the Render image is the guide cover.** SolidCraft has no explode command and a path traced image is neither byte-stable nor fast enough for one view per step. Each guide step is a `viaform_drawing` sheet: an isometric `view.base` of the bodies placed so far, the new component moved out along its joint axis on a scratch copy of the design (`solid.move`, then `undo`). The cover page embeds the most recent pinned A3 render of the current design revision (`<Project>.viaform-data/renders/index.json`); without one, a warning asks for it. Embedding an image needs one additive function in `drawing/src/pdf.rs` (Task 7) that leaves `write_pdf` byte-identical. This narrows "vues éclatées issues de Render" (see Spec issues).

**M5. Print orientation from SolidCraft's print face, applied by A5.** `body.print_face` stores the face; `Document::print_face(&ModelState, &ModelBody) -> Option<Result<PrintFace { index, point, normal }>>` (`engines/solidcraft/crates/doc/src/print_face.rs:41`) reads it. A5 turns the body's mesh so that `normal` points to -Z, puts its lowest point at Z = 0 and its bounding box centre over X = Y = 0, as `lay_on_print_faces` does for slicers (`engines/solidcraft/crates/engine/src/cmd/print_face.rs:101`, private, read it for the convention). The 3MF is written with `solidcraft_engine::io::write_3mf_with(&[MeshObject], &metadata)` (fixed zip times, `threemf.rs:368`), so hints travel inside the file as 3MF metadata as well as in `parts/print-hints.json`.

**M6. Checks and severities.** One `Check` type for every area. Errors (block): watertight or non-manifold printed part, part larger than the bed, DRC finding with severity `error`, ERC finding with severity `error`, unrouted connections, stale, failed or running input artifact, entry missing from the saved file, output folder not a bundle. Warnings: overhang past the limit, wall under the minimum, part with no print face, part with no process, DRC or ERC `warning`, 3D board older than the board, unpriced or unsourced BOM line, orphan drawing annotation, component not joined, cover render missing or stale. Info: a skipped section.

**M7. Settings in `make.json`.** One entry in the `.viaform` (`viaform-make-settings`, version 1), written the way `core/src/asm/store.rs::write_into` writes `assembly.json`, and written again after every project save by `ProjectFiles.save` (as drawings and the assembly already are). Defaults: printer "Generic 256", bed 256 x 256 x 256 mm, nozzle 0.4 mm, layer 0.2 mm, material "PLA", overhang limit 45 degrees, minimum wall 2 x nozzle.

### Bundle layout (fixed, relative to the chosen folder)

```
manifest.json
checks.json
bom.csv
parts/step/<part>.step
parts/3mf/<part>.3mf            printed parts only
parts/print-hints.json
board/gerber/<every file fab::gerbers and fab::fab_notes give>
board/drill/<every file fab::drills gives>
board/<base>-pos.csv
board/<base>.kicad_pcb
drawings/<drawing>.pdf
drawings/<drawing>-<sheet>.dxf
guide/assembly-guide.pdf
source/<stem>.viaform
source/renders/<file>.png       only when a cover render was used
```

`<base>` is `viaform_pcb::fab::file_base(&project)`. With `zip: true` the build also writes `<dir>.zip` beside the folder: the same files, sorted, stored with `zip::DateTime::default()`, Deflated.

### File structure

```
make/Cargo.toml
make/src/lib.rs           pub mod lines, pub use of the API below
make/src/check.rs         Check, Severity, Target, Area
make/src/names.rs         file-safe unique names
make/src/manifest.rs      sha256, Manifest, FileEntry, SourceRev, write and read
make/src/zipout.rs        deterministic zip of a folder
make/src/settings.rs      Settings, PartSettings, read_from, write_into, ENTRY
make/src/source.rs        Source: the opened project and everything read from it
make/src/parts.rs         part list, STEP, 3MF with hints, print-hints.json
make/src/print.rs         printability checks
make/src/board.rs         board files, DRC, ERC, unrouted, link
make/src/bomout.rs        bom.csv, priced coverage
make/src/drawings.rs      drawings PDF and DXF, orphans
make/src/guide.rs         order from joints, exploded steps, guide PDF, cover
make/src/revisions.rs     revision consistency
make/src/build.rs         check(), build(), verify(), output folder handling
make/src/job.rs           MakeJob on a thread with progress and cancel
make/tests/fixture.rs     shared fixture project builder (mod included by each test file)
make/tests/*.rs           one test file per module above
bridge/src/make.rs        vf_make_* C ABI, flow worker
bridge/include/viaform_make.h
apple/Shared/Make/MakeEngine.swift     FFI wrapper and decoded types
apple/Shared/Make/MakeModel.swift      observable model, settings, job, navigation
apple/Shared/Make/MakeFile.swift       make.json after save, per window registry
apple/Shared/Make/MakeSelfTest.swift
apple/Shared/Make/MakeChecksList.swift shared row views (severity, hint, Fix)
apple/Desk/MakeWorkspaceMac.swift      ribbon, browser, Build dialog, checks panel
apple/Touch/TouchMakeStage.swift       tool column, Export sheet, cards, checks sheet
```

---

### Task 0: Baseline and A1 gate

**Files:** none.

**Interfaces:**
- Consumes: A1 Task 4 (`Workspace.pcb: viaform_pcb::Session`, `board.vfpcb` in the `.viaform`, `FORMAT_VERSION` bumped), A1 Task 6 (`viaform_bom` reads the viaform-pcb project), A1 Task 7 (`core::project::open` migrates `board.pcbcraft`).
- Produces: the go or wait decision for Tasks 5 and 13.

- [ ] **Step 1: Check the workspace is green**

Run: `cargo test --workspace --exclude viaform-node`
Expected: PASS. If red, report the failing test and stop.

- [ ] **Step 2: Check which A1 tasks have landed**

Run: `git log --oneline -30 -- core/src/project.rs core/src/lib.rs bom/src/import.rs core/src/migrate.rs` and `grep -n "viaform_pcb::Session" core/src/lib.rs`, `git diff --stat -- core/src/project.rs core/src/lib.rs`.
Expected: commits for A1 Tasks 4, 6 and 7 and a clean `git diff` on those files. Tasks 1 to 4 and 6 to 12 may start without them; Task 5 waits for A1 Task 4 committed; Task 13 waits for A1 Tasks 4, 6, 7 and 12. Record the answer in the task notes; do not edit A1 files.

---

### Task 1: Crate skeleton, checks, names, manifest and deterministic zip

**Files:**
- Create: `make/Cargo.toml`, `make/src/lib.rs`, `make/src/check.rs`, `make/src/names.rs`, `make/src/manifest.rs`, `make/src/zipout.rs`
- Modify: root `Cargo.toml` (one word `"make"` in `members`, one line `viaform-make = { path = "make" }` in `[workspace.dependencies]`), `Cargo.lock`
- Test: `make/tests/names.rs`, `make/tests/manifest.rs`

**Interfaces:**
- Consumes: nothing.
- Produces:
  - `#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)] #[serde(rename_all = "snake_case")] pub enum Severity { Error, Warning, Info }`
  - `#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)] #[serde(rename_all = "snake_case")] pub enum Area { Print, Board, Bom, Drawing, Guide, Revision, Output }`
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct Target { pub stage: String, pub object: Option<String> }` (`stage` is a pipeline stage id: `design`, `assemble`, `electronics`, `render`, `make`, or `bom` for the BOM panel, `drawing` for the drawing mode)
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct Check { pub id: String, pub area: Area, pub severity: Severity, pub title: String, pub detail: String, pub hint: String, pub target: Option<Target> }` with `pub fn error(id, area, title, detail, hint) -> Check`, `pub fn warning(..)`, `pub fn info(..)` and `pub fn at(self, stage: &str, object: Option<&str>) -> Check`
  - `pub fn sort_checks(c: &mut Vec<Check>)`: by severity, then area, then id, then title (stable output order)
  - `pub fn safe_name(s: &str) -> String`: ASCII letters, digits, `.`, `_`, `-` kept; space and `/` become `-`; letters with diacritics lose them (`ö` to `o`, `é` to `e`, a small table for Latin-1 and Latin Extended-A); anything else becomes `_`; runs of `-` collapse; trimmed of `-` and `.`; empty becomes `part`
  - `pub struct Names(BTreeSet<String>)` with `pub fn new() -> Names` and `pub fn claim(&mut self, wanted: &str) -> String`: `safe_name`, then `-2`, `-3`... until no lower-case collision with an earlier claim
  - `pub fn sha256_hex(bytes: &[u8]) -> String` (lower-case hex, `sha2 = "0.10"`)
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct FileEntry { pub path: String, pub sha256: String, pub bytes: u64 }`
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct SourceRev { pub artifact: String, pub revision: u64, pub revision_name: Option<String>, pub status: String, pub fingerprint: Option<String> }`
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct Manifest { pub format: String /* "viaform-make" */, pub version: u64 /* 1 */, pub project: String, pub built_on: String, pub app: String, pub notice: String /* "Nothing is ordered automatically" */, pub sources: Vec<SourceRev>, pub entries: BTreeMap<String, String>, pub settings: serde_json::Value, pub files: Vec<FileEntry>, pub errors: usize, pub warnings: usize }`
  - `pub fn write_manifest(dir: &Path, m: &Manifest) -> Result<(), String>` (pretty JSON, `files` sorted by path, trailing newline) and `pub fn read_manifest(dir: &Path) -> Result<Manifest, String>` (refuses another `format` and a newer `version` with "This bundle was made by a newer ViaForm (manifest version {v})")
  - `pub fn hash_tree(dir: &Path, skip: &[&str]) -> Result<Vec<FileEntry>, String>`: every file under `dir`, paths relative with `/`, sorted, `skip` holds relative paths left out (`manifest.json`)
  - `pub fn zip_folder(dir: &Path, out: &Path) -> Result<(), String>`: entries in `hash_tree` order, `last_modified_time(zip::DateTime::default())`, Deflated, unix mode 0o644, written to `<out>.part` then renamed

- [ ] **Step 1: Write the failing tests**

```rust
// make/tests/names.rs
#[test]
fn file_names_are_unique_case_insensitive_and_stable() {
    let mut n = viaform_make::Names::new();
    let got: Vec<String> = ["Arm/Left", "Arm Left", "arm left", "Böse Klammer", "", "a..b", "Ω"].iter().map(|s| n.claim(s)).collect();
    assert_eq!(got, ["Arm-Left", "Arm-Left-2", "arm-left-3", "Bose-Klammer", "part", "a..b", "_"]);
    let mut again = viaform_make::Names::new();
    let twice: Vec<String> = ["Arm/Left", "Arm Left", "arm left", "Böse Klammer", "", "a..b", "Ω"].iter().map(|s| again.claim(s)).collect();
    assert_eq!(got, twice);
}

// make/tests/manifest.rs
#[test]
fn a_folder_hashes_and_zips_the_same_twice() { /* write a/b.txt, c.txt, manifest.json into a temp dir; hash_tree(dir, &["manifest.json"]) lists ["a/b.txt", "c.txt"] with sha256_hex of their bytes; zip_folder twice to two paths; the two zip files are byte-equal */ }

#[test]
fn a_newer_manifest_is_refused() { /* write manifest.json with format viaform-make, version 99; read_manifest errs containing "newer ViaForm" */ }

#[test]
fn checks_sort_errors_first_and_stably() { /* input: warning Print, error Board, info Guide, error Print; sorted: error Print, error Board, warning Print, info Guide */ }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make`
Expected: FAIL (crate does not exist).

- [ ] **Step 3: Create the crate and register it**

`make/Cargo.toml`: `name = "viaform-make"`, `description = "The manufacturing bundle of a ViaForm project: parts, board, drawings, BOM, assembly guide, checks and a reproducible manifest"`, `version.workspace`, `edition.workspace`, `license.workspace`, `publish = false`; deps `serde`, `serde_json` (workspace), `zip = { version = "9", default-features = false, features = ["deflate"] }`, `sha2 = "0.10"`. Later tasks add their deps. Implement the Produces list.

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-make && cargo test --workspace --exclude viaform-node`
Expected: PASS.

- [ ] **Step 5: Commit (registration first, then the crate)**

```bash
git commit -m "Register the make crate in the workspace" -- Cargo.toml Cargo.lock
git commit -m "Make crate: checks with severity and fix hint, unique file-safe part names, a manifest of hashed files and a deterministic zip" -- make/
```

(If `Cargo.toml` or `Cargo.lock` hold other sessions' hunks, use the hunk-only procedure; if the first commit does not build alone, make both one commit.)

---

### Task 2: Settings (`make.json`) and the opened source

**Files:**
- Create: `make/src/settings.rs`, `make/src/source.rs`, `make/tests/fixture.rs`
- Modify: `make/Cargo.toml` (deps `viaform-core`, `viaform-bom`, `viaform-drawing`, `solidcraft-engine`, all `.workspace = true`), `make/src/lib.rs`
- Test: `make/tests/source.rs`

**Interfaces:**
- Consumes: `viaform_core::{Workspace, project::open}`, `viaform_core::asm::{store::read_from, model::Assembly}`, `viaform_core::flow::{persist::read_from, Flow}`, `viaform_bom::project::read_from`, `viaform_drawing::store::read_all`, `viaform_drawing::model::Drawing` (check the actual path of the type in `drawing/src/model.rs`).
- Produces:
  - `pub const ENTRY: &str = "make.json";`
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] #[serde(default)] pub struct Settings { pub format: String /* "viaform-make-settings" */, pub version: u64 /* 1 */, pub printer: String /* "Generic 256" */, pub bed_mm: [f64; 3] /* [256, 256, 256] */, pub nozzle_mm: f64 /* 0.4 */, pub layer_mm: f64 /* 0.2 */, pub material: String /* "PLA" */, pub overhang_deg: f64 /* 45 */, pub min_wall_mm: Option<f64> /* None = 2 x nozzle */, pub outputs: Outputs, pub parts: BTreeMap<String, PartSettings> }`
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] #[serde(default)] pub struct Outputs { pub step: bool, pub three_mf: bool, pub board: bool, pub drawings: bool, pub bom: bool, pub guide: bool, pub zip: bool }` (all `true` except `zip: false`)
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)] #[serde(default)] pub struct PartSettings { pub process: Option<String> /* "print" | "machine" | "buy" */, pub material: Option<String>, pub nozzle_mm: Option<f64>, pub orientation: Option<String> /* "print_face" | "as_modelled" */ }` (key: the part's source name, component or body)
  - `impl Settings { pub fn min_wall(&self) -> f64; pub fn validate(&self) -> Result<(), String> }` (refuses a non-positive bed side, nozzle outside 0.1 to 2.0 mm, overhang outside 0 to 90, and a newer `version` with "make.json was written by a newer ViaForm")
  - `pub fn read_from(path: &Path) -> Result<Option<Settings>, String>`, `pub fn write_into(path: &Path, s: &Settings) -> Result<(), String>` (the `core/src/asm/store.rs::write_into` pattern: every other entry raw-copied, `.viaform-make-part` then rename, refuses a file without `viaform.json`)
  - `pub struct Source { pub path: PathBuf, pub stem: String, pub ws: Workspace, pub assembly: Option<Assembly>, pub bom: Option<viaform_bom::Bom>, pub drawings: Vec<Drawing>, pub flow: Option<Flow>, pub settings: Settings, pub entries: BTreeMap<String, String>, pub renders: Option<PathBuf> }`
  - `impl Source { pub fn open(path: &Path, renders: Option<&Path>) -> Result<Source, String> }`: `entries` maps every zip entry name of the file to `sha256_hex` of its uncompressed bytes; `settings` is `read_from` or `Settings::default()`; `renders` is the given folder, else `<path>.viaform-data/renders` (the A3 convention: `/a/Foo.viaform` keeps renders in `/a/Foo.viaform-data/renders`) when it exists
  - `make/tests/fixture.rs`: `pub fn project(dir: &Path, with: Fixture) -> PathBuf` with `pub struct Fixture { pub board: bool, pub assembly: bool, pub drawing: bool, pub bom: bool, pub flow: bool }` and `Fixture::all()`. It builds a `Workspace::default()`, a 40 x 20 x 10 box "Base" and a 10 x 10 x 30 box "Arm" (`solid.box` with `body_name`, then each made a component with `component.create`, read its params in `engines/solidcraft/crates/engine/src/schema/component.rs`), saves with `core::project::save`, then writes: the sample board routed (`Workspace::new(true)` board, `pcb_execute("route.auto", {})`) when `board`; an `Assembly` with ground "Base" and one revolute joint "Rev1" parent "Base" child "Arm", origin [0, 0, 10], axis [0, 0, 1] (`Assembly::from_json`, then `store::write_into`) when `assembly`; a drawing with one A3 sheet and one front view of "Base" when `drawing`; a BOM with a made line `design:Arm` (process "fdm", material "PETG") and a bought line "M3x8 screw" priced 0.10 USD when `bom`; a `Flow` where every produced artifact is current when `flow` (`persist::write_into`).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn settings_survive_save_and_keep_other_entries() { /* fixture with assembly; write_into Settings{nozzle_mm: 0.6, ..}; read_from equals; assembly.json bytes unchanged */ }

#[test]
fn defaults_apply_when_the_project_has_no_make_json() {
    let p = fixture::project(&tmp(), Fixture::default());
    let s = viaform_make::Source::open(&p, None).unwrap();
    assert_eq!(s.settings.bed_mm, [256.0, 256.0, 256.0]);
    assert_eq!(s.settings.min_wall(), 0.8);
    assert!(s.entries.contains_key("design.solidcraft"));
}

#[test]
fn source_reads_every_entry_of_the_project() { /* Fixture::all(): assembly Some with 1 joint, bom Some, drawings len 1, flow Some, entries has assembly.json, bom.json, flow.json and a drawings/ key */ }

#[test]
fn bad_settings_are_refused_with_a_reason() { /* nozzle 0 -> Err contains "nozzle"; version 99 -> Err contains "newer ViaForm" */ }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make --test source`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `settings.rs`, `source.rs` and the fixture**

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-make`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git commit -m "Make settings saved as make.json in the project, and the bundle's source opened from the saved file with its assembly, BOM, drawings, pipeline and entry hashes" -- make/ Cargo.lock
```

---

### Task 3: Parts, STEP per part, 3MF per printed part with print hints

**Files:**
- Create: `make/src/parts.rs`
- Modify: `make/src/lib.rs`
- Test: `make/tests/parts.rs`

**Interfaces:**
- Consumes: `Source`, `Settings`, `Names`, `Check`; `ws.cad_execute("file.export_step", {"path", "bodies"})`; `ws.cad.world_state()` bodies (`ModelBody { name, .. }`, `mesh()`, `definition_name()`), `ws.cad.doc.print_face(&state, &body)`; `solidcraft_engine::io::{MeshObject, write_3mf_with}`; BOM `Line.made`, `Line.definitions`; `Assembly.components[].{name, bodies, pcb, proxy}`.
- Produces:
  - `#[derive(Serialize, Clone, Debug, PartialEq)] pub struct Part { pub key: String /* source name */, pub file: String /* claimed safe name */, pub bodies: Vec<String>, pub qty: u32, pub process: Process, pub material: String, pub nozzle_mm: f64, pub orientation: Orientation }`
  - `#[derive(Serialize, Clone, Copy, Debug, PartialEq)] #[serde(rename_all = "snake_case")] pub enum Process { Print, Machine, Buy, Unknown }`
  - `#[derive(Serialize, Clone, Debug, PartialEq)] #[serde(tag = "kind", rename_all = "snake_case")] pub enum Orientation { PrintFace { face: usize, down: [f64; 3] }, AsModelled }`
  - `pub fn list(src: &Source) -> (Vec<Part>, Vec<Check>)`: with an assembly, one part per component that has bodies and no `pcb` link and no `proxy`, grouped by component name (qty = placements); without one, one part per visible solid body, excluding the 3D board body named "PCB Board". Process: `PartSettings.process` first, else the BOM line whose `definitions` contains the key (`made.process` in `fdm`, `additive`, `sls`, `resin`, `sla`, `mjf` is Print; `milling`, `cnc` is Machine; a line with no `made` is Buy), else Unknown (treated as Print, warning `print.process_unknown`, hint "Choose Printed, Machined or Bought for {key} in Print Settings"). Material: part setting, else BOM `made.material`, else `settings.material`. Parts sorted by key before names are claimed.
  - `pub fn laid_mesh(src: &Source, part: &Part) -> Result<(Vec<[f64; 3]>, Vec<[u32; 3]>, Orientation, Option<Check>), String>`: the bodies' meshes merged; with a print face (`orientation` setting not `as_modelled`): rotated so `normal` maps to -Z (shortest rotation, a half turn about X when `normal` is +Z), lowest Z moved to 0, bounding box centre to X = Y = 0. Without one, or when `print_face` returns `Err` (face cut away), the mesh as modelled with its lowest Z at 0 and the warning `print.no_print_face` (hint "Mark the face that sits on the bed with Print Face in Design").
  - `pub fn write_step(src: &mut Source, part: &Part, out: &Path) -> Result<(), String>`: `parts/step/<file>.step` through `file.export_step` with `bodies`.
  - `pub fn write_3mf(src: &Source, part: &Part, out: &Path) -> Result<Option<Check>, String>`: `parts/3mf/<file>.3mf` from `laid_mesh`; one `MeshObject` named `part.key`; metadata in this order: `("Title", key)`, `("Application", "ViaForm")`, `("viaform:material", ..)`, `("viaform:nozzle_mm", "0.4")`, `("viaform:layer_mm", ..)`, `("viaform:orientation", "print_face" | "as_modelled")`, `("viaform:quantity", qty)`. Numbers written with `format!("{}", x)` of the f64 (shortest round trip).
  - `pub fn write_hints(parts: &[Part], s: &Settings, out: &Path) -> Result<(), String>`: `parts/print-hints.json`, `{"printer", "bed_mm", "layer_mm", "parts": [{file, key, qty, material, nozzle_mm, orientation, process}]}` for printed parts, sorted by file.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn every_part_gets_a_step_and_printed_parts_a_3mf() { /* Fixture::all(); list gives keys ["Arm", "Base"]; Arm Print (BOM fdm, PETG), Base Unknown with a print.process_unknown warning; write both STEP, both 3MF (Unknown prints); files exist; 3MF holds metadata viaform:material PETG for Arm */ }

#[test]
fn a_part_laid_on_its_print_face_rests_at_z_zero() { /* body.print_face on Arm at a side face point [5, 0, 15]; laid_mesh min z == 0 (1e-6), the face normal maps to -Z, orientation PrintFace */ }

#[test]
fn part_without_print_face_is_written_as_modelled_with_a_warning() { /* no print face: Orientation::AsModelled, check id print.no_print_face, severity Warning, hint not empty */ }

#[test]
fn step_and_3mf_are_byte_identical_across_builds() { /* write each twice into two folders from two Source::open of the same file; bytes equal */ }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make --test parts`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `parts.rs`**

Build the `MeshObject` the way `solidcraft_io::export_with_parts` builds it for `Format::ThreeMf` (read it first; standard quality, no colours). If `Session::doc` or `Document::print_face` is not reachable from outside the engine, stop and report: A5 does not edit SolidCraft (track B owns it).

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-make --test parts`
Expected: PASS. If the determinism test fails on STEP, find the varying field (diff the two files), report it; do not post-process STEP text.

- [ ] **Step 5: Commit**

```bash
git commit -m "Make bundle parts: one STEP per part, one 3MF per printed part laid on its print face with material, nozzle and orientation inside, and the print hints file" -- make/src/parts.rs make/src/lib.rs make/tests/parts.rs
```

---

### Task 4: Printability checks

**Files:**
- Create: `make/src/print.rs`
- Modify: `make/Cargo.toml` (`viaform-generative.workspace = true`), `make/src/lib.rs`
- Test: `make/tests/print.rs`

**Interfaces:**
- Consumes: `parts::laid_mesh`, `viaform_generative::solid::{Mesh, checks::{check, CheckRequest, Status}}` (the checks Generate's maps paint, `generative/src/solid/checks.rs`).
- Produces:
  - `pub fn check_part(part: &Part, laid: &(Vec<[f64; 3]>, Vec<[u32; 3]>), s: &Settings) -> Vec<Check>`: `CheckRequest { process: "additive", build: Some([0, 0, 1]), overhang: s.overhang_deg, min_wall: Some(part nozzle x 2 or s.min_wall_mm), max_bodies: usize::MAX, ..Default::default() }`. Mapping, every check targets `Target { stage: "design", object: Some(first body) }`:
    - `watertight` or `manifold` Fail: error `print.watertight` / `print.manifold`, hint "Repair {key} in Design: close the open edges or remove the doubled faces".
    - `overhangs` Fail or Warning: warning `print.overhang`, detail with the share and the flattest angle from the generative check, hint "Turn {key} with Print Face in Design, or allow supports in your slicer".
    - `min_wall` Fail or Warning: warning `print.min_wall`, hint "Thicken walls under {limit} mm in {key}, or choose a {nozzle/2} mm nozzle in Print Settings".
    - bed fit computed here from the laid bounding box: any side over `bed_mm` gives error `print.bed_fit`, detail "{key} is {x} x {y} x {z} mm; the bed is {bx} x {by} x {bz} mm", hint "Split {key} in Design, turn it with Print Face, or choose a larger printer in Print Settings". When it only fits turned 90 degrees about Z, it is not an error: the hint file notes `"turn_on_bed": 90`.
  - Only parts with `Process::Print` or `Unknown` are checked; `generative`'s `seconds` field is never written to any file.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_part_larger_than_the_bed_is_an_error_with_a_hint() { /* bed 30x30x30; Arm 10x10x30 fits, Base 40x20x10 errs print.bed_fit Error; hint contains "Split" */ }

#[test]
fn bed_fit_uses_the_laid_orientation() { /* bed 35x35x20: Arm upright (30 tall) does not fit; print face on its side face: fits, no print.bed_fit */ }

#[test]
fn thin_walls_and_overhangs_are_warnings_not_errors() { /* a 0.5 mm thick plate 20x20 (solid.box) as printed part; min_wall 0.8: print.min_wall Warning; an overhang test body (box rotated 60 deg about X by solid.move rotate, check the param name in solid.move schema) gives print.overhang Warning; no Error in the list */ }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make --test print`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `print.rs`**

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-make --test print`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git commit -m "Make printability checks: overhang and thin walls warn with a fix, open meshes and parts larger than the bed block the export" -- make/src/print.rs make/src/lib.rs make/Cargo.toml make/tests/print.rs Cargo.lock
```

---

### Task 5: Board files, DRC, ERC and routing (after A1 Task 4)

**Files:**
- Create: `make/src/board.rs`
- Modify: `make/Cargo.toml` (`viaform-pcb.workspace = true`), `make/src/lib.rs`
- Test: `make/tests/board.rs`

**Interfaces:**
- Consumes (A1): `src.ws.pcb.project: viaform_pcb::Project`; `viaform_pcb::fab::{gerbers, drills, fab_notes, pnp_csv, file_base}` (`pcb/src/fab.rs`), `viaform_pcb::kicad::export_pcb`, `viaform_pcb::checks::{erc, drc, ratsnest, Finding { code, message, severity, objects }}`; `src.ws.link_state()["out_of_date"]`.
- Produces:
  - `pub fn has_board(src: &Source) -> bool`: the project has at least one component.
  - `pub fn write_board(src: &Source, out: &Path) -> Result<Vec<String>, String>`: `board/gerber/` gets `gerbers` plus `fab_notes`, `board/drill/` gets `drills`, `board/<base>-pos.csv` gets `pnp_csv`, `board/<base>.kicad_pcb` gets `export_pcb`. Returns the relative paths written, sorted. The BOM of the board is not written here (the project `bom.csv` holds it, Task 6).
  - `pub fn check_board(src: &mut Source) -> Vec<Check>`: each ERC and DRC `Finding` becomes a check `board.erc.<code>` / `board.drc.<code>` with severity from `finding.severity` (`error` to Error, anything else to Warning), detail = `message`, target `{stage: "electronics", object: first object id as text}`, hint from this table (fallback "Open the board in Electronics and fix it, then run Check"):

    | code | hint |
    |---|---|
    | clearance | "Move the track or pad apart, or lower the clearance in Design Rules" |
    | track_width | "Widen the track to the rule, or change the net class" |
    | annular_ring, drill_size | "Use a larger pad or a smaller drill in Design Rules" |
    | hole_to_hole | "Move one of the holes" |
    | edge_clearance, outside_board | "Move the part inside the outline, away from the edge" |
    | duplicate_reference | "Rename one of the parts" |
    | pin_unconnected | "Wire the pin, or mark it not connected" |
    | footprint_missing, footprint_not_on_board | "Run Update Board in Electronics" |
    | plane_* | "Check the zone's net and refill zones" |

    plus `board.unrouted` (error) when `ratsnest` is not empty: "{n} connections are not routed", hint "Route them in Electronics (Autoroute or Route)"; plus `board.link_stale` (warning) when `out_of_date`: hint "Send the board to 3D again in Electronics".

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_routed_board_writes_gerber_drill_placement_and_kicad() { /* Fixture{board: true}; write_board lists board/gerber/*.gbr (at least F_Cu and Edge_Cuts files: assert names from fab::gerbers keys), board/drill/*.drl, board/<base>-pos.csv, board/<base>.kicad_pcb; no .odb or ipc file anywhere */ }

#[test]
fn an_unrouted_board_blocks_with_a_hint() { /* Workspace::new(true) board not routed: board.unrouted Error, hint mentions Autoroute */ }

#[test]
fn drc_findings_keep_their_severity_and_get_a_hint() { /* routed sample, move a footprint onto another (footprint.move) to make a clearance finding: board.drc.clearance Error with the table hint; every board check has a non-empty hint */ }

#[test]
fn board_files_are_byte_identical_across_builds() { /* write twice from two Source::open */ }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make --test board`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `board.rs`**

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-make --test board`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git commit -m "Make bundle board: Gerber, drill, pick and place and KiCad files from viaform-pcb, with DRC, ERC and unrouted connections as checks that say how to fix them" -- make/src/board.rs make/src/lib.rs make/Cargo.toml make/tests/board.rs Cargo.lock
```

---

### Task 6: `bom.csv`, priced coverage, drawings PDF and DXF

**Files:**
- Create: `make/src/bomout.rs`, `make/src/drawings.rs`
- Modify: `make/src/lib.rs`
- Test: `make/tests/bomout.rs`, `make/tests/drawings.rs`

**Interfaces:**
- Consumes: `viaform_bom::{rollup, export::table, Bom, Line}`, `Rollup.totals.{missing_price, unsourced, lines, bought_lines}`, `LineRoll.{id, unit_price, supplier, excluded, made}`; `viaform_drawing::{Draw, call}` ops `open {path, id}`, `update {revision}` or `Draw::refresh(&cad, None, true)`, `orphans`, `export.pdf {path}`, `export.dxf {sheet, path}`, `drawing.get` (sheet ids and names).
- Produces:
  - `pub fn write_bom(src: &Source, built_on: &str, out: &Path) -> Result<(), String>`: `bom.csv` = `table(bom, &rollup(bom, built_on))`. Without a BOM: nothing written and info `bom.none`, hint "Open the Bill of Materials to gather the parts".
  - `pub fn check_bom(src: &Source, built_on: &str) -> (Vec<Check>, Coverage)` with `#[derive(Serialize, Clone, Debug, PartialEq)] pub struct Coverage { pub bought_lines: usize, pub priced: usize, pub share: f64 }`: one warning `bom.unpriced` listing the line ids without a price (hint "Refresh prices in the Bill of Materials, or type a price"), one warning `bom.unsourced` for bought lines with no offer (hint "Pick a supplier for each, or mark them Made"). Excluded lines are not counted. Targets `{stage: "bom", object: first line id}`.
  - `pub fn write_drawings(src: &mut Source, names: &mut Names, out: &Path) -> Result<(Vec<String>, Vec<Check>), String>`: per drawing (sorted by id): open in a `Draw` on the project path, refresh against `src.ws.cad` synchronously, `drawings/<name>.pdf` with all sheets, `drawings/<name>-<sheet name>.dxf` per sheet (both names claimed through `names`). Each orphan gives warning `drawing.orphan` (detail = its `why`, hint "Reattach or delete it in the drawing's Review list", target `{stage: "drawing", object: drawing id}`). No drawing: info `drawing.none`, hint "Create a drawing from the design to include it".

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn bom_csv_is_the_table_for_the_build_date() { /* Fixture{bom}; bom.csv equals viaform_bom::export::table(&bom, &rollup(&bom, "2026-11-27")) byte for byte; written twice: equal */ }

#[test]
fn unpriced_lines_are_one_warning_with_their_ids() { /* add a bought line without offers: bom.unpriced Warning detail contains its id; coverage bought_lines 2, priced 1, share 0.5 */ }

#[test]
fn drawings_export_as_pdf_and_dxf_and_orphans_warn() { /* Fixture{drawing}; files drawings/<name>.pdf (lopdf loads, 1 page), drawings/<name>-<sheet>.dxf (starts with "  0\nSECTION"); add a dimension on a Base edge, then delete Base's feature so it orphans: drawing.orphan Warning */ }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make --test bomout --test drawings`
Expected: FAIL to compile.

- [ ] **Step 3: Implement both modules** (`lopdf` as a dev-dependency in `make/Cargo.toml`)

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-make`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git commit -m "Make bundle bill of materials priced for the build date with its coverage, and every drawing as PDF and DXF with orphaned annotations listed" -- make/src/bomout.rs make/src/drawings.rs make/src/lib.rs make/Cargo.toml make/tests/bomout.rs make/tests/drawings.rs Cargo.lock
```

---

### Task 7: Assembly guide: order from joints, exploded steps, cover render

**Files:**
- Create: `make/src/guide.rs`
- Modify: `drawing/src/pdf.rs` (additive: `PdfImage`, `write_pdf_pages`; `write_pdf` delegates with no images), `make/Cargo.toml` (`png = "0.17"`, `miniz_oxide = "0.9"`), `make/src/lib.rs`
- Test: `make/tests/guide.rs`, `drawing/tests/pdf.rs` (one test added; if the file is named otherwise, the existing PDF test file)

**Interfaces:**
- Consumes: `Assembly { ground, components[].{id, name, bodies, parts[].{part, bom_line, qty}}, joints[].{id, kind, parent, child, origin, axis} }`; `viaform_drawing` ops `drawing.new {size: "A4", orientation: "landscape"}`, `sheet.add`, `sheet.title`, `view.base {sheet, bodies, orientation: "iso_front_right", at}`, `annot.text`, `table.bom`, `sheet.scene`; `solid.move {bodies, translate}` and `undo` on `src.ws.cad`; renders `index.json` (`{version, renders: [{name, png, designRevision?, pinned, created}]}`, A3's `RenderStore`).
- Produces:
  - `#[derive(Serialize, Clone, Debug, PartialEq)] pub struct Step { pub number: usize, pub component: String, pub parent: Option<String>, pub joint: Option<String>, pub kind: Option<String>, pub explode: [f64; 3] }`
  - `pub fn order(asm: &Assembly) -> (Vec<Step>, Vec<Check>)`: step 1 places `ground` (else the first component by name, with warning `guide.no_ground`, hint "Ground one component in Assemble"). Breadth first over joints in `asm.joints` order: a joint whose parent is placed and child is not adds the child. Components never reached come last in name order, each with warning `guide.unjoined`, hint "Join {name} to the assembly in Assemble (J)". A joint whose child is already placed (a loop) adds nothing.
  - Explode vector: for a joint with a non-zero axis `a`, `±a` normalised, the sign making `dot(child centre - parent centre, a) >= 0`; otherwise the unit vector from parent centre to child centre; otherwise +Z. Length `max(10, 0.6 x child bbox diagonal)` mm. Centres are body bounding box centres from the world state.
  - `pub fn cover(src: &Source) -> (Option<(String, Vec<u8>)>, Vec<Check>)`: the most recent pinned render (largest `created`) whose `designRevision` equals the design's current revision name in `flow` (`design.model` revision name); none pinned: warning `guide.cover_missing`, hint "Render the assembly in Render and pin the image for the guide cover"; pinned but older revision: use it, warning `guide.cover_stale`, hint "Render again in Render: the cover shows {rev}". Returns the PNG file name and bytes.
  - `pub fn write_guide(src: &mut Source, out: &Path) -> Result<Vec<Check>, String>`: `guide/assembly-guide.pdf`, A4 landscape pages: page 1 cover (title = project stem, the cover image fitted in a 250 x 140 mm box when present, text "Nothing is ordered automatically"), then one page per step: title "Step {n} of {total}: join {component} to {parent} ({kind}, {joint})" or "Step 1: place {component}", an iso view of the bodies of steps 1 to n with step n's bodies moved by `explode` (move, draw, `undo`), and a parts table of that component's `parts` (item, part, qty). When a cover is used, the PNG is copied to `source/renders/<file>`. No assembly: nothing written, info `guide.no_assembly`, hint "Join the parts in Assemble to get an assembly guide".
  - In `drawing/src/pdf.rs`: `pub struct PdfImage { pub rgb: Vec<u8>, pub width: u32, pub height: u32, pub rect_mm: [f64; 4] }` and `pub fn write_pdf_pages(pages: &[(String, Scene, Vec<PdfImage>)]) -> Result<Vec<u8>>`: each image an `/XObject /Image` (`/DeviceRGB`, 8 bits, `/FlateDecode` via `miniz_oxide` at level 6), drawn under the scene's strokes; `write_pdf(scenes)` returns exactly `write_pdf_pages` with empty image lists. PNG decoding (`png` crate, RGBA flattened on white) stays in `make/src/guide.rs`.

- [ ] **Step 1: Write the failing tests**

```rust
// make/tests/guide.rs
#[test]
fn order_follows_the_joints_from_ground() { /* Assembly ground A; joints in order J1 A->B, J2 B->C, J3 A->D; component E unjoined: steps A, B (J1), C (J2, parent B placed), D (J3), E last; one guide.unjoined Warning for E with a hint */ }

#[test]
fn explode_moves_along_the_joint_axis_away_from_the_parent() { /* fixture: Rev1 axis [0,0,1], Arm above Base: explode z > 0, |explode| >= 10 */ }

#[test]
fn the_guide_has_a_cover_and_one_page_per_step_and_leaves_the_design_unchanged() { /* Fixture::all(); write_guide; lopdf page count == 1 + 2; world_state body bboxes equal before and after */ }

#[test]
fn a_pinned_render_of_this_revision_is_the_cover() { /* renders dir with index.json {version:1, renders:[{name:"Hero", png:"a.png", designRevision:<current>, pinned:true, created: 10}]} and a 4x4 PNG; guide PDF contains "/Subtype /Image"; source/renders/a.png written; no guide.cover_* check */ }

#[test]
fn the_guide_is_byte_identical_across_builds() { }

// drawing/tests/pdf.rs (added)
#[test]
fn write_pdf_is_unchanged_by_the_image_path() { /* for the palm fixture scenes already used in this file: write_pdf(s) == write_pdf_pages(s with empty images) */ }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make --test guide && cargo test -p viaform-drawing write_pdf_is_unchanged`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `write_pdf_pages` in `drawing/src/pdf.rs`, then `guide.rs`**

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-drawing && cargo test -p viaform-make`
Expected: PASS (every existing drawing PDF test still byte-identical).

- [ ] **Step 5: Commit (the drawing hunk alone first)**

```bash
git commit -m "Drawing PDF writer can place raster images under a sheet, and writes the same bytes as before when there are none" -- drawing/src/pdf.rs drawing/tests/pdf.rs
git commit -m "Assembly guide PDF: steps in the order the joints give from the grounded part, each new part shown exploded along its joint, the pinned render of this design revision on the cover" -- make/src/guide.rs make/src/lib.rs make/Cargo.toml make/tests/guide.rs Cargo.lock
```

---

### Task 8: Revision consistency, `check`, `build`, `verify`

**Files:**
- Create: `make/src/revisions.rs`, `make/src/build.rs`
- Modify: `make/src/lib.rs`
- Test: `make/tests/build.rs`

**Interfaces:**
- Consumes: every module above; `Flow::{graph, status, revision, revision_name, action, reason}`, `graph.artifact("make.bundle").consumes` (check the field name in `core/src/flow/graph.rs:49`), `persist` revisions for fingerprints (`Flow::revisions(id)` JSON).
- Produces:
  - `pub fn check_revisions(src: &Source) -> (Vec<SourceRev>, Vec<Check>)`: for each input of `make.bundle` except `train.policy` (out of scope): `SourceRev` from the flow; status `stale` gives error `rev.stale` (detail = `reason`, hint = `action` label, e.g. "Re-run on Frame v12", target its stage), `failed` error `rev.failed`, `running` error `rev.running` (hint "Wait for {label} to finish, or stop it"), `empty` info. Missing entries: flow revision > 0 for `assemble.assembly` but no `assembly.json`, or for `electronics.board` but the board has no component: error `rev.missing_entry`, detail "The saved file has no {what}, although {revision_name} exists", hint "Save the project again, then build". No `flow.json`: info `rev.no_pipeline`, sources empty.
  - `#[derive(Serialize, Clone, Debug, PartialEq)] pub struct Report { pub checks: Vec<Check>, pub errors: usize, pub warnings: usize, pub coverage: Option<Coverage>, pub parts: Vec<Part>, pub files: Vec<FileEntry>, pub dir: Option<String>, pub zip: Option<String>, pub manifest_sha256: Option<String> }`
  - `pub struct Request { pub project: PathBuf, pub renders: Option<PathBuf>, pub out: Option<PathBuf>, pub built_on: String, pub settings: Option<Settings> /* overrides make.json for this build */ }`
  - `pub type Progress<'a> = &'a mut dyn FnMut(u64, u64, &str) -> bool;` (done, total, label; `false` cancels with `Err("cancelled")`)
  - `pub fn check(req: &Request, tick: Progress) -> Result<Report, String>`: opens the source, runs revision, part, print, board, BOM, drawing and guide checks (the guide's order and cover checks, no PDF), sorts them; writes nothing.
  - `pub fn build(req: &Request, tick: Progress) -> Result<Report, String>`: `check` first; with any error returns the report with `dir: None` and writes nothing. Output folder rules: `out` must not be inside the project's `.viaform-data` folder; if `out` exists and holds no `manifest.json` of format `viaform-make`, error check `output.foreign` (hint "Choose an empty folder or an earlier bundle"); everything is written to `<out>.part` (removed first if left over), then the old `out` removed and `.part` renamed. Writes in order: `source/<stem>.viaform` (byte copy), parts, print hints, board, BOM, drawings, guide, `checks.json` (the sorted checks and coverage), then `manifest.json` (`hash_tree(.part, ["manifest.json"])`, `entries` from the source, `sources` from `check_revisions`, `settings` as JSON, `app` = `env!("CARGO_PKG_VERSION")`, `notice` "Nothing is ordered automatically"), then the zip when `settings.outputs.zip`. Progress total = number of files planned + 2; the label names the file being written ("Writing parts/3mf/Arm.3mf"). A cancel or failure removes `.part`.
  - `#[derive(Serialize, Clone, Debug, PartialEq)] pub struct Verify { pub same: bool, pub differing: Vec<String>, pub missing: Vec<String>, pub extra: Vec<String>, pub entries_match: bool }`
  - `pub fn verify(bundle: &Path, tick: Progress) -> Result<Verify, String>`: reads the manifest, checks `source/<stem>.viaform` entry hashes against `entries`, rebuilds with `Request { project: source copy, renders: source/renders when present, out: scratch, built_on: manifest.built_on, settings: manifest.settings }`, compares every `FileEntry` except `source/` paths (they are copies, compared by `entries_match`).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_full_project_builds_every_section_and_verifies() {
    let p = fixture::project(&tmp(), Fixture::all());
    let out = tmp().join("bundle");
    let r = viaform_make::build(&req(&p, &out), &mut |_, _, _| true).unwrap();
    assert_eq!(r.errors, 0, "{:#?}", r.checks);
    for f in ["manifest.json", "checks.json", "bom.csv", "parts/print-hints.json", "guide/assembly-guide.pdf"] { assert!(out.join(f).exists(), "{f}"); }
    assert!(r.files.iter().any(|f| f.path.starts_with("parts/step/")));
    assert!(r.files.iter().any(|f| f.path.starts_with("parts/3mf/")));
    assert!(r.files.iter().any(|f| f.path.starts_with("board/gerber/")));
    assert!(r.files.iter().any(|f| f.path.ends_with(".kicad_pcb")));
    assert!(r.files.iter().any(|f| f.path.starts_with("drawings/") && f.path.ends_with(".dxf")));
    assert!(r.checks.iter().filter(|c| c.severity != Severity::Info).all(|c| !c.hint.is_empty()));
    let v = viaform_make::verify(&out, &mut |_, _, _| true).unwrap();
    assert!(v.same && v.entries_match, "{v:?}");
}

#[test]
fn two_builds_on_different_days_differ_only_by_date_driven_files() { /* built_on 2026-11-27 and 2027-06-01: every file equal except bom.csv (if ages changed) and manifest.json; same built_on: all equal */ }

#[test]
fn an_error_blocks_the_export_and_writes_nothing() { /* bed 10x10x10: build returns errors > 0, dir None, out does not exist, out.part does not exist */ }

#[test]
fn warnings_never_block() { /* Fixture without print faces (warnings only): dir Some */ }

#[test]
fn missing_entry_the_flow_knows_is_an_error() { /* Fixture::all(), then rewrite the zip without assembly.json (copy entries except it): rev.missing_entry Error, hint "Save the project again, then build" */ }

#[test]
fn a_stale_input_is_an_error_with_the_pipeline_action() { /* flow where design.model moved after assemble.assembly was built: rev.stale Error on assemble.assembly, hint equals flow.action label */ }

#[test]
fn design_only_project_exports_parts_and_bom() { /* Fixture{bom: true} only: no error; infos drawing.none, guide.no_assembly and board.none (hint "Lay out a board in Electronics to include it"); parts and bom.csv written; no board/ folder */ }

#[test]
fn cancel_leaves_no_partial_bundle() { /* tick returns false at the 3rd call: Err("cancelled"); neither out nor out.part exists */ }

#[test]
fn refuses_to_overwrite_a_folder_that_is_not_a_bundle() { /* out holds notes.txt: output.foreign Error, notes.txt still there */ }

#[test]
fn a_tampered_bundle_fails_verify_and_names_the_file() { /* build, then append a byte to bom.csv: verify same false, differing ["bom.csv"] */ }
```

(`board.none` is the info `build` adds when `has_board` is false; add it to Task 5's `board.rs` as `pub fn skipped() -> Check`.)

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make --test build`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `revisions.rs` and `build.rs`**

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-make && cargo test --workspace --exclude viaform-node`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git commit -m "Make bundle checks the pipeline revisions, blocks only on errors, writes the whole bundle into a side folder renamed into place with its manifest, and verifies a bundle by rebuilding it from the project inside" -- make/src/revisions.rs make/src/build.rs make/src/board.rs make/src/lib.rs make/tests/build.rs
```

---

### Task 9: Make job and C bridge, attached to `make.bundle`

**Files:**
- Create: `make/src/job.rs`, `bridge/src/make.rs`, `bridge/include/viaform_make.h`
- Modify: `make/src/lib.rs`, `bridge/Cargo.toml` (one line `viaform-make.workspace = true`), `bridge/src/lib.rs` (one line `mod make;`), `bridge/include/module.modulemap` (one line `header "viaform_make.h"`)
- Test: `make/tests/job.rs`, `bridge/src/make.rs` tests

**Interfaces:**
- Consumes: `check`, `build`, `verify`, `Request`; `viaform_core::flow::{Worker, Poll}`, `Flow::{job_start, attach}`; `VfFlow`'s `pub(crate) flow: Flow` (A1 Task 8 makes the field `pub(crate)`; if it has not landed, make that one-word change in `bridge/src/flow.rs` as its own commit); `guard`, `out`, `text`, `sc_string_free` conventions of `bridge/src/drawing.rs`.
- Produces:
  - `pub enum Mode { Check, Build, Verify(PathBuf) }`
  - `pub struct MakeJob` with `pub fn start(mode: Mode, req: Request) -> MakeJob` (spawns a thread), `pub fn poll(&self) -> JobPoll` (`#[derive(Serialize)] pub struct JobPoll { pub state: String /* running|done|failed|cancelled */, pub done: u64, pub total: u64, pub label: String, pub error: Option<String> }`), `pub fn cancel(&self)`, `pub fn take(&self) -> Option<Result<serde_json::Value, String>>` (the `Report` or `Verify` as JSON, once), and `Drop` cancels and joins.
  - `pub struct MakeWorker(Arc<..>)` implementing `Worker`: `poll()` maps `JobPoll` (`finished` `Ok(Some("{n} files, {e} errors, {w} warnings"))` for a build, `Err(msg)` on failure), `cancel()` reaches the same flag.
  - C ABI (`bridge/include/viaform_make.h`, every string freed with `sc_string_free`):
    - `VfMakeJob *vf_make_start(const char *mode, const char *params_json, VfFlow *flow, char **error)`: `mode` is `check`, `build` or `verify`; params `{project, renders?, out?, built_on, settings?, bundle?}`; with a non-null `flow` and mode `build`, starts `job_start("make.bundle", "Packaging", "Make bundle", now)` and attaches a `MakeWorker`; null with `*error` set on bad params.
    - `char *vf_make_poll(const VfMakeJob *job)`, `void vf_make_cancel(VfMakeJob *job)`, `char *vf_make_finish(VfMakeJob *job)` (`{"ok": report}` or `{"error", "code"}`; code `running` while not finished, `cancelled` after a cancel), `void vf_make_free(VfMakeJob *job)`.
    - `char *vf_make_settings_read(const char *project)` (`{"ok": settings}`, defaults when absent) and `char *vf_make_settings_write(const char *project, const char *settings_json)` (`{"ok": true}` or `{"error"}`).

- [ ] **Step 1: Write the failing tests**

```rust
// make/tests/job.rs
#[test]
fn a_build_job_reports_progress_and_finishes_with_the_report() { /* start Build on Fixture::all(); poll until done (timeout 60 s); done == total; take() Some(Ok(v)) with v["errors"] == 0 */ }

#[test]
fn cancelling_a_job_removes_the_partial_folder() { /* start, cancel at once, wait for state cancelled, out and out.part absent */ }

// bridge/src/make.rs tests
#[test]
fn make_job_registers_on_the_pipeline() { /* vf_flow_new_sample, vf_make_start("build", params, flow), tick vf_flow_tick until the job id appears in ended; the make.bundle revision count went up by one */ }

#[test]
fn settings_round_trip_through_the_bridge() { }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-make --test job && cargo test -p viaform-ffi make`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `job.rs`, `bridge/src/make.rs` and the header**

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-make && cargo test -p viaform-ffi && cargo test --workspace --exclude viaform-node && scripts/build-bridge.sh`
Expected: PASS, bridge library built.

- [ ] **Step 5: Commit (registration lines first)**

```bash
git commit -m "Register the make bridge module and header" -- bridge/Cargo.toml bridge/src/lib.rs bridge/include/module.modulemap Cargo.lock
git commit -m "Make bundle runs as a pipeline job on make.bundle with progress and cancel, through vf_make_start, poll, cancel and finish, and make.json reads and writes through the bridge" -- make/src/job.rs make/src/lib.rs make/tests/job.rs bridge/src/make.rs bridge/include/viaform_make.h
```

---

### Task 10: Swift model, engine wrapper, `make.json` after save, self test

**Files:**
- Create: `apple/Shared/Make/MakeEngine.swift`, `apple/Shared/Make/MakeModel.swift`, `apple/Shared/Make/MakeFile.swift`, `apple/Shared/Make/MakeSelfTest.swift`, `apple/Shared/Make/MakeChecksList.swift`
- Modify: `apple/Shared/Flow/ProjectFiles.swift` (one line after `DrawingFile.writeAll`: `if let e = await MakeFile.write(into: url, design: c.design) { c.bom.say(e, error: true); return false }`), `apple/Shared/Model/SelfTest.swift` (one line running `MakeSelfTest.checks()`)
- Test: `MakeSelfTest` in the Mac and iPad self tests

**Interfaces:**
- Consumes: Task 9 C functions; `FlowModel` and its Rust handle (`RustFlow.rawHandle`, added by A1 Task 9; if absent, add `var rawHandle: OpaquePointer? { handle }` to `apple/Shared/Flow/FlowService.swift` as its own commit); `ProjectFiles.save(_:in:)`, `ProjectFiles.isEdited`; `DesignModel`.
- Produces:
  - `struct MakeCheck: Decodable, Identifiable, Hashable { let id: String; let area: String; let severity: Severity; let title: String; let detail: String; let hint: String; let target: MakeTarget?; enum Severity: String, Decodable { case error, warning, info } }` (`Identifiable.id` is `"\(id)|\(title)"`), `struct MakeTarget: Decodable, Hashable { let stage: String; let object: String? }`
  - `struct MakeReport: Decodable { let checks: [MakeCheck]; let errors: Int; let warnings: Int; let coverage: MakeCoverage?; let parts: [MakePart]; let files: [MakeFileEntry]; let dir: String?; let zip: String?; let manifest_sha256: String? }`, `MakePart { key, file, qty, process, material, nozzle_mm }`, `MakeFileEntry { path, sha256, bytes }`, `MakeCoverage { bought_lines, priced, share }`, `MakeVerify { same, differing, missing, extra, entries_match }`
  - `struct MakeSettings: Codable, Equatable` mirroring Rust `Settings` (snake_case keys via `CodingKeys`), `MakeOutputs`, `MakePartSettings`
  - `final class MakeJobHandle: @unchecked Sendable` with `poll() -> (state: String, done: Int, total: Int, label: String, error: String?)`, `cancel()`, `finish() throws -> Data`; `enum MakeEngine { static func start(_ mode: String, _ params: [String: Any], flow: OpaquePointer?) throws -> MakeJobHandle; static func readSettings(_ project: URL) -> MakeSettings; static func writeSettings(_ s: MakeSettings, into project: URL) -> String? }`
  - `@MainActor @Observable final class MakeModel` with `var settings: MakeSettings`, `var report: MakeReport?`, `var verify: MakeVerify?`, `var running: (label: String, done: Int, total: Int)?`, `var message: String?`, `var outputFolder: URL?`, `static let notice = String(localized: "Nothing is ordered automatically")`, and actions `runChecks(project: URL?)`, `build(project: URL?, save: () async -> URL?)` (when the project is unsaved or edited, awaits `save` first; the Build button title is "Save and Build" then), `verifyBundle(_ dir: URL)`, `stop()` (Command-period), `open(_ check: MakeCheck, go: (Workspace, String?) -> Void)` (maps `target.stage` to a `Workspace`; `bom` opens the BOM panel, `drawing` the drawing mode), `var canExport: Bool { report.map { $0.errors == 0 } ?? false }`, `var errorCount`, `var warningCount`. `built_on` is today's date in the user's calendar, `yyyy-MM-dd` (ISO 8601, Gregorian, `en_US_POSIX`). Polling: a main-actor `Task` every 0.1 s.
  - `enum MakeFile { static func register(_ m: MakeModel, design: DesignModel); static func write(into url: URL, design: DesignModel) async -> String? }` (off the main actor, through `MakeEngine.writeSettings`)
  - `MakeChecksList` (shared SwiftUI): rows with an SF Symbol per severity (`xmark.octagon.fill`, `exclamationmark.triangle.fill`, `info.circle`) and a text label so colour is never the only cue, title, detail, hint in secondary text, and a "Fix" button when `target` is set; grouped Errors, Warnings, Notes.
  - `MakeSelfTest.checks() -> [(Bool, String)]`: on a temporary project made through the models (two boxes, saved): "make checks run on the saved project", "a part larger than the bed is an error and Build is disabled", "a warning does not disable Build", "every warning has a fix hint", "the bundle is written with a manifest", "verify finds the bundle the same", "make.json survives a project save", "the notice reads Nothing is ordered automatically".

- [ ] **Step 1: Write the self test checks in `MakeSelfTest.swift`** (as listed above, driving `MakeModel` and `ProjectFiles.save`), and the one-line hook in `SelfTest.swift`.

- [ ] **Step 2: Build and run the Mac self test to see them fail**

Run: `cd apple && xcodegen generate` then the Mac build and self test (Commands table).
Expected: compile errors for the missing types.

- [ ] **Step 3: Implement the five files and the `ProjectFiles.swift` line**

- [ ] **Step 4: Run the Mac and iPad self tests**

Expected: no `FAIL` line on either.

- [ ] **Step 5: Commit (shared one-liners with the hunk-only procedure)**

```bash
git commit -m "Make model on the Apple side: checks, build and verify as background jobs, settings saved with the project, and its self test" -- apple/Shared/Make apple/ViaForm.xcodeproj
git commit -m "Project saves write the make settings, and the self test runs the Make checks" -- apple/Shared/Flow/ProjectFiles.swift apple/Shared/Model/SelfTest.swift
```

---

### Task 11: Mac Make workspace (Fusion)

**Files:**
- Create: `apple/Desk/MakeWorkspaceMac.swift`
- Modify: `apple/Desk/StageDetail.swift` (`MakeStage` body hosts `MakeWorkspaceMac`; the old buttons move into its EXPORT panel), `apple/Desk/ProjectWindow.swift` (one line: `MakeStage` receives the window's project URL and save closure if it cannot reach them through `StageActions`; prefer `StageActions` and no edit), `apple/Shared/Resources/Localizable.xcstrings` (own entries only, French for the notice and the panel names)
- Test: `apple/Desk/MacChromeSelfTest.swift` is shared with other lots: add Mac checks inside `MakeSelfTest` under `#if os(macOS)` instead

**Interfaces:**
- Consumes: `MakeModel`, `MakeChecksList`, `FlowModel`, `StageActions` (`open(_:)`, `model`, `pcb`), the existing ribbon and browser styles (`StageRibbon`, `BrowserSidebar`, `VFSurface`), the design canvas the window already shows for `.make` (`ProjectWindow.swift:559`).
- Produces (layout as Fusion's Manufacture workspace, `fusion-desktop.md` 2.12, and its command dialog, 1.9):
  - Ribbon tab MAKE with panels: SETUP (Print Settings: printer, bed size, nozzle, layer, material, overhang, minimum wall; Part Settings for the selected part: process Printed / Machined / Bought, material, nozzle, orientation Print Face / As Modelled), CHECK (Run Checks, on a shortcut free in `apple/Desk/DeskKeys.swift`), PACKAGE (Build Package: opens the dialog), ACTIONS (Verify Bundle, Reveal in Finder, Export as Zip), EXPORT (the existing Export Design, Bill of Materials, Export KiCad Board).
  - Browser on the left, "Make" root with folders Parts, Board, Drawings, Bill of Materials, Assembly Guide, Manifest; each row shows a status glyph as Fusion's CAM browser (green check written, orange "needs build" when the last report is older than the last save, red when it has an error check), counts ("Parts 2", "Gerber 9"). Selecting a part highlights its bodies in the canvas.
  - Build Package dialog on the right (Fusion command dialog): output folder (`NSOpenPanel` folder chooser, default `<project folder>/<stem> make`), outputs checkboxes (STEP, 3MF, Board, Drawings, BOM, Guide, Zip), build date read-only, the error and warning counts, OK titled "Build" or "Save and Build", disabled with the reason "Fix {n} errors first" while errors exist (`vfDisabled(_:reason:)`), Cancel.
  - Bottom panel "Checks" (`MakeChecksList`), opening by itself after a check run with errors, Fix navigates.
  - Progress: the job shows in the pipeline jobs list (it is a flow job) and in the dialog with Stop; Command-period stops it.
  - A footer strip pinned to the bottom of the workspace, always visible: `MakeModel.notice` with `info.circle`; it is also appended to the window status items when `workspace == .make`.

- [ ] **Step 1: Add the Mac checks to `MakeSelfTest`** ("Mac Make ribbon lists SETUP, CHECK, PACKAGE, ACTIONS, EXPORT", "Build is disabled with the reason while errors exist", "the notice is shown on the Make workspace", "Fix on a board check opens Electronics") by building the views with the model and reading their state, the way other self tests in `apple/Desk` do (read one, e.g. `MacAssembleSelfTest.swift`, and follow it).

- [ ] **Step 2: Run the Mac self test**

Expected: the new checks FAIL.

- [ ] **Step 3: Implement `MakeWorkspaceMac.swift` and host it in `MakeStage`**

- [ ] **Step 4: Run the Mac and iPad self tests; take a screenshot**

Expected: no `FAIL`. Screenshot of the Make workspace on the HandKit sample with the Checks panel open to `docs/screenshots/make-mac.png` (launch with `--stage=make`, `screencapture -l <window id>`).

- [ ] **Step 5: Commit**

```bash
git commit -m "Mac Make workspace as in Fusion's Manufacture: MAKE ribbon, Make browser with written and stale states, Build Package dialog that only errors can block, Checks panel with fixes, and the nothing-ordered notice" -- apple/Desk/MakeWorkspaceMac.swift apple/Desk/StageDetail.swift apple/Shared/Make/MakeSelfTest.swift docs/screenshots/make-mac.png apple/ViaForm.xcodeproj
```

(`Localizable.xcstrings` entries: hunk-only procedure, separate commit "French words for the Make workspace".)

---

### Task 12: iPad Make stage (Shapr3D)

**Files:**
- Create: `apple/Touch/TouchMakeStage.swift`
- Modify: `apple/Touch/TouchRootView.swift` (one line: `case .make:` shows `TouchMakeStage` instead of `TouchMakeInspector`), `apple/Touch/TouchStages.swift` (`TouchMakeInspector` reduced to the Inputs card that `TouchMakeStage` embeds)
- Test: iPad checks in `MakeSelfTest` under `#if os(iOS)`

**Interfaces:**
- Consumes: `MakeModel`, `MakeChecksList`, `TouchToolColumn` grammar, `TouchKeypad` for numbers, `fileExporter` / `ShareLink`, the Shapr3D Export sheet (`shapr3d-ipad.md` 2.8).
- Produces:
  - Tool column (left, as the Design tools): Package, Checks, Print Settings, Verify.
  - Package opens a sheet laid out as Shapr3D's Export sheet: left list "Bundle" with each output (STEP, 3MF, Board, Drawings, Bill of Materials, Assembly Guide) as a starred row, right pane per output with its options (3MF: nozzle, material, orientation; Board: the file list it will write), top bar Cancel, the error and warning counts, and Export (titled "Save and Export" when edited, disabled with the reason while errors exist). Export builds with `zip: true` into the app's documents folder, then offers the zip through `fileExporter` and the share icon (AirDrop to the Mac, as in Shapr3D 7.1 step 11).
  - Print Settings and Part Settings as parameter cards with option rows; numbers through the keypad.
  - Checks as a sheet listing `MakeChecksList`, each Fix closing the sheet and opening the stage.
  - Progress card with Stop while a job runs.
  - A chip pinned under the title pill, always visible on the Make stage: `MakeModel.notice`.

- [ ] **Step 1: Add the iPad checks to `MakeSelfTest`** ("iPad Make tools are Package, Checks, Print Settings, Verify", "Export is disabled with the reason while errors exist", "the notice chip is shown", "Export writes a zip").

- [ ] **Step 2: Run the iPad self test**

Expected: the new checks FAIL.

- [ ] **Step 3: Implement `TouchMakeStage.swift` and the host line**

- [ ] **Step 4: Run the iPad and Mac self tests; take a screenshot**

Expected: no `FAIL`. `xcrun simctl io "ViaForm iPad" screenshot docs/screenshots/make-ipad.png` with the Package sheet open (launch with `--make`).

- [ ] **Step 5: Commit**

```bash
git commit -m "iPad Make stage in Shapr3D's grammar: Package, Checks, Print Settings and Verify in the tool column, an export sheet per output that only errors can block, the bundle shared as a zip, and the nothing-ordered chip" -- apple/Touch/TouchMakeStage.swift apple/Touch/TouchStages.swift apple/Shared/Make/MakeSelfTest.swift docs/screenshots/make-ipad.png apple/ViaForm.xcodeproj
git commit -m "iPad window opens the new Make stage" -- apple/Touch/TouchRootView.swift
```

---

### Task 13: End to end on HandKit and the drone flight controller (after A1 Tasks 4, 6, 7, 12)

**Files:**
- Create: `make/tests/samples.rs`
- Modify: none in product code unless a defect is found (each fix with a regression test in the owning module's test file)

**Interfaces:**
- Consumes: `apple/Resources/Samples/hand.viaform` (A2), `samples/drone.viaform` (migrated on open by A1 Task 7), `build`, `verify`, A1's `pcb/scripts/parity-gates.sh` tools (gerbv, KiCad 10) when installed.
- Produces: proof that both samples bundle and reproduce.

- [ ] **Step 1: Write the tests**

```rust
#[test]
#[ignore = "slow: run with --ignored before a release"]
fn handkit_bundle_is_complete_and_reproducible() { /* copy hand.viaform to tmp; build with built_on "2026-11-27" and a 256 bed; errors == 0 or every error listed (print the checks); parts/step has one file per assembly component with bodies; guide pages == 1 + components; verify same */ }

#[test]
#[ignore = "slow"]
fn drone_bundle_has_board_files_that_gerbv_and_kicad_open() { /* copy drone.viaform; route if unrouted is the only error (pcb route.auto through a Workspace, save), build, verify; when `which gerbv` succeeds, run gerbv --export=png on board/gerber/*.gbr board/drill/*.drl and expect exit 0; when kicad-cli exists, `kicad-cli pcb drc` on the .kicad_pcb exits 0 */ }
```

- [ ] **Step 2: Run**

Run: `cargo test -p viaform-make --test samples -- --ignored --nocapture`
Expected: PASS. Each defect: failing test in the owning file, fix, rerun.

- [ ] **Step 3: By hand on the Mac, then the iPad**

Open HandKit, add a drawing of the palm (A4), pin a render (A3), build the bundle, open `guide/assembly-guide.pdf` in Preview, the 3MF in a slicer if installed, then Verify Bundle in the app. Same on the iPad (export the zip to Files). Note what each shows for Quentin's hand check (spec section 7, items 1 and 3).

- [ ] **Step 4: Commit**

```bash
git commit -m "HandKit and drone flight controller bundles build, open in gerbv and KiCad, and rebuild to the same hashes" -- make/tests/samples.rs
```

---

## Spec issues found while planning

1. **IPC-2581 contradiction.** Lot A5 lists "fichier IPC-2581 (A1)" and A1 items 8 and 9 plan an IPC-2581 writer, but decision A-D4 says no format beyond Gerber, drill, placement and KiCad, and commit a54a5d3 deferred IPC-2581 past track A. This plan follows A-D4. The spec text and section 7 item 2 ("fichier IPC-2581 lisible") should be updated. The A1 plan still carries ODB++ (Task 3, stopped by its licence check) and `PCBOutput.odb` in its Task 9: worth removing from A1's Swift surface.
2. **Exploded views "from Render".** The render engine has no explode command and path-traced images are not byte-stable, which the reproducible manifest needs. This plan draws exploded steps as line art through the drawing engine and uses a pinned Render image as the cover (M4). If Quentin wants rendered exploded images per step, it needs an explode feature in SolidCraft (track B) and acceptance that the guide PDF's hash covers stored images, not a re-render.
3. **`core::project::save` drops entries it does not write.** Assembly, drawings, flow, BOM and now `make.json` survive only because the app rewrites them after each save. A5 detects the loss (`rev.missing_entry`) but does not fix it, since A1 is editing `core/src/project.rs`. Recommended after A1 Task 7: `save` raw-copies every entry of the existing file it does not own.
4. **What "reopening at those revisions" means.** The pipeline keeps revision numbers and fingerprints, not contents, and `viaform-history` is not wired into the app yet. This plan makes the bundle carry its project file (`source/`) so `verify` is exact; once history is in the app, the manifest can also record the history commit id.
5. **Bed fit has no source today.** The Generate mesh checks have overhang and wall thickness but no bed size or printer; A5 adds printer settings (`make.json`) with a generic 256 mm default. Quentin may want a printer list.
6. **Revision consistency severity.** VIAFORM-SPEC 7.8 lists it as a check without saying whether a stale input blocks. This plan blocks (error), because a bundle mixing revisions breaks the manifest's promise; the hint gives the pipeline's own action.

## Self-review notes

- Spec coverage: STEP per part, 3MF with orientation, material, nozzle (Task 3); Gerber, Excellon, pick and place, KiCad (Task 5); drawings PDF and DXF (Task 6); `bom.csv` (Task 6); assembly guide with exploded views and joint order (Task 7); manifest with source revisions and file hashes, reproducible (Tasks 1, 8, 13); checks printability (Task 4), DRC and ERC (Task 5), BOM priced coverage (Task 6), revision consistency (Task 8); errors block, warnings never, every warning hinted (Tasks 1, 8, tests assert hints); R-1 notice on Mac and iPad (Tasks 10 to 12); job on `core::flow::Worker` with cancel (Task 9); Mac Fusion and iPad Shapr3D together (Tasks 11, 12); section 5 errors listed with corrections (Tasks 8, 10); section 6 Swift self test "dossier Make écrit" (Task 10); section 7 items 1 and 2 (Task 13).
- Out of A5: `policy.mpk` and `policy.json` (Train out of scope), ordering or quoting anything (R-1), IPC-2581 and ODB++ (A-D4).
- Names used across tasks: `Check`, `Severity`, `Area`, `Target`, `Names`, `Manifest`, `FileEntry`, `SourceRev`, `Settings`, `Outputs`, `PartSettings`, `Source`, `Part`, `Process`, `Orientation`, `Coverage`, `Step`, `Report`, `Request`, `Verify`, `MakeJob`, `MakeWorker`, `vf_make_*`, `MakeModel`, `MakeEngine`, `MakeFile`, `MakeChecksList`.
