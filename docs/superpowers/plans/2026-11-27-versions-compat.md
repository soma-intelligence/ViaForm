# Versions, file manager and compatibility graph Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every item of a product (printed or bought part, board, firmware, cable, assembly) gets versions computed from its own source, declares the interfaces it provides and requires as fingerprinted contracts, and ViaForm shows on the Mac (Fusion Data Panel) and the iPad and iPhone (Shapr3D library) which versions work together, what a save would break, and which checks proved it.

**Architecture:** A new crate `compat/` (`viaform-compat`) holds the model (items, interfaces, contracts, evidence), canonical JSON fingerprints, the typed comparators, the firmware and cable readers, and the graph built from the commits of a `viaform-history` store. Board extraction lives in `pcb/src/compat.rs`, part and assembly extraction in `core/src/asm/compat.rs`; `core/src/compat/` glues them: it reads and writes the compat entries of a `.viaform` zip, stages them into the save, commits each saved project into a history store in the project data folder, and answers the `compat.*` JSON ops. The bridge exposes one handle (`vf_compat_*`); Swift adds a `CompatModel`, the save hook with the impact sheet, the Mac Data Panel items with a version timeline and a Compatibility tab, and the iPad and iPhone item library with badges and an item sheet.

**Tech Stack:** Rust 2024 (`viaform-history`, `viaform-pcb`, `viaform-core`, `solidcraft-engine`, `serde`, `serde_json`, `sha2` 0.10, `zip` 9; no new crates.io dependency), C ABI (`bridge/include/viaform_compat.h`), SwiftUI on macOS 26 and iPadOS 26 generated with xcodegen.

**Spec:** `docs/specs/2026-11-27-versions-compat-design.md` (owner approved 2026-11-27). Card `VF-42` in `BOARD.md`.

## Global Constraints

- Never write the em dash character (U+2014): code, comments, docs, commit messages, UI strings. Before every commit: `git diff --cached | grep -n $'\xe2\x80\x94'` prints nothing.
- No Claude attribution anywhere (no `Co-Authored-By`, no "Generated with", no robot emoji). Commit messages are plain English sentences that start with the card id: `VF-42 compat: ...`.
- Main checkout `/Users/quentin/Desktop/Soma/Soma_Tools/ViaForm`, branch `fusion-layout`. No worktree, never switch or create a branch, never `git stash`, never rebase, never `git add -A` or `git add .`. Commit only your own paths: `git commit -m "..." -- <paths>`. For a shared file holding other sessions' hunks: `git diff -U0 -- <file> > $TMPDIR/vf42.patch`, remove the foreign hunks, `git apply --cached --unidiff-zero $TMPDIR/vf42.patch`, `git commit -m "..."` with no paths.
- Shared files take small registration edits only, committed right after they compile: root `Cargo.toml`, `Cargo.lock`, `core/Cargo.toml`, `pcb/Cargo.toml`, `bridge/Cargo.toml`, `bridge/src/lib.rs`, `bridge/include/module.modulemap`, `core/src/lib.rs`, `core/src/asm/mod.rs`, `apple/Shared/Flow/ProjectFiles.swift`, `apple/Desk/DeskPanels.swift`, `apple/Touch/TouchSheets.swift`, `apple/Desk/DeskDrawingWorkspace.swift`, `apple/Touch/TouchDrawingWorkspace.swift`, `apple/Shared/Resources/Localizable.xcstrings`. Other sessions have uncommitted work in `pcb/`, `core/`, `handkit/` and `apple/`: never commit, revert or reformat it.
- `BOARD.md`: at the start `board move VF-42 doing`; at the end of each session `board set VF-42 --reste "<what is left>"`; after any `BOARD.md` change run `board lint` and commit `BOARD.md` alone.
- C-V1 (fixed here, the spec's proposal): one item per printed or bought part, never per feature. A printed part is one design body (`body:<Body Name>`) or, in an assembly without design bodies, one component (`component:<id>`); a bought part is one `PartRef.part` (`lib:feetech/STS3215`).
- C-V2 (fixed here, the spec's proposal): version labels are per-item tags `<item-id>/<label>` in the history (`handkit.hk-md-l/rev-c`), created from the Data Panel or the item sheet. No global release numbers. A version without a tag shows `V<n>` (n = order of first appearance on the branch) and its short commit id.
- Where the data lives (checked against `core/src/project.rs`): the compat entries are entries of the `.viaform` zip AND of every history commit. `finish_save` carries every entry of the source project the save did not write, unless `drop` names it, so older apps and save paths without the hook keep them untouched. The history store is `<Name>.viaform-data/history/` (the project data folder the renders already use, `RenderStore.folder(projectPath:)`), the graph cache `<Name>.viaform-data/compat-cache/`. Each Save of a `.viaform` commits the saved zip's entries as one history commit (Fusion: every save is a version); a save identical to HEAD commits nothing.
- Entry layout inside the zip and each commit: `items/<item-id>.json`, `compat/interfaces/<item-id>.json` (the item's extraction at that save: source hash, interfaces, error), `compat/contracts/<sha>.json`, `compat/evidence/<sha>.json`, `firmware/<item-id>/<relative path>` (imported firmware source), `cables/<item-id>.json`. Owned entries (rewritten in full by the compat stage, so passed in `drop` only when the stage ran): `items/`, `compat/interfaces/`, `firmware/`, `cables/`. Contracts and evidence are content addressed and only ever added.
- `.viaform` `FORMAT_VERSION` stays 2 (additive entries). History format stays `viaform.history/1`.
- Item ids: lowercase ASCII letters, digits, `.`, `-`, `_`; first character a letter or digit; at most 80 characters; so `<item-id>/<label>` passes `viaform_history::check_ref_name`.
- Canonical contract JSON: sorted keys, no whitespace, integers as integers, lengths in mm rounded to 1 um (3 decimals), every key ending in `_deg` rounded to 0.01 degree (2 decimals), `-0` written `0`. Fingerprint = SHA-256 hex (64 chars) of the canonical bytes. Version ref = `<item-id>@<first 12 hex of the source hash>`.
- Tolerance defaults when the required contract gives none: hole pattern 0.1 mm (position and diameter), board outline 0.1 mm, shaft bore 0.05 mm, connector position not compared unless `tol_mm` is set, envelope clearance 0 mm, protocol version exact unless `accepts: [lo, hi]`.
- Edge states, exactly: `verified` (compatible and a passing evidence exists whose inputs include both versions, and no later failing one), `compatible` (contracts match, no evidence), `broken` (contracts do not match, a required item or interface is missing, or the latest evidence for these versions failed), `unknown` (no comparator, an extractor error, and no evidence).
- Units: mm and degrees in every contract and every op.
- Every user action is an engine command; no geometry or matching logic in Swift. Bridge headers stay in step with `bridge/src/compat.rs`; every returned `char*` is freed with `sc_string_free`; every entry point catches panics.
- `compat/` licence `MIT OR Apache-2.0` (it is a dependency of `viaform-pcb`, which is MIT OR Apache-2.0).
- UI: Mac follows Fusion's Data Panel and version history (`docs/research/cad-ui/fusion-desktop.md`), iPad and iPhone follow Shapr3D's project library (`docs/research/cad-ui/shapr3d-ipad.md`); SF Symbols and ViaForm words only. Colours and type from the theme tokens; `bash scripts/lint-ui-tokens.sh` exits 0. User-facing strings go through `Text("...")` or `String(localized:)` so they land in the String Catalog.
- Docs and comments plain English.

### Commands used throughout

| What | Command |
|---|---|
| Compat crate | `cargo test --release -p viaform-compat` |
| Board extractor | `cargo test --release -p viaform-pcb --test compat` |
| Core glue | `cargo test --release -p viaform-core compat` and `cargo test --release -p viaform-core --test compat_handkit --test compat_evidence` |
| Bridge | `cargo test --release -p viaform-ffi --test smoke` then `sh scripts/build-bridge.sh release` |
| Workspace | `cargo test --release --workspace --exclude viaform-mujoco` (must stay green at every commit) |
| Xcode project | `cd apple && xcodegen generate` |
| Mac self test | `cd apple && xcodebuild -project ViaForm.xcodeproj -scheme ViaForm-macOS -configuration Debug SYMROOT=$PWD/../target/dd-vf42/sym OBJROOT=$PWD/../target/dd-vf42/obj CODE_SIGNING_ALLOWED=NO build && ../target/dd-vf42/sym/Debug/ViaForm.app/Contents/MacOS/ViaForm --compat-selftest` (prints `ALL PASS`, exit 0) |
| iPad self test | same `xcodebuild` with `-scheme ViaForm-iOS -destination 'platform=iOS Simulator,name=ViaForm iPad'`, then `xcrun simctl boot "ViaForm iPad"` (ignore "already booted"), `xcrun simctl install "ViaForm iPad" ../target/dd-vf42/sym/Debug-iphonesimulator/ViaForm.app`, `xcrun simctl launch --console "ViaForm iPad" me.somalabs.viaform --compat-selftest` (prints `ALL PASS`) |
| Full suites before the last commit | the Mac binary with `--selftest`, then the iPad one with `--selftest`: no `FAIL` line |

## Review Focus

1. **A save that does not run the compat stage** (iPad save path, Save As of a plain `.sc` design, a stage that failed, an older ViaForm). Expected: `items/`, `firmware/`, `cables/` and `compat/` come through untouched, because `drop` names the owned folders only when the stage wrote them. Tests: Task 8 `a_save_without_the_stage_carries_every_compat_entry`, Task 12 self-test line "a save without compat keeps items".
2. **The Versions screen pointed at a project history.** `history.commit` takes text only, so a commit from that screen would replace every binary entry (`design.solidcraft`, zips) with an empty file. Expected: in project mode the screen is read only (no commit, checkout, branch or tag buttons). Test: Task 11 `CompatSelfTest` line "Versions screen on a project history is read only".
3. **A firmware folder that holds a build tree** (`target/` with gigabytes, `.git/`, non-UTF-8 files, symlinks). Expected: only `*.rs` and `*.toml` files outside `target/`, `.git/` and hidden folders are imported, symlinks are skipped, and more than 2 MB in total is refused with "firmware folder too large (N MB, at most 2 MB): pick the crate folder". Test: Task 8 `firmware_import_skips_build_trees_and_refuses_large_folders`.
4. **Names that are not ref safe or collide** (body "Arm Block", "Arm-Block", "Ärm", an empty name, two boards). Expected: discovered ids are slugs (`arm-block`, `arm-block-2`, `rm`, `part`), stable across runs for the same input order, and `<id>/<label>` tags always pass `check_ref_name`; a user label with a space is refused with the reason. Tests: Task 1 `item_ids_are_ref_safe`, Task 8 `discover_gives_stable_unique_ids`.
5. **History growth and no-op saves.** Every commit stores the design blob uncompressed. Expected: a save whose entries equal HEAD's makes no commit; Save As copies the history into the new data folder once (the old project keeps its own). Tests: Task 8 `recording_the_same_project_twice_makes_one_commit`, Task 12 self-test line "Save As copies the history".

## Decisions made in this plan (beyond C-V1 and C-V2)

- **D1. Two more entry kinds than the spec lists.** `compat/interfaces/<item>.json` holds each item's extraction at a save (the spec's Interface records need a home), and `firmware/` and `cables/` hold the sources of items that are not otherwise in a `.viaform`. A firmware item imports its crate's text files into the project, so its versions follow the history like every other item.
- **D2. Accepted requirements.** Firmware, cables, enclosures and assemblies cannot compute from their own source what the counterpart must look like (which net a GPIO must carry, where the board holes must be). Their requirement is the provider's contract as it was when the link was first staged (accepted automatically), restricted to what the requirer uses, and re-accepted by Accept Changes. Part to part joints are compared on measured geometry (bores). `Interface.origin` says which (`extracted`, `accepted`, `manual`).
- **D3. A part's version comes from its geometry facts, not the design file.** `design.solidcraft` is one blob for every body, so a part's source hash is the hash of its body measures and the joints on it (Task 5); committing an unrelated body makes no new version.
- **D4. Where the code lives.** The model, comparators, firmware and cable readers and the graph in `compat/` (depends on `history` only); board extraction in `pcb/`, part and assembly extraction in `core::asm`, as the spec says; the zip and history glue in `core::compat`, because `viaform-pro` (where `history.*` is dispatched today) does not depend on `viaform-core`. The ops reach Swift through a dedicated handle (`vf_compat_*`), like `vf_asm_*`.
- **D5. `latest_good` candidates are the version sets of the branch's commits**, not every combination of versions (the search space grows as the product of version counts).

---

## File Structure

```
compat/                                   new crate viaform-compat (MIT OR Apache-2.0)
  Cargo.toml
  README.md
  src/lib.rs                              re-exports
  src/canon.rs                            canonical JSON, fingerprints, rounding
  src/model.rs                            Item, ItemKind, Use, Interface, Role, Origin, Contract,
                                          ItemState, Evidence, Outcome, version_ref, check_item_id, slug
  src/entries.rs                          Entries <-> the zip / commit file map, entry paths, OWNED
  src/compare.rs                          Verdict, compare, match_required (typed comparators)
  src/fw.rs                               firmware source reader, firmware_interfaces
  src/manual.rs                           cable documents, bought and manual interfaces
  src/graph.rs                            Timeline from history commits, ItemVersion, labels, cache
  src/edges.rs                            EdgeState, Edge, View, edges_of
  src/query.rs                            items, where_used, impact, config, latest_good, graph
  tests/compat.rs                         history based tests
pcb/src/compat.rs                         board_interfaces(Project)
pcb/tests/compat.rs                       HK-MD logic board fixture tests
core/src/asm/compat.rs                    CadFacts, facts(cad, asm), facts_from_assembly, part and
                                          assembly interfaces, interference evidence
core/src/compat/mod.rs                    Compat handle, call(op, params, cad)
core/src/compat/zipio.rs                  read_entries, write_entries for a .viaform zip
core/src/compat/extract.rs                discover, extract_all
core/src/compat/record.rs                 record (commit a saved project), history paths
core/src/bin/viaform-compat.rs            CLI: evidence add (firmware tests)
core/tests/compat_handkit.rs              spec 8 integration test (pin map change)
core/tests/compat_evidence.rs             spec 8 evidence test
scripts/fw-evidence.sh                    runs fw-core tests, records fw.test evidence
bridge/src/compat.rs, bridge/include/viaform_compat.h
apple/Shared/Compat/CompatEngine.swift    FFI wrapper
apple/Shared/Compat/CompatModel.swift     per-window model and value types
apple/Shared/Compat/CompatGraphView.swift Canvas graph
apple/Shared/Compat/ImpactSheet.swift     "N links would break" sheet
apple/Shared/Compat/ItemTimeline.swift    version list shared by Mac and iPad
apple/Shared/Compat/CompatSelfTest.swift  --compat-selftest
apple/Desk/DataPanelItems.swift           Data Panel items section + ItemDetailSheet (Mac)
apple/Touch/TouchItemsLibrary.swift       items grid + TouchItemSheet (iPad, iPhone)
docs/guides/versions-and-compatibility.md
```

---

### Task 1: Compat crate, item model and canonical contracts

**Files:**
- Create: `compat/Cargo.toml`, `compat/src/lib.rs`, `compat/src/canon.rs`, `compat/src/model.rs`, `compat/src/entries.rs`
- Modify: root `Cargo.toml` (add `"compat"` to `members`, `viaform-compat = { path = "compat" }` to `[workspace.dependencies]`)
- Test: unit tests in `compat/src/canon.rs`, `compat/src/model.rs`, `compat/src/entries.rs`

**Interfaces:**
- Consumes: `viaform_history::{Snapshot, check_ref_name}`.
- Produces:
  - `canon::canonical(v: &serde_json::Value) -> String`, `canon::fingerprint(v: &Value) -> String`, `canon::sha_hex(bytes: &[u8]) -> String`.
  - `model::ItemKind { Part, Board, Firmware, Assembly, Cable, Bought }` (serde lowercase), `model::Use { item: String, interface: String }`, `model::Item { id, kind, name, sources: Vec<String>, uses: Vec<Use>, origin: Option<String>, accepted: BTreeMap<String, String> /* requirement name -> contract sha */, manual: Vec<ManualInterface> }`, `ManualInterface { name, role: Role, contract: Contract }`.
  - `model::Role { Provides, Requires }`, `model::Origin { Extracted, Accepted, Manual }`, `model::Interface { item, name, role, contract: String /* sha */, from: Option<String> /* provider item */, want: Option<String> /* provider interface, default name */, origin }`.
  - `model::Contract` (serde `tag = "type"`, snake_case): `HolePattern { holes: Vec<Hole>, tol_mm: Option<f64> }`, `Hole { at: [f64; 2], d_mm: f64 }`, `ShaftBore { at: [f64; 3], axis: [f64; 3], d_mm: Option<f64>, fit: Option<String>, tol_mm: Option<f64> }`, `Envelope { min: [f64; 3], max: [f64; 3], clearance_mm: Option<f64> }`, `BoardOutline { polygon: Vec<[f64; 2]>, thickness_mm: f64, tol_mm: Option<f64> }`, `Connector { reference, footprint, at: [f64; 2], rot_deg: f64, pins: BTreeMap<String, String>, tol_mm: Option<f64> }`, `Pinout { part: String, pins: BTreeMap<String, String> }`, `Protocol { name, version: u32, max_payload: Option<u32>, accepts: Option<[u32; 2]>, payload_needed: Option<u32> }`, `Count { what: String, n: u32, at_least: Option<u32> }`. `Contract::sha(&self) -> String` = fingerprint of its JSON.
  - `model::ItemState { item, source_hash: String, interfaces: Vec<Interface>, error: Option<String>, extractor: String }`, `model::Outcome { Pass, Fail }`, `model::Evidence { check, inputs: Vec<String> /* version refs, sorted */, result: Outcome, numbers: BTreeMap<String, f64>, tool: String, date: i64 }`, `Evidence::sha(&self) -> String`.
  - `model::version_ref(item: &str, source_hash: &str) -> String`, `model::check_item_id(id: &str) -> Result<(), String>`, `model::slug(name: &str) -> String`.
  - `entries::{ITEMS, INTERFACES, CONTRACTS, EVIDENCE, FIRMWARE, CABLES}` path prefixes (values from Global Constraints), `entries::OWNED: [&str; 4]`, `entries::Entries { items: BTreeMap<String, Item>, states: BTreeMap<String, ItemState>, contracts: BTreeMap<String, Contract>, evidence: BTreeMap<String, Evidence>, files: Snapshot /* firmware/ and cables/ */ }`, `Entries::from_files(files: &Snapshot) -> Result<Entries, String>`, `Entries::write_files(&self, out: &mut Snapshot)`, `Entries::put_contract(&mut self, c: Contract) -> String`, `Entries::add_evidence(&mut self, e: Evidence) -> String`, `Entries::contract(&self, sha: &str) -> Option<&Contract>`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn canonical_sorts_keys_and_rounds_to_one_micron() {
    assert_eq!(canonical(&json!({"b": 1.00049, "a": [2, 0.0000004]})), r#"{"a":[2,0],"b":1}"#);
    assert_eq!(canonical(&json!({"rot_deg": 12.3456, "x": -0.0})), r#"{"rot_deg":12.35,"x":0}"#);
}
#[test] fn fingerprint_is_stable_and_moves_with_a_micron() {
    let pat = |x: f64| Contract::HolePattern { holes: vec![Hole { at: [x, 7.0], d_mm: 3.2 }], tol_mm: None };
    assert_eq!(pat(7.0).sha().len(), 64);
    assert_eq!(pat(7.0).sha(), pat(7.0004).sha());
    assert_ne!(pat(7.0).sha(), pat(7.001).sha());
}
#[test] fn item_ids_are_ref_safe() {
    for ok in ["handkit.hk-md-l", "arm-block", "a"] { assert!(check_item_id(ok).is_ok()); }
    for bad in ["", "Arm Block", ".x", "a/b", &"x".repeat(81)] { assert!(check_item_id(bad).is_err()); }
    assert_eq!(slug("Arm Block"), "arm-block"); assert_eq!(slug("Ärm"), "rm"); assert_eq!(slug("  "), "part");
    assert!(viaform_history::check_ref_name(&format!("{}/rev-c", slug("Arm Block"))).is_ok());
}
#[test] fn entries_round_trip_through_a_file_map() // items, one state, one contract, one evidence,
    // firmware/x/src/lib.rs: from_files(write_files(e)) == e; paths start with the prefixes.
#[test] fn a_bad_entry_names_its_path() // items/x.json = "{" -> Err containing "items/x.json"
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --release -p viaform-compat`
Expected: compile error, crate missing.

- [ ] **Step 3: Implement**

`Cargo.toml`: `version.workspace`, `edition.workspace`, `license = "MIT OR Apache-2.0"`, deps `serde`, `serde_json` (workspace), `sha2 = "0.10"`, `viaform-history = { path = "../history" }`. Rounding: a float whose key ends in `_deg` rounds to 2 decimals, every other float to 3; a float that is integral after rounding is written as an integer. `slug`: lowercase, ASCII alphanumerics kept, runs of anything else become one `-`, trimmed of `-`, truncated to 80, empty becomes `part`. `Entries::from_files` reads only paths under the six prefixes and ignores the rest.

- [ ] **Step 4: Run the tests**

Run: `cargo test --release -p viaform-compat`
Expected: all pass; `cargo test --release --workspace --exclude viaform-mujoco` still green.

- [ ] **Step 5: Commit**

```bash
git commit -m "VF-42 compat: item model, contracts and canonical fingerprints" -- compat Cargo.toml Cargo.lock
```

### Task 2: Typed comparators with tolerances

**Files:**
- Create: `compat/src/compare.rs`
- Test: unit tests in `compat/src/compare.rs`

**Interfaces:**
- Consumes: Task 1 `Contract`, `Interface`, `ItemState`.
- Produces: `compare::Verdict { Compatible, Incompatible(String), Unknown(String) }`; `compare::Sides<'a> { iface: &'a str, provider: &'a str /* kind word: board, firmware, cable, part, assembly */, requirer: &'a str }`; `compare::compare(s: &Sides, provided: &Contract, required: &Contract) -> Verdict`; `compare::match_required(req: &Interface, provider: Option<(&Item, &ItemState)>, provider_label: &str, contract: &dyn Fn(&str) -> Option<Contract>) -> Verdict`.

Rules (spec 4.3): exact sha equal is `Compatible` before any comparator; different types is `Incompatible("{iface}: {requirer} expects a {type}, {provider} gives a {type}")`; per type:
- `HolePattern`: same hole count, holes paired by nearest centre, each centre and diameter within `tol_mm` (default 0.1).
- `BoardOutline`: thickness within tol; every vertex of each polygon within tol of the other polygon's edges (both ways).
- `ShaftBore`: axes parallel within 0.5 degree, `at` within tol (default 0.05), `d_mm` within tol when both set, `fit` equal when both set.
- `Envelope`: provided box inside required box shrunk by `clearance_mm` on every side.
- `Connector`: footprint equal, `at` within `tol_mm` only when the required sets it, then pins as `Pinout`.
- `Pinout`: for every pin the required lists, provided net equal; reason `"{iface} pin {pin}: {provider} has {net}, {requirer} expects {want}"`; missing pin `"{iface} pin {pin}: {provider} has no such pin"`.
- `Protocol`: names equal; provided version within `accepts` (default `[required.version, required.version]`); `provided.max_payload >= required.payload_needed` when both set.
- `Count`: `n >= at_least` when set, else `n` equal.
- `match_required`: provider missing gives `Incompatible("item {from} was removed")`; provider state with an `error` gives `Unknown(error)`; provider without the wanted provided interface gives `Incompatible("{provider_label} has no {want}")`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn hole_pattern_accepts_005_and_refuses_02() // HK-MD holes (7,7),(23,7),(7,23),(23,23) d 3.2;
    // required = same; provided with (7.05, 7.0): Compatible; with (7.2, 7.0): Incompatible, reason contains "0.2"
#[test] fn pinout_reason_names_the_pin_and_both_nets() {
    // provided {"4": "GND"}, required {"4": "TX"}, Sides { iface: "J1", provider: "board", requirer: "firmware" }
    assert_eq!(v, Verdict::Incompatible("J1 pin 4: board has GND, firmware expects TX".into()));
}
#[test] fn pinout_ignores_pins_the_requirer_does_not_use()
#[test] fn protocol_range_and_payload() // provided v5 max 192; required accepts [4,5] payload 168: Compatible;
    // provided max 128: Incompatible; provided v6: Incompatible
#[test] fn envelope_needs_the_stated_clearance() // 30 x 30 x 12.5 inside 31 x 31 x 13 with clearance 0.4: ok; 0.6: not
#[test] fn count_at_least()
#[test] fn missing_provider_interface_says_which() // "cap v5 has no slot.driver"
#[test] fn removed_item_is_incompatible() // provider None -> "item handkit.elbow-cap was removed"
#[test] fn extractor_error_is_unknown()
#[test] fn different_types_are_incompatible()
```

- [ ] **Step 2: Run** `cargo test --release -p viaform-compat compare` and see them fail (unresolved module).
- [ ] **Step 3: Implement** the signatures above in `compat/src/compare.rs`; numbers in reasons formatted with at most 3 decimals and trailing zeros removed.
- [ ] **Step 4: Run** `cargo test --release -p viaform-compat`: all pass.
- [ ] **Step 5: Commit** `git commit -m "VF-42 compat: typed comparators with tolerances" -- compat/src`

### Task 3: Board extractor on the HK-MD logic board

**Files:**
- Create: `pcb/src/compat.rs`, `pcb/tests/compat.rs`
- Modify: `pcb/src/lib.rs` (`pub mod compat;`), `pcb/Cargo.toml` (`viaform-compat.workspace = true`)

**Interfaces:**
- Consumes: Task 1 `Contract`, `canon::canonical`; `viaform_pcb::{Project, netlist::extract}`; model fields `Board.outline`, `Board.thickness`, `Board.cutouts`, `Footprint.{position, rotation, name}`, `SymbolDef.pins` (`number`, `name`). Lengths are `Nm` (divide by 1e6 for mm).
- Produces: `pcb::compat::board_interfaces(p: &Project) -> Vec<(String, Contract)>` sorted by name. Names: `outline` (BoardOutline), `holes` (HolePattern from cutouts, `d_mm = 2 * radius`), `connector.<REF>` for every component whose reference matches `J`, `P` or `CN` followed by a digit (Connector, pins keyed by pin number, net names from `netlist::extract` on a clone), `pinout.<REF>` for every component whose reference starts with `U` and whose symbol has at least 8 pins (Pinout keyed by pin name when names are unique in the symbol, else by number; unconnected pins left out).

- [ ] **Step 1: Write the failing tests** (fixture `include_str!("../../docs/handkit/pcb/md/logic/handkit-md-logic.vfpcb")`, parsed with `viaform_pcb::from_vfpcb`)

```rust
#[test] fn hk_md_logic_provides_outline_holes_connectors_and_mcu_pinout() {
    let names: Vec<_> = board_interfaces(&p).into_iter().map(|(n, _)| n).collect();
    for n in ["outline", "holes", "connector.J8", "connector.J9", "pinout.U1"] { assert!(names.contains(&n.to_string()), "{names:?}"); }
    // holes: 4 holes, d_mm 3.2, at (7,7) (23,7) (7,23) (23,23); outline thickness_mm 1.6
    // connector.J8 pins: "1" GND, "2" INHA ... "13" GND (md::HEADER); pinout.U1: "GPIO6" -> "ENC_DO", "GPIO4" -> "ENC_CS"
}
#[test] fn same_board_gives_the_same_fingerprints() // two parses, equal shas for every interface
#[test] fn a_hole_moved_02_mm_changes_only_the_holes_fingerprint() // edit cutouts[0].center.x += 200_000 nm
#[test] fn the_comparator_accepts_a_005_mm_hole_move() // compare(required = original holes, provided = moved 50_000 nm): Compatible
```

- [ ] **Step 2: Run** `cargo test --release -p viaform-pcb --test compat`: fails (no module).
- [ ] **Step 3: Implement** `board_interfaces` as specified.
- [ ] **Step 4: Run** the same command: pass. `cargo test --release -p viaform-pcb` still green.
- [ ] **Step 5: Commit** `git commit -m "VF-42 pcb: board interfaces for the compatibility graph" -- pcb/src/compat.rs pcb/tests/compat.rs` plus the registration hunks of `pcb/src/lib.rs`, `pcb/Cargo.toml`, `Cargo.lock` (partial-apply recipe if foreign hunks are present).

### Task 4: Firmware reader, cables and bought parts

**Files:**
- Create: `compat/src/fw.rs`, `compat/src/manual.rs`
- Test: unit tests in both, fixtures by `include_str!` from `handkit/fw-core/src/r5/link.rs`, `handkit/fw-core/src/r5/mod.rs`, `handkit/fw-pico/src/bin/hk_md.rs`, `handkit/fw-pico/src/bin/hk_hub.rs`

**Interfaces:**
- Consumes: Task 1 model, Task 2 `compare`.
- Produces:
  - `fw::FirmwareFacts { fw_version: Option<u32>, protocols: BTreeMap<String, (u32, Option<u32>)> /* name -> (version, max payload) */, units: Option<u32>, pins: BTreeMap<String, String> /* "GPIO6" -> binding */ }`.
  - `fw::read_firmware(files: &BTreeMap<String, String>) -> Result<FirmwareFacts, String>`: without regex (no new dependency), a token scan of each `.rs` file: `pub const VERSION: u8 = <n>;` and `pub const MAX_PAYLOAD: usize = <n>;` in a file give protocol `<dir>.<stem>` (`src/r5/link.rs` gives `r5.link`, `src/host.rs` gives `host`); `pub const N_UNITS: usize = <n>;` gives `units`; `pub const FW_VERSION: u16 = 0x<hex>;` gives `fw_version`; every `p.PIN_<n>` gives `GPIO<n>`, named by the nearest `let <name> =` or `<field>:` before it on the same statement, else `pin<n>`. Constants defined from other constants are skipped, not guessed.
  - `fw::firmware_interfaces(item: &Item, facts: &FirmwareFacts, accepted: &dyn Fn(&str) -> Option<Contract>) -> Vec<(Interface, Contract)>`: provides `protocol.<name>` (Protocol, `max_payload`), provides `count.units` (Count); for each `Use` whose interface starts with `pinout.`, requires it from `use.item` with the accepted contract restricted to the pins the firmware uses (`origin: Accepted`); with nothing accepted yet the requirement is emitted with an empty pin map and `origin: Extracted` (the stage accepts it, Task 8).
  - `manual::CableDoc { ends: Vec<CableEnd> }`, `manual::CableEnd { item: String, connector: String, pins: BTreeMap<String, String> }`; `manual::cable_interfaces(item: &Item, doc: &CableDoc) -> Vec<(Interface, Contract)>`: requires `connector.<connector>` from each end's item (Connector with the end's pins, footprint copied from the accepted contract when one exists), provides `end.<i>` (Pinout) per end; an end whose `item` is empty requires nothing (the mate is outside the project); `origin: Manual`.
  - `manual::manual_interfaces(item: &Item) -> Vec<(Interface, Contract)>` for `Item.manual` (bought parts, board height envelopes), `origin: Manual`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn r5_link_gives_protocol_5_with_192_bytes_and_12_units() {
    // files: src/r5/link.rs, src/r5/mod.rs from fw-core
    assert_eq!(f.protocols["r5.link"], (5, Some(192))); assert_eq!(f.units, Some(12)); assert_eq!(f.fw_version, Some(0x0500));
}
#[test] fn hk_md_pins_are_read_from_the_binary() {
    // src/bin/hk_md.rs: GPIO6 -> "enc_do", GPIO4 -> "enc_cs", GPIO5 -> "enc_clk", GPIO12 -> "de", GPIO0 and GPIO1 present
}
#[test] fn hk_hub_struct_field_pins() // GPIO2 -> "de", GPIO6 -> "estop"
#[test] fn same_source_same_fingerprints_and_a_changed_const_moves_them() // MAX_PAYLOAD 192 -> 128 changes protocol sha only
#[test] fn firmware_requires_the_accepted_pinout_on_used_pins_only()
    // accepted Pinout U1 with GPIO0..GPIO29 -> requirement holds exactly the pins hk_md uses
#[test] fn cable_requires_both_mating_connectors()
```

- [ ] **Step 2: Run** `cargo test --release -p viaform-compat fw manual`: fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run** `cargo test --release -p viaform-compat`: pass.
- [ ] **Step 5: Commit** `git commit -m "VF-42 compat: firmware reader, cable and bought part interfaces" -- compat/src`

### Task 5: Part and assembly extractor in core::asm (elbow cap fixture)

**Files:**
- Create: `core/src/asm/compat.rs`, `core/tests/fixtures/compat/elbow_cap.facts.json`
- Modify: `core/src/asm/mod.rs` (`pub mod compat;`), `core/Cargo.toml` (`viaform-compat.workspace = true`)
- Test: unit tests in `core/src/asm/compat.rs`

**Interfaces:**
- Consumes: Task 1 model, `asm::{Assembly, Component, Joint}`, `asm::cad::{at_home}`, SolidCraft ops `joint.inspect`, `component.list`, `inspect.measure {bodies}` and `inspect.measure {items}` (a round item answers `diameter`, see `engines/solidcraft/crates/engine/src/cmd/measure_sel.rs`).
- Produces:
  - `asm::compat::CadFacts { bodies: BTreeMap<String, BodyFacts>, joints: Vec<JointFacts>, pcb_components: Vec<String> }` (serde), `BodyFacts { min: [f64; 3], max: [f64; 3], volume_mm3: f64 }`, `JointFacts { name, a: Vec<String> /* body or component:<id> keys */, b: Vec<String>, origin: [f64; 3], axis: [f64; 3], d_mm: Option<f64>, fit: Option<String> }`.
  - `asm::compat::facts(cad: &mut solidcraft_engine::Session, asm: &Assembly) -> Result<CadFacts, String>` (reads the design at its home pose inside `at_home`; `d_mm` from `inspect.measure` on a CircleCenter snap's face reference; `fit` from a joint name token like `H7` or `h6`).
  - `asm::compat::facts_from_assembly(asm: &Assembly) -> CadFacts` (keys `component:<id>`, boxes from `Proxy`, joints from `asm.joints`, for assemblies without design bodies).
  - `asm::compat::part_interfaces(item: &Item, facts: &CadFacts, owner: &dyn Fn(&str) -> Option<String>, accepted: &dyn Fn(&str) -> Option<Contract>) -> (String /* source hash */, Vec<(Interface, Contract)>)`: source hash = SHA-256 of the canonical JSON of the item's bodies and the joints that touch them; provides `envelope`; for each joint touching the item, side `a` provides `joint.<name>` (ShaftBore), side `b` requires it from the side `a` owner (tol 0.05); a joint whose other side is a `pcb_components` entry requires `outline` and `holes` from the board item with the accepted contracts.
  - `asm::compat::assembly_interfaces(item: &Item, asm: &Assembly, owner: &dyn Fn(&str) -> Option<String>, accepted: ...) -> Vec<(Interface, Contract)>`: provides `count.joints`, requires `envelope` from every component's owner item (accepted).

- [ ] **Step 1: Write the fixture and the failing tests**

`elbow_cap.facts.json`: body `elbow_cap` (box from `handkit/actuator.json` `elbow_cap.envelope`: outer 95 x 75, length 100), `pcb_components: ["PCB Board"]`, one joint `Slot1` between `elbow_cap` and `PCB Board` at the first driver centre `[-13.0, -16.5, z]` of `driver_layout`.

```rust
#[test] fn elbow_cap_requires_the_board_outline_and_holes() // owner maps "PCB Board" -> "handkit.hk-md-l"
#[test] fn the_cap_matches_the_hk_md_board_and_refuses_a_02_mm_hole_move()
    // accepted = board_interfaces(hk-md logic) holes and outline; match against the same: Compatible;
    // against a board with cutouts[0] moved 0.2 mm: Incompatible; 0.05 mm: Compatible
#[test] fn same_facts_same_source_hash_and_an_unrelated_body_does_not_move_it()
#[test] fn proxy_assembly_gives_component_items() // two components with proxies and joint Rev1:
    // b requires joint.Rev1 from a, a provides it; assembly requires both envelopes
#[test] fn facts_from_a_design_read_the_hole_diameter()
    // Workspace session: two components, a 6 mm hole through one, a revolute joint snapped on the
    // hole's circle centre (command params as in engines/solidcraft/crates/engine/src/cmd/joints_tests.rs);
    // facts(...).joints[0].d_mm is within 0.01 of 6.0
```

- [ ] **Step 2: Run** `cargo test --release -p viaform-core asm::compat`: fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run** the same command and `cargo test --release -p viaform-core`: pass.
- [ ] **Step 5: Commit** `git commit -m "VF-42 asm: part and assembly interfaces from joints and bodies" -- core/src/asm/compat.rs core/tests/fixtures/compat` plus the registration hunks.

### Task 6: Versions from the project history

**Files:**
- Create: `compat/src/graph.rs`, `compat/tests/compat.rs`

**Interfaces:**
- Consumes: Task 1 `Entries`; `viaform_history::{Store, LogEntry}` (`log`, `commit_tree`, `blob`, `tags`, `resolve`).
- Produces:
  - `graph::load_entries(store: &Store, commit: &ObjectId) -> Result<Entries, String>`: reads only tree entries under the compat prefixes (never the design blob).
  - `graph::ItemVersion { item, source_hash, vref, number: u32, label: String, first_commit: String, commits: Vec<String>, tags: Vec<String>, date: i64 }`.
  - `graph::Timeline { commits: Vec<CommitView>, versions: BTreeMap<String, Vec<ItemVersion>> }`, `CommitView { id, time, message, items: BTreeMap<String, String> /* item -> vref */ }`.
  - `graph::timeline(store: &Store, rev: &str, cache: Option<&Path>) -> Result<Timeline, String>`: walks `log(rev)` oldest first; a new version only when an item's `source_hash` differs from every earlier one of that item on this walk; `number` counts from 1; `label` = the tag `<item>/<label>` on a commit holding that version, else `V<number>`; a commit cache `<cache>/<commit>.json` (items and states of that commit) is read when present and written when missing.
  - `graph::tag_version(store: &Store, item: &str, label: &str, vref: Option<&str>) -> Result<String, String>`: tags `<item>/<label>` at the version's first commit (default: HEAD's version), refusing a label that fails `check_ref_name` with its reason.

- [ ] **Step 1: Write the failing tests** (scratch stores as in `history/tests/history.rs`, commits built with `Entries::write_files`)

```rust
#[test] fn a_version_exists_only_when_the_source_hash_changes()
    // c1: board hash h1, fw hash f1; c2: board h1, fw f2; c3: board h2, fw f2
    // versions: board [V1 (c1), V2 (c3)], fw [V1 (c1), V2 (c2)]; board V1.commits == [c1, c2]
#[test] fn a_tag_names_the_version() // tag_version(board, "rev-c", V1) -> label "rev-c"; "rev c" refused
#[test] fn the_cache_gives_the_same_timeline() // with and without cache dir: equal; cache files exist
#[test] fn each_branch_has_its_own_timeline() // branch "lid" from c2 with a new fw: main's fw stays at 2 versions
#[test] fn a_deleted_item_keeps_its_versions() // item absent in c3: versions still listed
```

- [ ] **Step 2: Run** `cargo test --release -p viaform-compat --test compat`: fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run**: pass.
- [ ] **Step 5: Commit** `git commit -m "VF-42 compat: item versions and labels from the history" -- compat`

### Task 7: Edges, evidence and the queries

**Files:**
- Create: `compat/src/edges.rs`, `compat/src/query.rs`
- Modify: `compat/tests/compat.rs`

**Interfaces:**
- Consumes: Tasks 1, 2, 6.
- Produces:
  - `edges::EdgeState { Verified, Compatible, Broken, Unknown }` (serde lowercase), `edges::Edge { requirer: String /* vref */, provider: Option<String> /* vref */, requirer_item, provider_item: Option<String>, interface: String, state: EdgeState, reason: Option<String>, evidence: Option<String> /* sha */ }`.
  - `edges::View { items: BTreeMap<String, Item>, states: BTreeMap<String, ItemState>, contracts: BTreeMap<String, Contract>, evidence: Vec<Evidence> }`, `View::from_entries(e: &Entries, all_evidence: &[Evidence]) -> View`, `edges::edges_of(v: &View) -> Vec<Edge>` (one per requires interface of every item; the state rules of Global Constraints; the evidence used is the newest by `date` whose inputs contain both vrefs).
  - `query::items(t: &Timeline, working: Option<&View>) -> Value`: `[{id, kind, name, current: vref|null, label, number, dirty: bool /* working hash differs from HEAD */, worst: EdgeState, versions: [{vref, label, number, commit, date, tags}]}]`.
  - `query::where_used(t: &Timeline, views: &dyn Fn(&str) -> View, item: &str, vref: &str) -> Value`: `{used_by: [{item, vrefs, interface}], configurations: [{root, tag, commit}]}` (tags on requirer items whose tagged commit holds this vref).
  - `query::Break { requirer, provider, interface, reason }` (serde), `query::impact(head: &View, working: &View, item: Option<&str>) -> Vec<Break>`: edges broken in `working` that were not broken at HEAD (a renamed interface shows as its old name broken), sorted.
  - `query::config(v: &View, root: &str) -> Value`: `{root, whole: bool, interfaces: [Edge]}` over every item reached from `root` through `from` links.
  - `query::latest_good(t: &Timeline, views: &dyn Fn(&str) -> View, root: &str) -> Option<Value>`: newest commit of the branch whose `config(root)` has every edge `verified`: `{commit, versions: {item: vref}}`.
  - `query::graph(v: &View, root: &str, depth: usize) -> Value`: `{nodes: [{id: vref, item, kind, label}], edges: [Edge]}`, breadth first both ways up to `depth` (default 2).

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn states_follow_contracts_and_evidence()
    // fw requires pinout.U1 from board; matching: compatible; add pass evidence [board@.., fw@..]: verified;
    // a newer fail evidence: broken; board pin changed: broken with the pin reason; fw without a comparator type: unknown
#[test] fn evidence_for_other_versions_does_not_verify() // evidence on board V1, current board V2: compatible
#[test] fn impact_lists_only_new_breaks_with_reasons()
#[test] fn renamed_interface_shows_as_removed() // board renames connector.J9 -> connector.J10: cable edge broken, "board has no connector.J9"
#[test] fn removed_item_breaks_its_requirers() // "item handkit.hk-md-l was removed"
#[test] fn config_is_whole_only_when_every_reached_interface_matches()
#[test] fn latest_good_picks_the_newest_fully_verified_commit()
#[test] fn where_used_names_requirers_and_tagged_configurations()
#[test] fn graph_depth_limits_the_nodes()
```

- [ ] **Step 2: Run** `cargo test --release -p viaform-compat`: fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run**: pass.
- [ ] **Step 5: Commit** `git commit -m "VF-42 compat: edge states, evidence and graph queries" -- compat`

### Task 8: Core glue: stage, record and the compat ops

**Files:**
- Create: `core/src/compat/mod.rs`, `core/src/compat/zipio.rs`, `core/src/compat/extract.rs`, `core/src/compat/record.rs`
- Modify: `core/src/lib.rs` (`pub mod compat;`)
- Test: unit tests in those files

**Interfaces:**
- Consumes: Tasks 1 to 7; `pcb::compat::board_interfaces`; `viaform_pcb::from_vfpcb`; `asm::{Assembly, store::read_from}`; `viaform_history::{Store, NewCommit, Signature}`.
- Produces:
  - `compat::zipio::read_entries(path: &Path) -> Result<Snapshot, String>` (every entry, bytes); `compat::zipio::write_entries(path: &Path, files: &Snapshot, replace_prefixes: &[&str]) -> Result<(), String>` (same rewrite-beside-then-rename pattern as `asm::store::write_into`; entries under `replace_prefixes` not in `files` are removed).
  - `compat::extract::discover(files: &Snapshot, known: &BTreeMap<String, Item>) -> Vec<Item>`: a non-empty `board.vfpcb` gives a `board` item (id `slug(project name)` of the pcb project, `-board` suffix when it collides), `assembly.json` gives an `assembly` item, each design body named in an assembly component gives a `part` item (`body:<name>`), a component with no bodies but a proxy gives `component:<id>`, each `PartRef.part` gives a `bought` item; ids unique by `-2`, `-3`, in input order; items already known are left out.
  - `compat::extract::extract_all(files: &Snapshot, prior: &Entries, cad: Option<&mut Session>) -> Entries`: one `ItemState` per item. Board: source hash = sha of `board.vfpcb`. Assembly: sha of `assembly.json`. Part: Task 5 (with `cad` from `facts`, else `facts_from_assembly`; a `body:` part without `cad` gets `error: "the design is not open"`). Firmware: Task 4 over `firmware/<id>/`. Cable: `cables/<id>.json`. Bought: sha of the item JSON. An extractor failure sets `error` and no interfaces, never stops the others. A requirement whose `accepted` entry is missing gets the provider's current contract accepted (stored in `Item.accepted` and `contracts`).
  - `compat::record::data_folder(project: &Path) -> PathBuf` (`<project>-data`), `history_dir(project) -> PathBuf` (`.../history`), `cache_dir(project) -> PathBuf` (`.../compat-cache`); `compat::record::record(project: &Path, history: &Path, message: &str, author: &str) -> Result<Option<String>, String>`: opens or inits the store, commits `read_entries(project)` unless equal to HEAD's tree, answers the commit id.
  - `compat::Compat` (one per window): `pending_items: BTreeMap<String, Option<Item>>`, `pending_files: Snapshot`, `pending_evidence: Vec<Evidence>`, `current: Option<Entries>`; `Compat::call(&mut self, op: &str, p: &Value, cad: Option<&mut Session>) -> Result<Value, String>` with ops (params; every op takes `history`):
    - `compat.items {history, project?}` -> Task 7 `items` with the working view from `project` plus pending.
    - `compat.discover {project}` -> `{items: [Item]}`; `compat.item.add {item}` (upsert, `check_item_id`), `compat.item.remove {id}` (also drops its `firmware/` or `cables/` files).
    - `compat.firmware.import {item, folder}`: reads `*.rs` and `*.toml` under `folder`, skipping `target/`, `.git/`, hidden folders and symlinks; more than 2 MB total refused with "firmware folder too large (N MB, at most 2 MB): pick the crate folder"; files land in `pending_files` as `firmware/<item>/<relative path>`; `item.origin = folder`.
    - `compat.cable.from_connector {id, name, project, board, connector}`: a `cable` item whose two ends copy the board connector's current pins (one end on the board, one free for the user to point at its mate).
    - `compat.accept {item, use}`: re-accepts the provider's current contract for that requirement.
    - `compat.impact {project, history}` -> `{breaks: [Break]}` (extract from `project`, compare with HEAD).
    - `compat.stage {staging, history}` -> `{breaks, states}`: extract from the staging zip, write items, interfaces, referenced contracts, pending evidence, firmware and cables into `staging` with `write_entries(staging, ..., &OWNED)`, clear pending.
    - `compat.record {project, history, message, author?}` -> `{commit}`.
    - `compat.tag {history, item, label, vref?}` -> `{tag}`; `compat.where_used {history, item, vref}`; `compat.config {history, root}`; `compat.latest_good {history, root}`; `compat.graph {history, root, depth?}`; `compat.timeline {history, item}` -> the item's versions with `date`, `message`, `tags` and `checks: [{check, result, date}]` (every evidence whose inputs hold that version, single-item ones included).
    - `compat.evidence.add {evidence: [{check, items?: [id], components?: [asm component id], result: "pass"|"fail", numbers?}]}`: maps components and items to the vrefs of `current` (error "run compat.impact or compat.stage first" when none), stores pending.

- [ ] **Step 1: Write the failing tests** (scratch `.viaform` zips built with `zip::ZipWriter` as in `core/src/project.rs` tests)

```rust
#[test] fn stage_writes_the_compat_entries_into_staging()
#[test] fn a_save_without_the_stage_carries_every_compat_entry()
    // source has items/, firmware/, cables/, compat/; staging has none; finish_save(.., drop: &[]) keeps all of them
#[test] fn recording_the_same_project_twice_makes_one_commit()
#[test] fn discover_gives_stable_unique_ids() // bodies "Arm Block", "Arm-Block", "Ärm" -> arm-block, arm-block-2, rm
#[test] fn firmware_import_skips_build_trees_and_refuses_large_folders()
#[test] fn a_corrupt_board_gives_an_unknown_item_and_the_rest_extracts() // board.vfpcb = "x": board state error, fw still extracted
#[test] fn the_first_stage_accepts_the_providers_contract()
#[test] fn removing_an_item_drops_its_owned_files_on_the_next_stage()
```

- [ ] **Step 2: Run** `cargo test --release -p viaform-core compat`: fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run** `cargo test --release -p viaform-core`: pass.
- [ ] **Step 5: Commit** `git commit -m "VF-42 core: compat stage, record and engine ops" -- core/src/compat` plus the `core/src/lib.rs` hunk.

### Task 9: Evidence writers and the spec 8 integration tests

**Files:**
- Create: `core/tests/compat_handkit.rs`, `core/tests/compat_evidence.rs`, `core/src/bin/viaform-compat.rs`, `scripts/fw-evidence.sh`
- Modify: `core/src/asm/mod.rs` (the `interference` op), `core/src/asm/compat.rs`, `core/src/compat/mod.rs`

**Interfaces:**
- Consumes: Tasks 5, 7, 8; `asm::collide::Options` (`include_adjacent`).
- Produces:
  - In `Asm::call`, `interference` with `include_adjacent: true` adds `evidence: [{check: "asm.interference", components: [a, b], result, numbers: {overlap_mm3}}]` for every jointed pair (pass when the pair is not in `pairs`). Without `include_adjacent` the reply is unchanged.
  - `compat.verify {project, history}` (with `cad`): runs that interference on the project's assembly (geometry from the design when `cad` is given, proxies otherwise), adds the evidence, answers `{edges}`.
  - `asm::compat::pcb_evidence(checks: &Value) -> (Outcome, BTreeMap<String, f64>)` for `pcb.checks` replies (`fail` when any ERC or DRC error; numbers `erc_errors`, `drc_errors`, `warnings`); `compat.evidence.add` takes an entry with `checks` (such a reply) in place of `result` and fills result and numbers from it.
  - CLI `viaform-compat evidence --project <p> --history <h> --check <id> --items <a,b> --result pass|fail [--number k=v]...`: maps items to the vrefs in the project's `compat/interfaces/`, writes `compat/evidence/<sha>.json` with `write_entries`, records a commit "Evidence <check>". Exit 0 on success, 2 with a message on stderr otherwise.
  - `scripts/fw-evidence.sh <project.viaform> <firmware item> <board item>`: runs `cargo test --release -p handkit-fw-core --features std`, then the CLI with `--check fw.test` and `pass` or `fail` from the exit status.

- [ ] **Step 1: Write the failing integration tests**

`compat_handkit.rs` (spec 8, pin map change): builds a scratch project with `viaform.json` (format 2), `board.vfpcb` from `docs/handkit/pcb/md/logic/handkit-md-logic.vfpcb`, `firmware/handkit.hk-md-fw/src/r5/link.rs`, `.../src/r5/mod.rs`, `.../src/bin/hk_md.rs` (by `include_str!`), item `handkit.hk-md-l` (board), item `handkit.hk-md-fw` (firmware, uses `{item: handkit.hk-md-l, interface: pinout.U1}`), cable `handkit.enc-cable` from `compat.cable.from_connector` on `J9`; stage, finish, record; then swaps the net names `ENC_DO` and `ENC_CS` in the board project and runs `compat.impact`.

```rust
#[test] fn changing_the_hk_md_pin_map_names_the_firmware_and_cable_edges() {
    let reasons: Vec<String> = breaks.iter().map(|b| b.reason.clone()).collect();
    assert!(reasons.contains(&"pinout.U1 pin GPIO6: board has ENC_CS, firmware expects ENC_DO".into()), "{reasons:?}");
    assert!(reasons.contains(&"connector.J9 pin 2: board has ENC_CS, cable expects ENC_DO".into()), "{reasons:?}");
    assert!(breaks.iter().all(|b| b.provider.starts_with("handkit.hk-md-l@")));
}
#[test] fn an_unchanged_board_has_no_impact()
```

`compat_evidence.rs` (spec 8, evidence): an assembly with components `a` and `b` (proxies side by side, 1 mm apart) and joint `Rev1`, items `component:a` and `component:b`.

```rust
#[test] fn interference_evidence_verifies_then_a_change_drops_the_edge() {
    // stage + record; compat.verify -> edge b requires joint.Rev1 from a: verified
    // move b's proxy 3 mm into a, stage: new version of b, edge compatible (no evidence for this pair)
    // compat.verify again: overlap -> fail evidence -> broken
}
#[test] fn cli_records_firmware_test_evidence() // runs the built binary (env!("CARGO_BIN_EXE_viaform-compat"))
```

- [ ] **Step 2: Run** `cargo test --release -p viaform-core --test compat_handkit --test compat_evidence`: fail.
- [ ] **Step 3: Implement** the interference evidence, `compat.verify`, `pcb_evidence`, the CLI and the script.
- [ ] **Step 4: Run** the same tests and `cargo test --release -p viaform-core`: pass. `bash scripts/fw-evidence.sh` on the scratch project from the test prints the commit id.
- [ ] **Step 5: Commit** `git commit -m "VF-42 core: evidence from interference, board checks and firmware tests" -- core/tests/compat_handkit.rs core/tests/compat_evidence.rs core/src/bin/viaform-compat.rs scripts/fw-evidence.sh core/src/compat core/src/asm/compat.rs` plus the `interference` hunk of `core/src/asm/mod.rs`.

### Task 10: Bridge

**Files:**
- Create: `bridge/src/compat.rs`, `bridge/include/viaform_compat.h`
- Modify: `bridge/src/lib.rs` (`mod compat;`), `bridge/include/module.modulemap` (`header "viaform_compat.h"`), `bridge/tests/smoke.rs`

**Interfaces:**
- Consumes: Task 8 `viaform_core::compat::Compat::call`.
- Produces (C): `VfCompat *vf_compat_new(void)`, `void vf_compat_free(VfCompat *h)`, `char *vf_compat_call(VfCompat *h, ScSession *sc /* may be null */, const char *op, const char *params_json)`; replies `{"ok": value}` or `{"error": message}`, freed with `sc_string_free`. The header lists every op with its params as `viaform_asm.h` does.

- [ ] **Step 1: Write the failing smoke test**: `vf_compat_new`, `vf_compat_call(h, null, "compat.items", {"history": <scratch dir>})` answers `{"ok": []}`, an unknown op answers `{"error": ...}`, `vf_compat_free(null)` is safe.
- [ ] **Step 2: Run** `cargo test --release -p viaform-ffi --test smoke`: fail (unresolved symbol).
- [ ] **Step 3: Implement** after the `vf_asm_*` pattern in `bridge/src/asm.rs` (`guard`, `out`, `text`).
- [ ] **Step 4: Run** the smoke test, then `sh scripts/build-bridge.sh release`: both succeed.
- [ ] **Step 5: Commit** `git commit -m "VF-42 bridge: vf_compat handle and ops" -- bridge/src/compat.rs bridge/include/viaform_compat.h bridge/tests/smoke.rs` plus the registration hunks.

### Task 11: Swift engine and model

**Files:**
- Create: `apple/Shared/Compat/CompatEngine.swift`, `apple/Shared/Compat/CompatModel.swift`, `apple/Shared/Compat/CompatSelfTest.swift`
- Modify: `apple/Shared/Pro/Project/VersionsModel.swift`, `apple/Shared/Pro/Project/VersionsScreen.swift`, `apple/Desk/DeskDrawingWorkspace.swift` and `apple/Touch/TouchDrawingWorkspace.swift` (one line each: `CompatSelfTest.runIfAsked()` beside `AssembleSelfTest.runIfAsked()`)

**Interfaces:**
- Consumes: Task 10 C functions; `CADEngine.withSession`; `RustFlow.take`.
- Produces:
  - `final class CompatEngine: @unchecked Sendable { func call(_ op: String, _ params: [String: Any], design: CADEngine?) throws -> Any }` (lock held per call, like `AssembleEngine.call`).
  - Value types: `enum CompatEdgeState: String { case verified, compatible, broken, unknown; var vfStatus: VFStatus /* verified .current, compatible .running, broken .failed, unknown .empty */; var title: String }`, `struct CompatVersion: Identifiable, Hashable { vref, label, number, commit, date, tags }`, `struct CompatItem: Identifiable, Hashable { id, kind, name, current: String?, label, number, dirty, worst: CompatEdgeState, versions: [CompatVersion] }`, `struct CompatEdge: Identifiable, Hashable { requirer, provider: String?, interface, state, reason: String? }`, `struct CompatBreak: Identifiable, Hashable { requirer, provider, interface, reason }`, `struct CompatGraph { nodes: [Node{id, item, kind, label}], edges: [CompatEdge] }`.
  - `@MainActor @Observable final class CompatModel`: `static func of(_ design: DesignModel) -> CompatModel` (one per window, weak map like `JointSession.of`); `static func historyURL(for project: URL) -> URL` (`<path>-data/history`); `static let ownedEntries = ["items/", "compat/interfaces/", "firmware/", "cables/"]`; `private(set) var items: [CompatItem]`, `var selected: String?`, `private(set) var edges: [CompatEdge]`, `private(set) var graph: CompatGraph?`, `private(set) var latestGood: [String: String]?`, `var error: String?`; async funcs `refresh(project: URL?)`, `discover(project: URL) -> [CompatItem]`, `addSuggested(project: URL)`, `add(_ item: [String: Any])`, `remove(_ id: String)`, `importFirmware(item: String, folder: URL)`, `cableFrom(connector: String, board: String, project: URL)`, `accept(item: String, use: String)`, `tag(item: String, label: String, vref: String?)`, `loadDetail(item: String, project: URL)` (timeline, where used, graph depth 2, edges), `verify(project: URL, design: DesignModel)`, `addEvidence(_ list: [[String: Any]])`, `stage(staging: URL, project: URL, design: DesignModel) -> [CompatBreak]?` (nil on failure, `error` set), `record(project: URL, message: String)`. Every engine call runs off the main actor (`Task.detached`), with `design.engine.withSession` when the op needs the design.
  - `VersionsModel`: `var projectHistory: URL?`; when set, `path` is it, `isReadOnly == true`, and `commit`, `checkout`, `createBranch`, `deleteBranch`, `tag` return without calling the engine. `VersionsScreen` hides those controls when `isReadOnly` and shows "Project history (read only): <name>".
  - `CompatSelfTest.runIfAsked()` (`--compat-selftest`), `CompatSelfTest.checks() -> [(Bool, String)]` (shared checks; Tasks 12 to 14 add theirs), output `PASS`/`FAIL` lines then `ALL PASS` or `N FAILED`, exit code as `AssembleSelfTest`.

- [ ] **Step 1: Write the self-test checks first** in `CompatSelfTest.checks()`: open the bundled HandKit sample (`SampleProjects.open(.hand, in:)`), save it to a temp `.viaform`, `addSuggested` gives at least a board, an assembly and one part item; `refresh` lists them with `number == 1` after the save's record; `historyURL` ends in `.viaform-data/history`; "Versions screen on a project history is read only" (`VersionsModel` with `projectHistory` set: `isReadOnly` and `commit(message:)` returns false without a new revision).
- [ ] **Step 2: Build and run** the Mac self test command: fails to compile (no `CompatModel`).
- [ ] **Step 3: Implement** the files above; `cd apple && xcodegen generate`.
- [ ] **Step 4: Run** the Mac self test: the Task 11 lines pass (lines of later tasks not added yet).
- [ ] **Step 5: Commit** `git commit -m "VF-42 apple: compat engine, model and self test" -- apple/Shared/Compat apple/Shared/Pro/Project/VersionsModel.swift apple/Shared/Pro/Project/VersionsScreen.swift` plus the two one-line hunks.

### Task 12: Save hook, impact sheet and evidence hooks in the app

**Files:**
- Create: `apple/Shared/Compat/ImpactSheet.swift`
- Modify: `apple/Shared/Flow/ProjectFiles.swift` (`write`), `apple/Desk/ProjectWindow.swift` (presents the sheet), `apple/Shared/Assemble/AssembleModel.swift` (interference evidence), `apple/Shared/Model/PCBModel.swift` (checks evidence), `apple/Shared/Compat/CompatSelfTest.swift`

**Interfaces:**
- Consumes: Task 11 `CompatModel.stage/record/addEvidence`, `CompatBreak`.
- Produces:
  - `ProjectFiles.confirmImpact: (@MainActor ([CompatBreak]) async -> Bool)?` (static; nil means save without asking, the iPad and iPhone case).
  - In `ProjectFiles.write`, after the assembly is written into `staging`: `CompatModel.of(c.design).stage(staging:project:design:)`; nil keeps the save going without compat (the error shows in the Data Panel) and passes no owned entries in `drop`; non-empty breaks with `confirmImpact` set and answered false stops the save with "Save cancelled: N links would break"; otherwise `drop += CompatModel.ownedEntries`. After a successful `finish`: `record(project: url, message: "Saved \(name)")`; a record failure is reported but the save stays successful. On `saveAs` from project A to B, A's `-data/history` is copied to B's when B has none (before the record).
  - `ImpactSheet(breaks: [CompatBreak], onSave: () -> Void, onCancel: () -> Void)`: title "\(n) links would break", one row per break ("elbow-cap V4 slot.driver.holes: ..." with the reason), buttons Save Anyway and Cancel (Cancel is the default action, Escape cancels). The Mac `ProjectWindow` sets `confirmImpact` to show it as a sheet and resume with the answer through a `CheckedContinuation`.
  - Evidence hooks, each one `CompatModel.of(design).addEvidence(...)` call, no result computed in Swift:
    - `AssembleModel`: when an interference reply carries `evidence`, pass it as is.
    - `PCBModel`: after `checks = engine.checks()`, `{check: "pcb.checks", items: [<board item>], checks: <the reply>}` (Task 9 derives result and numbers).
    - `MakeModel` (`apple/Shared/Make/MakeModel.swift`): when a check report arrives, `{check: "make.check", items: <every part and board item>, result: <"fail" when any check has severity error, else "pass">, numbers: {errors, warnings}}`.
    - `StressModel` (`apple/Shared/Generate/StressModel.swift`): when a study finishes, `{check: "fea.stress", items: [<the studied body's item>], result: <"pass" when the minimum safety factor reaches the study's target>, numbers: {min_safety_factor}}`; no item for the body, no evidence.
    Single-item evidence never verifies an edge; it shows on that version's timeline row (Task 13).

- [ ] **Step 1: Add the self-test lines**: "a breaking save shows the impact sheet" (create a cable from a board connector, save, rename that connector pin's net with `pcb.run("net.rename", ...)`, save with `confirmImpact` stubbed to record its breaks and answer false: one break, the file on disk unchanged); "Save Anyway saves and records a new version"; "a save without compat keeps items" (stage forced to fail: the saved zip still holds `items/`); "Save As copies the history"; "interference with adjacent pairs adds evidence".
- [ ] **Step 2: Run** the Mac self test: the new lines fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run** the Mac self test and the full `--selftest`: no `FAIL`. `bash scripts/lint-ui-tokens.sh`: exit 0.
- [ ] **Step 5: Commit** `git commit -m "VF-42 apple: impact sheet on save, versions recorded per save, check evidence" -- apple/Shared/Compat/ImpactSheet.swift apple/Shared/Compat/CompatSelfTest.swift` plus the hunks of the four modified files (partial-apply recipe for the shared ones).

### Task 13: Mac Data Panel, version timeline and Compatibility tab

**Files:**
- Create: `apple/Desk/DataPanelItems.swift`, `apple/Shared/Compat/CompatGraphView.swift`, `apple/Shared/Compat/ItemTimeline.swift`
- Modify: `apple/Desk/DeskPanels.swift` (`DataPanel` gains an Items section for an open project), `apple/Shared/Compat/CompatSelfTest.swift`

**Interfaces:**
- Consumes: Task 11 model; `FlowModel.documentKey` for the project path; theme tokens (`theme.ink`, `theme.inkSecondary`, `theme.panel`, `theme.well`), `VFStatusDot`, `VFCaption`, `VFFont`, `VFSpace`.
- Produces:
  - `DataPanelItems(model: DesignModel)`: under "Items", one row per `CompatItem`: kind symbol (`cube` part, `cpu` board, `memorychip` firmware, `cable.connector` cable, `square.stack.3d.up` assembly, `shippingbox` bought), name, version badge (`label`, a dot when `dirty`), `VFStatusDot(status: worst.vfStatus, reason:)`; context menu Add Tag, Accept Changes (for a broken accepted requirement), Remove Item; footer buttons Add Suggested Items, Import Firmware… (`NSOpenPanel`, folders only), New Cable from Connector…; row click opens `ItemDetailSheet`.
  - `ItemDetailSheet(item: String)` (720 x 520): header with name, kind and current label; segmented Versions / Compatibility. Versions = `ItemTimeline` (Fusion version history look: newest first, `V<n>` or tag, date, message, the checks run on that version with their result, Add Tag per row). Compatibility = `CompatGraphView` centred on the item (left) and a reasons list (right: one row per edge, state dot, interface, provider label, reason), a Verify button (`verify`), a "Latest good set" line from `latestGood`.
  - `CompatGraphView(graph: CompatGraph, root: String)`: SwiftUI `Canvas`, columns by distance from the root (requirers left, providers right), edges coloured by `state.vfStatus` through the theme, nodes as rounded labels; accessibility: one element per edge with "\(requirer) to \(provider), \(interface): \(state.title), \(reason)".
  - `ItemTimeline(versions: [CompatVersion], onTag: (CompatVersion) -> Void)` shared with Task 14.

- [ ] **Step 1: Add the self-test lines** (Mac only, `#if os(macOS)`): "Data Panel lists items with version badges" (rows count equals `items.count`, each badge equals `label`); "an item opens its timeline and Compatibility tab"; "the graph puts the board to the right of the firmware"; "Add Tag names the version" (label `rev-a` shows in the badge).
- [ ] **Step 2: Run** the Mac self test: new lines fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run** the Mac self test, the full `--selftest` and the UI lint: pass.
- [ ] **Step 5: Commit** `git commit -m "VF-42 mac: Data Panel items, version timeline and Compatibility tab" -- apple/Desk/DataPanelItems.swift apple/Shared/Compat/CompatGraphView.swift apple/Shared/Compat/ItemTimeline.swift apple/Shared/Compat/CompatSelfTest.swift` plus the `DeskPanels.swift` hunk.

### Task 14: iPad and iPhone item library and item sheet

**Files:**
- Create: `apple/Touch/TouchItemsLibrary.swift`
- Modify: `apple/Touch/TouchSheets.swift` (a "Items" `NavigationLink` row in `TouchBrowserSheet`, under "Pipeline outputs"), `apple/Shared/Compat/CompatSelfTest.swift`

**Interfaces:**
- Consumes: Task 11 model, Task 13 `ItemTimeline` and `CompatGraphView`.
- Produces:
  - `TouchItemsLibrary(model: DesignModel)`: Shapr3D-style grid (`LazyVGrid`, adaptive 150 pt tiles, touch targets at least `VFSize.touchTarget`): kind symbol, name, version badge, state dot; toolbar Add Suggested Items, Import Firmware (`fileImporter` with `.folder`); tile tap presents `TouchItemSheet`.
  - `TouchItemSheet(item: String)`: detents `.medium, .large`; `ItemTimeline`, then a compact compatibility list (state dot, interface, provider, reason); `CompatGraphView` above the list only when `UIDevice.current.userInterfaceIdiom == .pad` (never on iPhone).
  - iPad and iPhone show no impact sheet (Task 12 leaves `confirmImpact` nil there); a broken item shows its red dot and reason in the grid.

- [ ] **Step 1: Add the self-test lines** (`#if os(iOS)`): "the library grid shows one tile per item with its badge"; "the item sheet lists the edges"; "the graph shows on iPad only" (`TouchItemSheet.showsGraph(idiom:)` true for `.pad`, false for `.phone`).
- [ ] **Step 2: Run** the iPad self test: new lines fail.
- [ ] **Step 3: Implement** as specified.
- [ ] **Step 4: Run** the iPad self test and the full iPad `--selftest`, then the Mac self test again: pass. UI lint exit 0.
- [ ] **Step 5: Commit** `git commit -m "VF-42 ipad: item library with version badges and item sheet" -- apple/Touch/TouchItemsLibrary.swift apple/Shared/Compat/CompatSelfTest.swift` plus the `TouchSheets.swift` hunk.

### Task 15: Docs and wrap-up

**Files:**
- Create: `compat/README.md`, `docs/guides/versions-and-compatibility.md`
- Modify: `AGENTS.md` (Layout: `compat/` line), `README.md` (flag table: `--compat-selftest`), `docs/guides/viaform-file-format.md` (the new entries and the data folder history), `history/README.md` (replace the "Branchement prévu" plan with a pointer to `core/src/compat/record.rs`), `BOARD.md` (via `board`)

- [ ] **Step 1: Write the docs**: `compat/README.md` (model, entry layout, contract types and canonical rules, matching rules and tolerances, edge states, ops list, CLI); the guide for users (Data Panel, tags, Accept Changes, Verify, impact sheet, firmware import and `scripts/fw-evidence.sh`, what is out of scope per spec 9).
- [ ] **Step 2: Check** `grep -rn $'\xe2\x80\x94' compat docs/guides/versions-and-compatibility.md AGENTS.md README.md` prints nothing; `cargo test --release --workspace --exclude viaform-mujoco`, the Mac and iPad full `--selftest` and `--compat-selftest`: all pass.
- [ ] **Step 3: Commit** `git commit -m "VF-42 docs: versions and compatibility guide, compat README" -- compat/README.md docs/guides/versions-and-compatibility.md AGENTS.md README.md docs/guides/viaform-file-format.md history/README.md`
- [ ] **Step 4: Board**: `board set VF-42 --reste "<what is left>"` or `board move VF-42 done`, `board lint`, `git commit -m "board: VF-42" -- BOARD.md`.
