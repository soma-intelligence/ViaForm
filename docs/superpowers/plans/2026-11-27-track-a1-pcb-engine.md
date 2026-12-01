# Track A1: PCB engine swap (viaform-pcb replaces PCBCraft) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Swift apps (Mac and iPad) and the shared core run on the clean-room `viaform-pcb` engine instead of PCBCraft, with board outline, cutouts, rules, net classes, values, zones, a cancellable autoroute job, silkscreen, ODB++ and external viewer gates, and old `board.pcbcraft` projects migrated on open.

**Architecture:** Engine work first, in `pcb/` (routing plan with progress, silkscreen font, ODB++ writer), then one atomic swap of `viaform-core` and the C bridge onto `viaform_pcb::Session`, then the link, BOM and migration on the new model, then the bridge route job on `core::flow::Worker`, then Swift (model, Mac UI, iPad UI), then the external parity gates. PCBCraft stays only in `core/src/migrate.rs` behind a default cargo feature.

**Tech Stack:** Rust 2024 workspace (`pcb`, `core`, `bridge`, `bom`), C ABI (`bridge/include`), SwiftUI (macOS 26, iPadOS 26) generated with xcodegen, `flate2` and `tar` (pure Rust) for the ODB++ archive.

**Spec:** `docs/specs/2026-11-27-track-a-full-chain.md` lot A1 plus sections 4, 5, 6 and 8 as they apply to A1. Parent: `docs/specs/2026-11-27-sota-redesign.md`. Read with `pcb/PARITY.md` and `pcb/CLEANROOM.md`.

## Global Constraints

- Never write the em dash character (U+2014) anywhere: code, comments, docs, commit messages, UI strings. Use a colon, comma, period or parentheses. Check with `git diff --cached | grep -n $'\xe2\x80\x94'` before every commit (must print nothing).
- No Claude attribution in commits: no `Co-Authored-By` line, no "Generated with" line, no robot emoji.
- Commit messages are plain English sentences, as in `git log --oneline -20` (example: "Silkscreen references and part outlines in the Gerber set, drawn with a built-in stroke font"). No `feat:` prefixes.
- Commit only your own paths with `git commit -m "..." -- <path> <path>`. Never `git add -A`, never `git add .`, never `git stash`, never switch or create branches, never rebase. Work in the main checkout on `fusion-layout`; no git worktree of any kind.
- Other sessions edit this checkout at the same time. Before committing a file that others also touch (`bridge/src/lib.rs`, `bridge/Cargo.toml`, root `Cargo.toml`, `Cargo.lock`, `core/src/lib.rs`, `core/Cargo.toml`, `bridge/include/module.modulemap`, `bridge/src/flow.rs`, `apple/project.yml`, `apple/Desk/ProjectWindow.swift`), run `git diff -- <file>`. If it shows hunks that are not yours, do not use `git commit -- <file>` (it would commit their hunks): write your hunk alone to a patch (`git diff -U0 -- <file> > /tmp/a1.patch`, delete the other hunks from the patch), check `git diff --cached` is empty, `git apply --cached --unidiff-zero /tmp/a1.patch`, then `git commit -m "..."` with no paths.
- Shared files (`bridge/src/lib.rs`, `bridge/Cargo.toml`, root `Cargo.toml`, `apple/project.yml`, `apple/Desk/ProjectWindow.swift`, `bridge/include/module.modulemap`, `core/src/lib.rs`) get one-line registration edits only, committed immediately after they compile. The one exception is Task 4 removing the PCB and link sections from `bridge/src/lib.rs` (moved to `bridge/src/pcb.rs` and `bridge/src/pcb_link.rs`); do it as one commit of its own, nothing else in it.
- Mac and iPad ship together: a UI capability is not done until it exists on both (Mac layout identical to Fusion Electronics and the existing KiCad-like ribbon in `apple/Desk/DeskPCBView.swift`; iPad identical to the Shapr3D grammar in `docs/research/cad-ui/shapr3d-ipad.md`: tool column, option rows, parameter cards, keypad). Do not hand a build to Quentin between Task 10 and Task 11.
- Every user action is an engine command with a schema listed by `viaform_pcb::commands()` (id, group, label, params, mutates). No board logic in Swift; Swift builds params, calls the engine and draws.
- `pcb/` stays clean-room (`pcb/CLEANROOM.md`): never open, read, search or list `engines/`, KiCad source or any GPL or LGPL source while writing `pcb/`. Log every new source and crate in `pcb/CLEANROOM.md`. `pcb/` licence stays MIT OR Apache-2.0; new crates must be MIT or Apache-2.0 and link no C.
- A failed command leaves the document unchanged and its engine message is shown in the dialog's `InlineError` (spec section 5).
- Long work (autoroute) runs on `core::flow::Worker`, off the main thread, with progress and Cmd-. cancel.
- `.viaform` format bumps are coordinated with track B: before changing `FORMAT_VERSION` in `core/src/project.rs`, run `git log -p -3 -- core/src/project.rs`; if track B already bumped it, take the next number. Older apps must refuse newer files with a message.
- Green at every commit: `cargo test --workspace --exclude viaform-node`, `cargo check -p viaform-node`, and, for any task touching Swift or the bridge, the Mac and iPad self tests (`--selftest`).
- Ask Quentin before any download or install (Task 3 spec download, Task 12 tools). Nothing is uploaded anywhere.

### Commands used throughout

| What | Command |
|---|---|
| PCB engine tests | `cargo test -p viaform-pcb` |
| Core, bridge, BOM tests | `cargo test -p viaform-core`, `cargo test -p viaform-ffi`, `cargo test -p viaform-bom` |
| Whole workspace | `cargo test --workspace --exclude viaform-node` and `cargo check -p viaform-node` |
| Apple bridge | `scripts/build-bridge.sh` |
| Xcode project | `cd apple && xcodegen generate` |
| Mac build and self test | `xcodebuild -project apple/ViaForm.xcodeproj -scheme ViaForm-macOS -configuration Debug -derivedDataPath build/dd build` then `build/dd/Build/Products/Debug/ViaForm.app/Contents/MacOS/ViaForm --selftest` (expected: no `FAIL` line, exit 0) |
| iPad self test | build scheme `ViaForm-iOS` for an iPad simulator, `xcrun simctl install booted <app>`, `xcrun simctl launch --console booted <bundle id> --selftest` (bundle id from `xcodebuild -showBuildSettings -scheme ViaForm-iOS | grep PRODUCT_BUNDLE_IDENTIFIER`; expected: no `FAIL` line) |

## Review Focus

1. **The board changes, or the user cancels, while the autoroute runs.** Expected: a stale plan is refused with "The board changed while routing; route again", a cancel leaves the board exactly as it was, and no half-applied tracks ever land. Tests: Task 1 `route_apply_rejects_a_stale_plan`, Task 8 `route_job_cancel_leaves_the_board_unchanged` and `finish_after_an_edit_is_refused_as_stale`.
2. **An old project whose `board.pcbcraft` holds things the converter cannot map (custom library parts, damaged JSON).** Expected: the project opens, what maps is migrated with a warning per skipped item, a total failure opens without a board and a banner, and the original `board.pcbcraft` bytes are never lost, even after a save. Tests: Task 7 `a_failed_migration_opens_without_board_and_keeps_the_bytes`, `unmapped_parts_become_warnings`.
3. **A footprint on the back, turned 90 degrees.** Expected: Swift pad positions, Gerber pads, the 3D link, ODB++ and the KiCad export all agree (mirror then turn, KiCad convention). Tests: Task 3 `odb_back_side_parts_are_mirrored`, Task 5 `back_side_parts_hang_under_the_board`, Task 9 self test "pad positions match the engine after rotate and flip".
4. **A non-rectangular outline with cutouts sent to 3D and to fabrication.** Expected: the 3D board, the Edge_Cuts Gerber, the ODB++ profile and the KiCad outline all follow the polygon, holes at their true diameter. Tests: Task 5 `board_follows_a_non_rectangular_outline`, `holes_are_cut_at_their_true_diameter`.
5. **Reference or value text with characters outside the font (`µ`, `Ω`, lowercase, empty).** Expected: lowercase maps to capitals, unknown characters draw a box glyph, empty text draws nothing, never a panic or a malformed Gerber. Test: Task 2 `font_falls_back_on_unknown_characters`.

---

### Task 0: Baseline and legacy project inventory

**Files:**
- Modify: `pcb/PARITY.md` (new section "Legacy projects to migrate")

**Interfaces:**
- Consumes: nothing.
- Produces: the list of Quentin's `.viaform` files holding `board.pcbcraft`, used by Task 7 and by the final removal of PCBCraft (spec section 8, "liste à faire au début d'A1").

- [ ] **Step 1: Check the baseline is green**

Run: `cargo test --workspace --exclude viaform-node`
Expected: all tests pass. If not, stop and report the failing test to the caller; do not start A1 on a red tree.

- [ ] **Step 2: List projects with a PCBCraft board**

Run: `mdfind -name .viaform | while read f; do unzip -l "$f" 2>/dev/null | grep -q board.pcbcraft && echo "$f"; done`
Expected: a list of paths (possibly empty).

- [ ] **Step 3: Record the list in `pcb/PARITY.md`**

Add a section "Legacy projects to migrate (2026-11-27)" with each path and the note: "PCBCraft leaves the binary when Quentin confirms each of these opened and saved as `board.vfpcb`."

- [ ] **Step 4: Commit**

```bash
git commit -m "List the projects that still carry a PCBCraft board, to migrate before PCBCraft leaves the app" -- pcb/PARITY.md
```

---

### Task 1: Routing plan with progress and cancel, `route.apply`, richer inspect

**Files:**
- Modify: `pcb/src/router.rs` (`autoroute` split into `plan` and `apply_plan`)
- Modify: `pcb/src/engine.rs` (`route.auto` on top of the split, new `route.apply`, `route_options`, inspect fields, listing)
- Test: `pcb/tests/engine.rs`, `pcb/tests/flight_controller.rs`

**Interfaces:**
- Consumes: `router::Options`, `router::Report`, `Session`.
- Produces:
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct PlannedTrack { pub net: Id, pub start: Pt, pub end: Pt, pub layer: String }`
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct PlannedVia { pub net: Id, pub at: Pt }`
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct Plan { pub width: Nm, pub tracks: Vec<PlannedTrack>, pub vias: Vec<PlannedVia>, pub report: Report }` (`Report` gains `Serialize, Deserialize`)
  - `pub fn plan(p: &Project, opt: &Options, tick: &mut dyn FnMut(usize, usize) -> bool) -> Result<Plan>`: `tick(done, total)` is called after each connection attempt; returning `false` stops with `EngineError::new("cancelled", "Routing was cancelled")`.
  - `pub fn apply_plan(p: &mut Project, plan: &Plan)` (adds tracks and vias marked `auto: true`, vias use `p.rules.via_diameter` and `via_drill`).
  - `router::autoroute(p, opt)` keeps its signature and equals `plan(p, opt, &mut |_, _| true)` then `apply_plan`.
  - `#[derive(Clone)]` on `Options`.
  - `pub fn route_options(p: &Project, params: &Value) -> Result<router::Options>` in `engine.rs` (the parsing now inside `"route.auto"`, same defaults and errors).
  - Command `route.apply` (group TRACK, mutating): params `{"plan": Plan, "base_revision": u64}`; refuses with code `stale_plan` and message "The board changed while routing; route again" when `base_revision != self.revision`; otherwise applies, refills zones when any exist, replies `{"result": report}`.
  - `inspect()["project"]` gains `"rules"` (the `rules_json` object), `"net_classes"` (`[{name, clearance, track_width}]` in mm), and each zone gains `clearance`, `thermal_gap`, `spoke_width`, `min_width` (mm).

- [ ] **Step 1: Write the failing tests**

In `pcb/tests/flight_controller.rs`:

```rust
#[test]
fn route_plan_reports_progress_and_can_be_cancelled() {
    let s = Session::sample();
    let opt = viaform_pcb::engine::route_options(&s.project, &json!({})).unwrap();
    let mut seen = vec![];
    let plan = viaform_pcb::router::plan(&s.project, &opt, &mut |d, t| { seen.push((d, t)); true }).unwrap();
    assert_eq!(plan.report.routed, 23);
    assert_eq!(seen.last().unwrap().1, 23);
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0));
    let mut n = 0;
    let err = viaform_pcb::router::plan(&s.project, &opt, &mut |_, _| { n += 1; n < 3 }).unwrap_err();
    assert_eq!(err.code, "cancelled");
}

#[test]
fn route_auto_equals_plan_then_apply() {
    let mut a = Session::sample();
    a.call("route.auto", &json!({})).unwrap();
    let mut b = Session::sample();
    let opt = viaform_pcb::engine::route_options(&b.project, &json!({})).unwrap();
    let plan = viaform_pcb::router::plan(&b.project, &opt, &mut |_, _| true).unwrap();
    let rev = b.revision;
    b.call("route.apply", &json!({"plan": plan, "base_revision": rev})).unwrap();
    assert_eq!(a.project.board.tracks, b.project.board.tracks);
    assert_eq!(a.project.board.vias, b.project.board.vias);
    b.call("undo", &json!({})).unwrap();
    assert!(b.project.board.tracks.is_empty(), "one undo step removes the whole route");
}

#[test]
fn route_apply_rejects_a_stale_plan() {
    let mut s = Session::sample();
    let opt = viaform_pcb::engine::route_options(&s.project, &json!({})).unwrap();
    let plan = viaform_pcb::router::plan(&s.project, &opt, &mut |_, _| true).unwrap();
    let rev = s.revision;
    let f = s.project.board.footprints[0].id;
    s.call("footprint.move", &json!({"id": f, "position": {"x": 5, "y": 5}})).unwrap();
    let before = s.project.clone();
    let err = s.call("route.apply", &json!({"plan": plan, "base_revision": rev})).unwrap_err();
    assert_eq!(err.code, "stale_plan");
    assert_eq!(s.project, before);
}
```

In `pcb/tests/engine.rs`:

```rust
#[test]
fn inspect_carries_rules_net_classes_and_zone_settings() {
    let mut s = Session::sample();
    s.call("netclass.set", &json!({"name": "Power", "clearance": 0.3, "track_width": 0.6})).unwrap();
    let gnd = s.project.net_by_name("GND").unwrap().id;
    s.call("zone.add", &json!({"net": gnd, "layer": "B.Cu", "points": [{"x":0,"y":0},{"x":10,"y":0},{"x":10,"y":10}], "thermal_gap": 0.4})).unwrap();
    let i = s.inspect();
    assert_eq!(i["project"]["rules"]["clearance"], json!(0.2));
    assert_eq!(i["project"]["net_classes"][0]["name"], "Power");
    assert_eq!(i["project"]["board"]["zones"][0]["thermal_gap"], json!(0.4));
}
```

Add `"route.apply"` to the list in `commands_listing_covers_the_swift_surface`. If the sample's ground net is not named `GND`, use the name `sample.rs` gives it.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p viaform-pcb route_ inspect_carries`
Expected: FAIL to compile (`plan`, `route_options` not found).

- [ ] **Step 3: Implement the split in `pcb/src/router.rs` and the command in `pcb/src/engine.rs`**

`plan` is the body of today's `autoroute` up to the point where it pushes tracks, writing into `Plan` instead of the project; call `tick(routed_or_failed_so_far, airwires.len())` once per popped queue item. `apply_plan` is the tail that allocates ids. Add `route.apply` to `apply` (mutating), add its row to `commands()`, keep `READ_ONLY` unchanged.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p viaform-pcb`
Expected: PASS, including the 33 existing tests (`autoroute_is_deterministic` unchanged).

- [ ] **Step 5: Commit**

```bash
git commit -m "Autoroute splits into a plan with progress and cancel and a route.apply step that refuses a stale plan; inspect carries rules, net classes and zone settings" -- pcb/src/router.rs pcb/src/engine.rs pcb/tests/engine.rs pcb/tests/flight_controller.rs
```

---

### Task 2: Silkscreen with a built-in stroke font

**Files:**
- Create: `pcb/src/font.rs`
- Modify: `pcb/src/lib.rs` (one line `pub mod font;`), `pcb/src/model.rs` (`Footprint::body_box`), `pcb/src/fab.rs` (silk layers), `pcb/src/engine.rs` (`link_geometry` uses `body_box`), `pcb/CLEANROOM.md`, `pcb/PARITY.md` ("Silkscreen layers are not exported" gap closed)
- Test: `pcb/tests/flight_controller.rs`, unit tests in `pcb/src/font.rs`

**Interfaces:**
- Consumes: `Gerber` builder in `fab.rs`, `Footprint`, `Side`.
- Produces:
  - `pub fn text_strokes(text: &str, at: Pt, height: Nm, rotation: MilliDeg, mirror: bool) -> Vec<Vec<Pt>>` in `pcb/src/font.rs`: polylines in board nanometres, text centred on `at`, glyph cell 4 x 6 units scaled to `height`, advance 5 units, y down on the board.
  - `pub const SILK_TEXT_HEIGHT: Nm = 1_000_000` and `pub const SILK_PEN: Nm = 150_000` in `font.rs`.
  - `impl Footprint { pub fn body_box(&self) -> Aabb }` (pad extent grown by 0.5 mm, the box `link_geometry` computes today; `link_geometry` now calls it).
  - `fab::gerbers` adds `{base}-F_SilkS.gbr` (`%TF.FileFunction,Legend,Top*%`) and `{base}-B_SilkS.gbr` (`Legend,Bot`, text mirrored): per footprint on that side, the body box outline drawn with `SILK_PEN` and the reference centred 0.8 mm above the box (below for the back).

Glyph set: `A` to `Z`, `0` to `9`, space, `-`, `+`, `.`, `/`, `_`, `(`, `)`, `#`, `%`, `:`. Lowercase maps to uppercase. Any other character draws a closed box glyph. Glyphs are drawn new on the 4 x 6 grid; do not copy `handkit/pcb/src/silk.rs` (GPL, other licence).

- [ ] **Step 1: Write the failing tests**

In `pcb/src/font.rs` `#[cfg(test)]`:

```rust
#[test]
fn every_reference_character_has_strokes() {
    for c in "R1 C10 U3 J6 +3V3 GND".chars().filter(|c| *c != ' ') {
        assert!(!text_strokes(&c.to_string(), Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false).is_empty(), "{c}");
    }
}

#[test]
fn font_falls_back_on_unknown_characters() {
    let box_glyph = text_strokes("?", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false);
    assert_eq!(text_strokes("µ", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false), box_glyph);
    assert_eq!(text_strokes("Ω", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false), box_glyph);
    assert_eq!(text_strokes("r1", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false), text_strokes("R1", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false));
    assert!(text_strokes("", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false).is_empty());
}

#[test]
fn strokes_stay_inside_the_text_box_and_mirror() {
    let s = text_strokes("R1", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, false);
    let all: Vec<Pt> = s.iter().flatten().copied().collect();
    let b = Aabb::of(&all);
    assert!(b.max.y - b.min.y <= SILK_TEXT_HEIGHT && b.min.x < 0 && b.max.x > 0);
    let m = text_strokes("R1", Pt::new(0, 0), SILK_TEXT_HEIGHT, 0, true);
    assert_eq!(m[0][0].x, -s[0][0].x);
}
```

In `pcb/tests/flight_controller.rs`:

```rust
#[test]
fn silkscreen_gerbers_carry_every_reference() {
    let (s, _) = routed_sample();
    let g = viaform_pcb::fab::gerbers(&s.project);
    let top = g.iter().find(|(k, _)| k.ends_with("F_SilkS.gbr")).expect("front silk").1;
    assert!(top.contains("%TF.FileFunction,Legend,Top*%"));
    assert!(check_gerber("F_SilkS", top) > 0);
    assert!(g.keys().any(|k| k.ends_with("B_SilkS.gbr")));
    let fronts = s.project.board.footprints.iter().filter(|f| f.side == viaform_pcb::model::Side::Front).count();
    assert!(top.matches("D01*").count() >= fronts * 4, "a box per front part at least");
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p viaform-pcb font silkscreen`
Expected: FAIL to compile (`font` module missing).

- [ ] **Step 3: Implement `text_strokes`, `body_box` and the silk layers**

Rotation uses `Pt::rotate_board`; mirror negates x about `at` before the turn (back side, KiCad convention).

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p viaform-pcb`
Expected: PASS (all tests, `link_geometry_for_send_to_3d` unchanged by the `body_box` refactor).

- [ ] **Step 5: Log the clean-room entry and close the gap**

`pcb/CLEANROOM.md`: "Task 2: silkscreen (2026-11-27). Glyphs drawn new on a 4 x 6 grid from general knowledge of stroke lettering; no font file and no third-party glyph table read." `pcb/PARITY.md`: move the silkscreen line from Known gaps to the table as Done (structural check), viewer check still open.

- [ ] **Step 6: Commit**

```bash
git commit -m "Silkscreen references and part outlines in the Gerber set, drawn with a built-in stroke font" -- pcb/src/font.rs pcb/src/lib.rs pcb/src/model.rs pcb/src/fab.rs pcb/src/engine.rs pcb/tests/flight_controller.rs pcb/CLEANROOM.md pcb/PARITY.md
```

---

### Task 3: ODB++ writer (licence check first)

**Files:**
- Create: `pcb/src/odb.rs`
- Modify: `pcb/src/lib.rs` (one line), `pcb/Cargo.toml` (`flate2 = { version = "1", default-features = false, features = ["rust_backend"] }`, `tar = { version = "0.4", default-features = false }`), `pcb/src/engine.rs` (`export.odb` command, read-only), `pcb/CLEANROOM.md`
- Test: `pcb/tests/odb.rs`

**Interfaces:**
- Consumes: `Project`, `Footprint::pad_position`, `pad_rotation`, `body_box`, `font::text_strokes`, `fab::fracture` (zone fills as hole-free regions).
- Produces:
  - `pub fn odb_tree(p: &Project) -> BTreeMap<String, String>`: relative path to file text, job folder named from `p.name` (same sanitising as Gerber names, lowercase).
  - `pub fn odb_archive(p: &Project) -> Result<Vec<u8>>`: the tree as a gzip tar, entries sorted, fixed mtime 0, mode 0644, so output is deterministic.
  - Command `export.odb` (group MAKE, read-only): params `{"path": "string"}` writes the archive (`.tgz`), replies `{"result": {"path": path}}`.

- [ ] **Step 1: Licence check (STOP point)**

With Quentin's go-ahead for the download, get the ODB++ Design Format Specification 8.1 from the official ODB++ site (odbplusplus.com). Read its licence and terms of use before anything else. Record in `pcb/CLEANROOM.md` a "Task 3" entry: document title, version, date obtained, and a two-sentence summary of what the terms say about writing and distributing an implementation.
- If the terms clearly allow an independent implementation distributed as open source (MIT OR Apache-2.0): continue to Step 2.
- If they forbid it, restrict it to members or approved tools, or are unclear: **stop**, commit only the CLEANROOM entry, and report to the caller with the clause and the fallback: an IPC-2581C writer in `pcb/src/ipc2581.rs` with `pub fn ipc2581(p: &Project) -> String` and command `export.ipc2581 {path}`, built from the public IPC-2581 standard, same tests adapted (XML parsed back instead of tar). Quentin decides (spec section 8).

- [ ] **Step 2: Write the failing tests in `pcb/tests/odb.rs`**

Use the routed drone sample (`Session::sample()` then `route.auto`). Exact file and directory names come from the spec text you read in Step 1; the names below are the expected 8.1 ones, correct them to the spec if they differ.

```rust
#[test]
fn odb_tree_has_matrix_and_every_layer() {
    let t = viaform_pcb::odb::odb_tree(&routed().project);
    let job = t.keys().next().unwrap().split('/').next().unwrap().to_string();
    for f in ["matrix/matrix", "misc/info", "steps/pcb/stephdr", "steps/pcb/profile", "steps/pcb/eda/data"] {
        assert!(t.contains_key(&format!("{job}/{f}")), "missing {f}");
    }
    let matrix = &t[&format!("{job}/matrix/matrix")];
    for layer in ["top", "bottom", "smt", "smb", "sst", "ssb", "drill"] {
        assert!(matrix.contains(&format!("NAME={layer}").to_uppercase()) || matrix.contains(&format!("NAME={layer}")), "{layer} not in matrix");
        assert!(t.contains_key(&format!("{job}/steps/pcb/layers/{layer}/features")), "{layer} has no features");
    }
}

#[test]
fn odb_features_count_matches_board() {
    let s = routed();
    let t = viaform_pcb::odb::odb_tree(&s.project);
    let top = t.iter().find(|(k, _)| k.ends_with("layers/top/features")).unwrap().1;
    let lines = top.lines().filter(|l| l.starts_with("L ")).count();
    let fcu = s.project.board.tracks.iter().filter(|t| t.layer == "F.Cu").count();
    assert_eq!(lines, fcu);
    let drill = t.iter().find(|(k, _)| k.ends_with("layers/drill/features")).unwrap().1;
    let holes = s.project.board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.drill.is_some()).count() + s.project.board.vias.len();
    assert_eq!(drill.lines().filter(|l| l.starts_with("P ")).count(), holes);
}

#[test]
fn odb_components_and_nets_match_project() { /* every component reference appears in comp_+_top/components or comp_+_bot/components; NET records in eda/data == nets with at least one pad */ }

#[test]
fn odb_back_side_parts_are_mirrored() { /* flip one footprint, rotate it 90; its record sits in comp_+_bot with the mirror flag and pad centres equal Footprint::pad_position */ }

#[test]
fn odb_archive_is_a_gzip_tar_of_the_tree() { /* flate2::read::GzDecoder + tar::Archive back: same paths, same bytes as odb_tree */ }

#[test]
fn odb_is_deterministic() { /* two archives of the same project are byte-equal */ }
```

The four bodies in comments are assertions on the named facts; write them as real code.

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p viaform-pcb --test odb`
Expected: FAIL to compile (`odb` module missing).

- [ ] **Step 4: Check crate licences**

Run: `cargo info flate2 tar` and, after adding them, `cargo tree -p viaform-pcb -f '{p} {l}'`
Expected: every new crate MIT and/or Apache-2.0, no `-sys` crate. Add them to the crates table in `pcb/CLEANROOM.md`.

- [ ] **Step 5: Implement `odb_tree`, `odb_archive` and `export.odb`**

Units in millimetres. Layers: `top`, `bottom` (signal: pads, tracks as lines, vias, zone fills as surfaces), `smt`, `smb` (mask pads grown by `fab::MASK_MARGIN`), `sst`, `ssb` (silk strokes from Task 2), `drill` (plated holes as pads), profile from `board.outline` with round cutouts as holes. Components in `comp_+_top` and `comp_+_bot`; nets and pin references in `eda/data`.

- [ ] **Step 6: Run the tests to verify they pass**

Run: `cargo test -p viaform-pcb`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git commit -m "ODB++ archive of the board (matrix, copper, mask, silk, drill, profile, components, nets), written from the public 8.1 specification" -- pcb/src/odb.rs pcb/src/lib.rs pcb/Cargo.toml pcb/src/engine.rs pcb/tests/odb.rs pcb/CLEANROOM.md Cargo.lock
```

(`Cargo.lock` is shared: apply the hunk-only procedure from Global Constraints if it carries other sessions' changes.)

---

### Task 4: Core and bridge run on viaform-pcb (atomic swap, `.viaform` format bump)

**Files:**
- Modify: `core/Cargo.toml` (add `viaform-pcb.workspace = true`; keep `pcbcraft-engine` and `pcbcraft-io` for Task 7 only)
- Modify: `core/src/lib.rs` (shared: narrow edits only) `Workspace.pcb`, `Workspace::new`, `pcb_execute`, `pcb_revision`, `pub use viaform_pcb;` in place of `pub use pcbcraft_engine;`
- Modify: `core/src/flow/commands.rs:135-146` (catalog from `viaform_pcb::commands()`)
- Modify: `core/src/project.rs` (`board.vfpcb`, `FORMAT_VERSION = 2`)
- Modify: `core/src/link.rs:9` (type only: `use viaform_pcb::Session as Pcb;`, revision from `pcb.revision`)
- Create: `bridge/src/pcb.rs` (PcbSession and `pcb_*`), `bridge/src/pcb_link.rs` (`vf_link_*`, moved unchanged)
- Modify: `bridge/src/lib.rs` (remove lines 366-494, add `mod pcb; mod pcb_link; pub use pcb::PcbSession;`), `bridge/Cargo.toml` (`pcbcraft-engine.workspace = true` replaced by `viaform-pcb.workspace = true`), `bridge/include/viaform.h` (comment line "PCB (PCBCraft engine)" becomes "PCB (viaform-pcb engine)")
- Modify: `bom/Cargo.toml` dev-dependency `pcbcraft-engine` to `viaform-pcb`, `bom/tests/bom.rs:336` sample
- Modify: `apple/Desk/DeskPCBView.swift:387-400` (open types `vfpcb`, `kicad_pcb`; save as `.vfpcb`), `apple/Shared/Model/SelfTest.swift:94-125` (sample lookups), `apple/Shared/Model/PCBModel.swift:4` and `apple/Shared/Engine/PCBEngine.swift:4` doc comments
- Test: `core/src/project.rs` tests, `bridge/src/pcb.rs` tests, Swift self test

**Interfaces:**
- Consumes: Task 1 to 3 engine surface.
- Produces:
  - `pub struct Workspace { pub cad: solidcraft_engine::Session, pub pcb: viaform_pcb::Session }` (plus whatever fields other sessions added).
  - `pub fn pcb_execute(s: &mut viaform_pcb::Session, id: &str, p: Value) -> Result<Value, String>` = `s.call(id, &p).map_err(|e| e.message)` (the engine handles undo, redo and the file commands itself).
  - `Workspace::new(true)` holds `viaform_pcb::Session::sample()` (drone flight controller, project name "Flight controller"); `pcb_session_new(true)` the same.
  - `pub struct PcbSession { pub(crate) session: viaform_pcb::Session }` in `bridge/src/pcb.rs`; `pcb_execute` returns `s.session.execute(id, params_json)` (shape `{"ok": ...}` or `{"error", "code"}`); `pcb_inspect`, `pcb_checks`, `pcb_commands` from the new session and `viaform_pcb::commands()`.
  - `core::project::FORMAT_VERSION = 2` (or the next free number, see Global Constraints); the zip holds `viaform.json`, `design.solidcraft`, `board.vfpcb` (`viaform_pcb::to_vfpcb`); `pcb_revision` in the manifest restores `ws.pcb.revision`. Until Task 7, a version 1 file is refused with "This project was saved with the PCBCraft board; the migration lands in the next build".

The spec says the bridge should call `viaform_pcb::call`. That facade is stateless (it reloads the project each call and keeps no undo history or revision), so the bridge holds a `viaform_pcb::Session` and calls `Session::execute`, which is the documented C ABI shape. Mention this in the commit message.

- [ ] **Step 1: Check the Swift command surface**

Run: `grep -hoE '(run|execute)\("[a-z_]+(\.[a-z_]+)+"' apple/Shared/Model/PCBModel.swift apple/Shared/UI/PCBPanels.swift apple/Shared/UI/PCBCanvas.swift apple/Shared/Library/LibraryModel.swift apple/Desk/StageActions.swift apple/Desk/DeskSamples.swift apple/Desk/DeskPCBView.swift apple/Desk/ElectronicsOverlays.swift apple/Touch/TouchPCBView.swift apple/Touch/TouchSampleDrone.swift | sort -u`, then keep only the calls made on a `PCBModel` or `PCBEngine` (read each hit; design calls on `DesignModel` are not PCB ids).
Expected: every PCB id appears in `viaform_pcb::commands()`. Add each id Swift uses for the PCB engine to the list in `commands_listing_covers_the_swift_surface` (`pcb/tests/engine.rs`); if one is missing from the engine, stop and report it.

- [ ] **Step 2: Write the failing tests**

In `core/src/project.rs` tests, update `a_project_round_trips` to assert the zip holds `board.vfpcb` and not `board.pcbcraft`, and add:

```rust
#[test]
fn version_one_is_refused_until_the_migration_lands() {
    // zip with manifest {"format":"viaform","version":1}, design.solidcraft from a fresh Workspace, board.pcbcraft "{}"
    let err = open(&mut Workspace::default(), &path).unwrap_err();
    assert!(err.contains("PCBCraft"), "{err}");
}
```

In `bridge/src/pcb.rs` `#[cfg(test)]`:

```rust
#[test]
fn pcb_execute_runs_viaform_pcb_with_undo() {
    let s = pcb_session_new(false);
    let r = call(s, "component.add", r#"{"kind":"resistor","position":{"x":1,"y":2}}"#);
    assert!(r["ok"]["result"]["id"].is_u64());
    assert_eq!(inspect(s)["project"]["components"].as_array().unwrap().len(), 1);
    call(s, "undo", "{}");
    assert!(inspect(s)["project"]["components"].as_array().unwrap().is_empty());
    let e = call(s, "object.delete", r#"{"id":99999}"#);
    assert!(e["error"].is_string() && e["code"].is_string());
    unsafe { pcb_session_free(s) };
}

#[test]
fn pcb_commands_list_the_new_engine() {
    let ids = commands_ids();
    for want in ["route.auto", "route.apply", "export.odb", "zone.add", "rules.set", "netclass.set", "board.outline.set"] {
        assert!(ids.contains(&want.to_string()), "{want}");
    }
}
```

(`call`, `inspect`, `commands_ids` are small test helpers in the same module wrapping the extern fns with `CString` and `sc_string_free`.)

- [ ] **Step 3: Run to verify failure**

Run: `cargo test -p viaform-core project && cargo test -p viaform-ffi pcb_`
Expected: FAIL (old format written; `bridge/src/pcb.rs` missing).

- [ ] **Step 4: Swap the types in core**

Edit `core/src/lib.rs`, `core/src/flow/commands.rs` (id `pcb.{id}`, `label` from `pcb_label`, `group` from the listing's `group`, `detail` from its `label`), `core/src/project.rs`, `core/src/link.rs:9` and `link.rs:112-114` (`revision` reads `pcb.revision`). `link.rs` keeps reading `pcb.inspect()` until Task 5.

- [ ] **Step 5: Move the bridge PCB code and swap it**

Create `bridge/src/pcb.rs` and `bridge/src/pcb_link.rs`, delete the moved sections from `bridge/src/lib.rs`, swap the line in `bridge/Cargo.toml`. `bridge/src/bom.rs` keeps `with_workspace` unchanged (it moves `viaform_pcb::Session` now).

- [ ] **Step 6: Update the BOM test fixture and node**

`bom/tests/bom.rs:336` uses `viaform_pcb::Session::sample()`; adjust expected references and counts to the drone sample. Run `cargo check -p viaform-node` (node uses `ws.pcb.inspect()`, `checks()`, `link::push`: types follow).

- [ ] **Step 7: Run the Rust suite**

Run: `cargo test --workspace --exclude viaform-node && cargo check -p viaform-node`
Expected: PASS. `core/src/link.rs` test `board_goes_to_3d_and_mounts_on_a_face` now runs on the drone sample; if its seat assertion depended on the LED board size, change the expected translation to `point - outline centre` (drone outline centre).

- [ ] **Step 8: Update the Swift file types and the self test**

`DeskPCBView.open`: `UTType(filenameExtension: "vfpcb")`, `UTType(filenameExtension: "kicad_pcb")`; `save`: `name + ".vfpcb"`. In `SelfTest.swift`, replace hard-coded sample facts: component name `"PCB \(board.project?.name ?? "Board")"`, footprint id `board.project?.board.footprints.first?.id`, a body name from the first component reference, expected seat translation `[30 - cx, -20 - cy, 10]` with `(cx, cy)` the outline bbox centre in the 3D frame.

- [ ] **Step 9: Build and run both self tests**

Run: `scripts/build-bridge.sh && (cd apple && xcodegen generate)`, then the Mac and iPad self test commands from the table.
Expected: no `FAIL` line on either.

- [ ] **Step 10: Commit in three commits**

```bash
git commit -m "Move the PCB and board link entry points out of the bridge's lib.rs into pcb.rs and pcb_link.rs" -- bridge/src/lib.rs bridge/src/pcb.rs bridge/src/pcb_link.rs
git commit -m "The core, the bridge and the BOM run on viaform-pcb instead of PCBCraft (a session with undo, not the stateless facade); .viaform files carry board.vfpcb, format 2" -- core/Cargo.toml core/src/lib.rs core/src/flow/commands.rs core/src/project.rs core/src/link.rs bridge/Cargo.toml bridge/include/viaform.h bom/Cargo.toml bom/tests/bom.rs Cargo.lock
git commit -m "Swift opens and saves .vfpcb boards and the self test reads the drone sample instead of the LED board" -- apple/Desk/DeskPCBView.swift apple/Shared/Model/SelfTest.swift apple/Shared/Model/PCBModel.swift apple/Shared/Engine/PCBEngine.swift
```

The first commit alone does not build if split from the second: make the three commits back to back, with the hunk-only procedure for `bridge/src/lib.rs`, `core/src/lib.rs`, `bridge/Cargo.toml`, `core/Cargo.toml` and `Cargo.lock`. If splitting breaks the build between commits, fold the first two into one commit.

---

### Task 5: Board to 3D link on `link.geometry`, mount rewired

**Files:**
- Modify: `pcb/src/engine.rs` (`link_geometry` gains `copper_merged`)
- Modify: `core/src/link.rs` (whole build path; mount centre)
- Test: `core/src/link.rs` tests, `pcb/tests/flight_controller.rs` (`link_geometry_for_send_to_3d`)

**Interfaces:**
- Consumes: `viaform_pcb::engine::link_geometry(&Project) -> Value` (outline, thickness, holes `{center, diameter, plated, cutout?}`, copper per layer, bodies `{reference, side, min, max, height}`).
- Produces:
  - `link_geometry(..)["copper_merged"]`: `{"F.Cu": [shape], "B.Cu": [shape]}`, each shape `[outer ring, hole rings...]` in mm, the union of that layer's copper items (`i_overlay`, already a dependency), so the core makes a few profiles instead of one per pad.
  - `pub fn push(cad: &mut Cad, pcb: &viaform_pcb::Session) -> Result<Value, String>`, `pub fn mount(cad, pcb, target, point, normal)`, `pub fn linked_revision(cad, pcb) -> Option<u64>`: same signatures and replies as today.
  - 3D frame unchanged: PCB x to x, PCB y to -y, board bottom at z = 0, top at z = thickness (from the geometry, not the old constant 1.6). Body names unchanged: "PCB Board", "PCB Copper", "PCB {reference}".

Build sequence per body: board `sketch.create {plane: "XY"}`, `sketch.line {points, closed: true}` with the outline, `solid.extrude {distance: thickness, body_name: "PCB Board"}`; each merged copper shape the same way at the layer's face, thickness 0.05 mm (front: from the top up; back: from z = 0 down, `direction: "negative"`), joined into "PCB Copper"; each hole a `solid.cylinder` cut through board and copper at its true diameter; each body a `solid.box` from `min`/`max`/`height`, on top for `front`, hanging under z = 0 for `back`. Mount: the board centre is the outline bbox centre.

- [ ] **Step 1: Write the failing tests in `core/src/link.rs`**

```rust
#[test]
fn board_follows_a_non_rectangular_outline() {
    let mut ws = Workspace::new(false);
    ws.pcb_execute("board.outline.set", json!({"points": [{"x":0,"y":0},{"x":40,"y":0},{"x":40,"y":20},{"x":20,"y":20},{"x":20,"y":40},{"x":0,"y":40}]})).unwrap();
    push(&mut ws.cad, &ws.pcb).unwrap();
    let m = ws.cad_execute("inspect.measure", &json!({"bodies": ["PCB Board"]})).unwrap();
    // L shape: 1200 mm2 x 1.6 mm
    assert!((m["volume"].as_f64().unwrap() - 1920.0).abs() < 1.0, "{m}");
}

#[test]
fn holes_are_cut_at_their_true_diameter() { /* board with one 3.2 mm cutout and nothing else: PCB Board volume == (area - pi * 1.6^2) * 1.6 within 0.5 */ }

#[test]
fn back_side_parts_hang_under_the_board() { /* drone sample, footprint.flip on the first footprint, push: its body's max z <= 0 and the others' min z >= thickness */ }
```

Use the key `inspect.measure` actually returns for volume (see `apple/Shared/UI/MassPropertiesView.swift:42`), and the body bbox command the core already uses, or `cad.world_state()`. Keep `board_goes_to_3d_and_mounts_on_a_face`.

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-core link`
Expected: FAIL (box-shaped board, volume 1600 x 1.6).

- [ ] **Step 3: Add `copper_merged` to `link_geometry`**

Extend `link_geometry_for_send_to_3d` in `pcb/tests/flight_controller.rs`: `copper_merged["F.Cu"]` is non-empty and its total area is at most the sum of item areas.

- [ ] **Step 4: Rewrite `build` and `mount` in `core/src/link.rs`**

Delete the inspect-JSON structs (`Pad`, `Footprint`, `Track`, `Board`, `Part`) and their `rotated` helper (it had the Swift rotation bug); deserialize the geometry into `Geo { outline, thickness, holes, copper_merged, bodies }`.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p viaform-pcb && cargo test -p viaform-core`
Expected: PASS. Then the Mac self test (ECAD to MCAD block) passes unchanged.

- [ ] **Step 6: Update `pcb/PARITY.md`**

"Send to 3D" and "Mount on a Part" rows become Done with the test names.

- [ ] **Step 7: Commit**

```bash
git commit -m "Send to 3D builds the board from link.geometry: the real outline, merged copper, holes at their true size and part boxes on both sides; mount centres on the outline" -- pcb/src/engine.rs pcb/tests/flight_controller.rs core/src/link.rs pcb/PARITY.md
```

---

### Task 6: BOM reads the viaform-pcb project

**Files:**
- Modify: `bom/Cargo.toml` (add `viaform-pcb.workspace = true` to dependencies), `bom/src/import.rs:555-610`, `bom/src/lib.rs:170`, `bridge/src/bom.rs:75-78`
- Test: `bom/tests/bom.rs`

**Interfaces:**
- Consumes: `viaform_pcb::Project` (components `kind`, `value`, `reference`, `footprint`; `board.outline`).
- Produces:
  - `pub fn sync_pcb_project(bom: &mut Bom, project: &viaform_pcb::Project, today: &str) -> Result<Value, String>` replacing `sync_pcb`: one line per (kind, value, footprint name), references in natural order, `key_specs.footprint` from `Component.footprint`, one "pcb:board" line described `"{name} bare board, {w} x {h} mm"` from the outline bbox, notes "Fabricated from the ViaForm board; quote it with a board house".
  - `viaform_bom::call(.., "sync_pcb", {"project": <.vfpcb JSON>})`; the old `inspect` key is gone (run `grep -rn sync_pcb electron/src node/src` and pass `project` there too if used).
  - Bridge: `"sync_pcb" => p["project"] = serde_json::to_value(&pcb.session.project)`.

- [ ] **Step 1: Write the failing test in `bom/tests/bom.rs`**

```rust
#[test]
fn sync_pcb_reads_the_viaform_pcb_project() {
    let s = viaform_pcb::Session::sample();
    let mut bom = Bom::default();
    let r = viaform_bom::call(&mut bom, "sync_pcb", &json!({"project": s.project}), "2026-11-27").unwrap();
    let lines: Vec<_> = bom.lines.iter().filter(|l| l.origin == "pcb").collect();
    assert_eq!(lines[0].id, "pcb:board");
    assert!(lines[0].description.contains("Flight controller bare board"));
    let total: u32 = lines[1..].iter().map(|l| l.qty).sum();
    assert_eq!(total as usize, s.project.components.len());
    assert!(lines.iter().any(|l| l.key_specs.get("footprint").is_some()));
    assert_eq!(r["result"]["components"], json!(s.project.components.len()));
}
```

Adapt field paths (`bom.lines`, `r["result"]`) to the crate's real `Bom` and reply shapes.

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-bom sync_pcb`
Expected: FAIL ("inspect is required").

- [ ] **Step 3: Implement `sync_pcb_project` and wire `call` and the bridge**

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-bom && cargo test -p viaform-ffi`
Expected: PASS. Then the Mac self test (`BomSelfTest` runs in it) passes.

- [ ] **Step 5: Commit**

```bash
git commit -m "The bill of materials reads the viaform-pcb project: lines per kind, value and footprint, and the bare board sized from its outline" -- bom/Cargo.toml bom/src/import.rs bom/src/lib.rs bom/tests/bom.rs bridge/src/bom.rs Cargo.lock
```

---

### Task 7: Read-only migration of `board.pcbcraft`

**Files:**
- Create: `core/src/migrate.rs`
- Modify: `core/Cargo.toml` (`[features] default = ["pcbcraft-migration"]`, `pcbcraft-migration = ["dep:pcbcraft-engine", "dep:pcbcraft-io"]`, the two deps `optional = true`), `core/src/lib.rs` (one line `#[cfg(feature = "pcbcraft-migration")] pub mod migrate;` and one field `pub legacy_board: Option<Vec<u8>>` on `Workspace`), `core/src/project.rs` (open and save), `bom/src/project.rs` (`open` returns the board status), `bridge/src/bom.rs` (`open_project` reply), `apple/Shared/Flow/ProjectFiles.swift` (banner and warnings)
- Test: `core/src/migrate.rs` tests, `core/src/project.rs` tests, Swift `ProjectSelfTest`

**Interfaces:**
- Consumes: `pcbcraft_io::load`, `pcbcraft_engine::Session::inspect()` (the JSON shape the Swift app decoded before the swap: components, wires, nets, board width, height, cutouts, footprints, tracks), the viaform-pcb commands.
- Produces:
  - `pub struct Migrated { pub session: viaform_pcb::Session, pub warnings: Vec<String> }`
  - `pub fn board_from_pcbcraft(bytes: &[u8]) -> Result<Migrated, String>`: writes the bytes to a scratch file, loads them with `pcbcraft_io::load`, then replays through viaform-pcb commands in this order: `project.rename`, `component.add` (kind, position, reference, value, rotation; a kind not in `library::BUILTIN_KINDS` is skipped with the warning "Part {reference} ({kind}) was not migrated: place it again"), `wire.connect` (old ids mapped to new), `net.rename` for nets whose PCBCraft name is not the extracted default, `board.resize`, `board.cutout.add`, `board.sync`, `footprint.move` and `footprint.rotate` (matched by component), `track.add` (net matched by name). Undo history is cleared after the replay (`Session` gets `pub fn clear_history(&mut self)` in `pcb/src/engine.rs` if none exists).
  - `core::project::open` reply gains `"board": {"migrated": true, "warnings": [..]}` (from `board.pcbcraft`), `{"migrated": false}` (from `board.vfpcb`), or `{"error": msg}` (migration failed: empty board, `ws.legacy_board = Some(bytes)`).
  - `core::project::save` writes `board.pcbcraft` back with the same bytes whenever `ws.legacy_board` is `Some` and the board has no components, so a failed migration can be retried by reopening and the old file is never lost.
  - `pub fn open(ws: &mut Workspace, path: &Path) -> Result<(Option<Bom>, Value), String>` in `bom/src/project.rs` (the `Value` is the core reply's `board` object); bridge `open_project` replies `{"opened", "bom", "board"}`.
  - Swift: `ProjectFiles` shows `ErrorBanner` with "The board could not be migrated: {error}" and a "Try Again" action that reopens the same file; warnings show as one toast "Board migrated with {n} warnings" and are listed in the electronics message area.

- [ ] **Step 1: Write the failing tests**

In `core/src/migrate.rs`:

```rust
#[test]
fn a_pcbcraft_board_migrates_with_its_parts_nets_and_tracks() {
    let mut old = pcbcraft_engine::Session::sample().unwrap();
    // route one connection in PCBCraft so a track exists, then save to bytes with pcbcraft_io::save
    let bytes = save_to_bytes(&old);
    let m = board_from_pcbcraft(&bytes).unwrap();
    let before = old.inspect();
    let p = &m.session.project;
    assert_eq!(p.components.len(), before["project"]["components"].as_array().unwrap().len());
    // same references, same net names, same footprint positions (mm, 1e-6), same track count
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

#[test]
fn unmapped_parts_become_warnings() { /* a PCBCraft project with one custom library part: migrates the rest, one warning naming its reference */ }

#[test]
fn damaged_bytes_are_an_error_not_a_panic() { assert!(board_from_pcbcraft(b"not json").is_err()); }
```

In `core/src/project.rs` (replaces `version_one_is_refused_until_the_migration_lands`):

```rust
#[test]
fn a_version_one_project_opens_through_the_migration() { /* v1 zip with a PCBCraft sample board: open replies board.migrated == true, ws.pcb has the parts, saving writes version 2 with board.vfpcb */ }

#[test]
fn a_failed_migration_opens_without_board_and_keeps_the_bytes() {
    // v1 zip with board.pcbcraft = b"garbage"
    let r = open(&mut ws, &path).unwrap();
    assert!(r["board"]["error"].is_string());
    assert!(ws.pcb.project.components.is_empty());
    save(&mut ws, &again).unwrap();
    assert_eq!(read_entry(&again, "board.pcbcraft"), b"garbage");
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-core migrat`
Expected: FAIL to compile (`migrate` missing).

- [ ] **Step 3: Implement `core/src/migrate.rs` and the open and save paths**

Read PCBCraft only through `pcbcraft_io::load` and `Session::inspect()`; do not reach into its internal types beyond that.

- [ ] **Step 4: Wire `bom/src/project.rs`, `bridge/src/bom.rs` and `ProjectFiles.swift`**

Add to `apple/Shared/Flow/ProjectSelfTest.swift` a check that opening a `.viaform` written by the Rust test helper with a garbage `board.pcbcraft` sets the banner and keeps the design.

- [ ] **Step 5: Run everything**

Run: `cargo test --workspace --exclude viaform-node && cargo check -p viaform-node`, `cargo check -p viaform-core --no-default-features` (must build without PCBCraft), then both self tests.
Expected: PASS, no `FAIL` line.

- [ ] **Step 6: Update `pcb/PARITY.md`**

"Legacy board.pcbcraft migration on open" moves to Done; note that `--no-default-features` builds the core without PCBCraft, for the day Quentin confirms the projects listed in Task 0 are migrated.

- [ ] **Step 7: Commit**

```bash
git commit -m "Old projects open through a one-way migration of board.pcbcraft into viaform-pcb; a failed migration opens without a board, says why and keeps the original bytes" -- core/src/migrate.rs core/Cargo.toml core/src/lib.rs core/src/project.rs bom/src/project.rs bridge/src/bom.rs apple/Shared/Flow/ProjectFiles.swift apple/Shared/Flow/ProjectSelfTest.swift pcb/src/engine.rs pcb/PARITY.md Cargo.lock
```

---

### Task 8: Autoroute job on `core::flow::Worker` in the bridge

**Files:**
- Create: `bridge/src/pcb_route.rs`, `bridge/include/viaform_pcb.h`
- Modify: `bridge/src/pcb.rs` (`PcbSession` gains `pub(crate) route: Option<Arc<Mutex<RouteSlot>>>`), `bridge/src/lib.rs` (one line `mod pcb_route;`), `bridge/src/flow.rs` (one word: `pub(crate) flow: Flow` in `VfFlow`), `bridge/include/module.modulemap` (one line `header "viaform_pcb.h"`)
- Test: `bridge/src/pcb_route.rs` tests

**Interfaces:**
- Consumes: `viaform_pcb::engine::route_options`, `viaform_pcb::router::{plan, Plan}`, command `route.apply`, `viaform_core::flow::{Flow, Worker, Poll}`, `Flow::job_start`, `Flow::attach`.
- Produces (C ABI, declared in `bridge/include/viaform_pcb.h`):
  - `char *pcb_route_start(PcbSession *s, VfFlow *flow, const char *params_json)`: `params` as `route.auto`. Clones the project, records `base_revision = s.session.revision`, spawns a thread running `plan` with a tick that updates the slot and reads the cancel flag. When `flow` is non-null, starts job `job_start("electronics.board", "Routing", "Autoroute", now)` and attaches a `RouteWorker`; if the artifact does not exist, runs without a job. Replies `{"ok": {"job": id or null}}`; `{"error": "A route is already running", "code": "busy"}` when one runs.
  - `char *pcb_route_poll(const PcbSession *s)`: `{"state": "idle|running|done|cancelled|failed", "done": n, "total": n, "error"?: msg}`.
  - `void pcb_route_cancel(PcbSession *s)`: sets the cancel flag (the flow's `job_cancel` reaches the same flag through `Worker::cancel`).
  - `char *pcb_route_finish(PcbSession *s)`: when `done`, runs `route.apply {plan, base_revision}` on the session and clears the slot; replies the engine's `{"ok": {"result": report}}` or `{"error", "code"}` (`stale_plan` when the board changed); when `cancelled` or `failed`, clears the slot and replies `{"ok": {"result": null}}`.
  - `struct RouteWorker` implementing `Worker`: `poll()` reports `done`, `total`, label "Routing {done} of {total}", and `finished` `Ok(Some("Routed {routed} of {connections}"))` or `Err(msg)`; `cancel()` sets the flag.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn route_job_routes_the_sample_and_applies_once() {
    let s = pcb_session_new(true);
    start(s, std::ptr::null_mut(), "{}");
    wait_until(s, "done", 30.0);
    let r = finish(s);
    assert_eq!(r["ok"]["result"]["routed"], json!(23));
    assert!(checks(s)["airwires"].as_array().unwrap().is_empty());
    call(s, "undo", "{}");
    assert_eq!(checks(s)["airwires"].as_array().unwrap().len(), 23);
}

#[test]
fn route_job_cancel_leaves_the_board_unchanged() { /* start, cancel at once, wait for "cancelled", finish replies result null, inspect equals the one taken before start */ }

#[test]
fn finish_after_an_edit_is_refused_as_stale() { /* start, wait "done", footprint.move through pcb_execute, finish: code "stale_plan", no tracks added */ }

#[test]
fn route_job_reports_progress_through_the_flow() { /* VfFlow from vf_flow_new_sample (its graph has electronics.board), start with it, tick via vf_flow_tick until the job id is in "ended"; the job's last done == total; job_cancel on a second run sets state "cancelled" */ }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p viaform-ffi route_job`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `bridge/src/pcb_route.rs` and the header**

Every entry point inside `guard`, every returned string freed with `sc_string_free` (AGENTS.md convention).

- [ ] **Step 4: Run**

Run: `cargo test -p viaform-ffi && cargo test --workspace --exclude viaform-node`
Expected: PASS.

- [ ] **Step 5: Commit (registration lines first, then the module)**

```bash
git commit -m "Register the PCB route job module and header in the bridge" -- bridge/src/lib.rs bridge/include/module.modulemap bridge/src/flow.rs
git commit -m "Autoroute runs as a pipeline job off the main thread with progress and cancel, and lands through route.apply as one undo step" -- bridge/src/pcb_route.rs bridge/src/pcb.rs bridge/include/viaform_pcb.h
```

(Both commits back to back; if the first does not build alone, make it one commit with the hunk-only procedure for the shared files.)

---

### Task 9: Swift model: pad position fix, new board data, new commands, route job

**Files:**
- Modify: `apple/Shared/Engine/PCBEngine.swift` (data types, `padPosition`, route calls, undo names)
- Modify: `apple/Shared/Model/PCBModel.swift` (tools and actions)
- Modify: `apple/Shared/Model/SelfTest.swift` (PCB block)
- Modify: `apple/Shared/Flow/FlowService.swift` (`RustFlow` exposes `var rawHandle: OpaquePointer? { handle }`)

**Interfaces:**
- Consumes: Task 1 inspect fields, Task 8 C functions, `FlowModel`'s Rust handle (`RustFlow.handle`, expose it read-only as `var rawHandle: OpaquePointer?`).
- Produces:
  - `PCBFootprint` gains `side: String?`; `func padPosition(_ pad: PCBPad) -> PCBPoint` mirrors x when `side == "back"`, then turns by **minus** `rotation` (KiCad convention, `Pt::rotate_board`): `position + o.rotated(-rotation)`.
  - New decoded types (all optional fields so older replies still decode): `PCBVia {id, net, at, diameter, drill}`, `PCBZone {id, net, layer, outline, filled: [[[PCBPoint]]], clearance, thermal_gap, spoke_width, min_width}`, `PCBRules {clearance, min_track_width, track_width, via_diameter, via_drill, min_annular_ring, min_drill, hole_to_hole, edge_clearance, route_grid}`, `PCBNetClass {name, clearance, track_width}`; `PCBBoard` gains `outline: [PCBPoint]?`, `thickness: Double?`, `vias`, `zones`; `PCBNet` gains `class: String?`; `PCBProject` gains `rules: PCBRules?`, `net_classes: [PCBNetClass]?`.
  - `struct PCBRouteStatus: Decodable { var state: String; var done: Int; var total: Int; var error: String? }`
  - `PCBEngine`: `func routeStart(flow: OpaquePointer?, _ params: [String: Any]) throws -> Int?`, `func routePoll() -> PCBRouteStatus?`, `func routeCancel()`, `func routeFinish() throws -> Any`; `stepNames` gains "Set Board Outline", "Add Cutout", "Add Zone", "Fill Zones", "Autoroute", "Set Design Rules", "Set Net Class", "Define Net Class", "Set Value".
  - `PCBModel.Tool` gains `.outline`, `.cutout`, `.zone`; `var draft: [PCBPoint]`; `var zoneNet: Int?`; `var zoneSettings = PCBZoneSettings(clearance: 0.2, thermalGap: 0.5, spokeWidth: 0.5, minWidth: 0.25)`; `var cutoutRadius = 1.6`; `var routing: PCBRouteStatus?`.
  - `PCBModel` actions, each one engine command: `finishPolygon()` (`board.outline.set` or `zone.add` from `draft`), `addCutout(at:)` (`board.cutout.add`), `setRules(_ values: [String: Double])` (`rules.set`), `defineNetClass(name:clearance:trackWidth:)` (`netclass.set`), `setNetClass(net:className:)` (`net.set_class`), `setValue(component:value:)` (`component.set`), `fillZones()` (`zone.fill`), `autoroute(flow: OpaquePointer?, params: [String: Any])` (start, then a main-actor `Task` polls `routePoll` every 0.1 s, calls `routeFinish` on `done`, `refresh()`, message "Routed {routed} of {connections}" or the engine message), `cancelRoute()`, `exportFabrication(to dir: URL, outputs: Set<PCBOutput>)` with `enum PCBOutput: CaseIterable { case gerber, drill, placement, bom, kicad, odb }` running `export.gerber`, `export.drill`, `export.pnp`, `export.bom`, `file.export_kicad`, `export.odb`.
  - `routeAll()` is removed; its callers use `autoroute(flow:params:)`.

- [ ] **Step 1: Write the failing self test checks in `SelfTest.swift`**

```swift
// Pads follow the engine after a turn and a flip (PARITY known gap).
let fc = PCBModel(sample: true)
if let f = fc.project?.board.footprints.first {
    fc.run("footprint.rotate", ["id": f.id, "degrees": 90])
    fc.run("footprint.flip", ["id": f.id])
}
let ends = (fc.checks?.airwires ?? []).flatMap { [$0.from, $0.to] }
let pads = (fc.project?.board.footprints ?? []).flatMap { f in f.pads.map { f.padPosition($0) } }
pcbCheck(ends.allSatisfy { e in pads.contains { $0.distance(to: e) < 1e-6 } }, "pad positions match the engine after rotate and flip")

// Board shape, rules, classes, values and zones through the model.
fc.tool = .outline; fc.draft = [PCBPoint(x: 0, y: 0), PCBPoint(x: 40, y: 0), PCBPoint(x: 40, y: 30), PCBPoint(x: 0, y: 30)]; fc.finishPolygon()
pcbCheck(fc.project?.board.outline?.count == 4, "outline set from a drawn polygon")
fc.addCutout(at: PCBPoint(x: 5, y: 5))
pcbCheck(fc.project?.board.cutouts.count == 1, "cutout added")
fc.setRules(["clearance": 0.25])
pcbCheck(fc.project?.rules?.clearance == 0.25, "rules set")
fc.setRules(["route_grid": 0.001])
pcbCheck(fc.messageIsError && fc.project?.rules?.route_grid != 0.001, "bad rule refused with the engine message")
fc.defineNetClass(name: "Power", clearance: 0.3, trackWidth: 0.6)
pcbCheck(fc.project?.net_classes?.contains { $0.name == "Power" } == true, "net class defined")
// setNetClass on the first net, setValue on the first component, zone polygon on B.Cu with zoneNet: check each lands in project

// Autoroute job: routes everything, one undo removes it; a cancel changes nothing.
let job = PCBModel(sample: true)
job.autoroute(flow: nil, params: [:])
waitUntil(timeout: 30) { job.routing == nil }
pcbCheck(job.checks?.airwires.isEmpty == true, "autoroute job routes the sample")
job.undo()
pcbCheck((job.checks?.airwires.count ?? 0) > 0, "one undo removes the whole route")
// second run: autoroute then cancelRoute() at once; board tracks unchanged

// Fabrication outputs.
// exportFabrication to a temp folder with all outputs: folder holds *F_SilkS.gbr, *.drl, *-pos.csv, *.kicad_pcb, *.tgz
```

Replace the old `pcb.routeAll()` check with `pcb.autoroute(flow: nil, params: [:])` plus the wait. `waitUntil` spins the main run loop (`RunLoop.main.run(until:)` in 0.05 s steps) until the condition or the timeout.

- [ ] **Step 2: Build and run to verify failure**

Run: `scripts/build-bridge.sh && (cd apple && xcodegen generate)`, then the Mac build.
Expected: build FAILS (new members missing).

- [ ] **Step 3: Implement the model changes**

- [ ] **Step 4: Run both self tests**

Run: the Mac and iPad self test commands.
Expected: no `FAIL` line on either.

- [ ] **Step 5: Close the Swift gap in `pcb/PARITY.md`**

Remove the `PCBFootprint.padPosition` line from Known gaps; note the self test name.

- [ ] **Step 6: Commit**

```bash
git commit -m "Swift pads turn the KiCad way and mirror on the back; the model drives outline, cutouts, rules, net classes, values, zones, fabrication outputs and the autoroute job" -- apple/Shared/Engine/PCBEngine.swift apple/Shared/Model/PCBModel.swift apple/Shared/Model/SelfTest.swift apple/Shared/Flow/FlowService.swift pcb/PARITY.md
```

---

### Task 10: Mac electronics UI (Fusion Electronics and KiCad-like ribbon)

**Files:**
- Modify: `apple/Desk/DeskPCBView.swift` (PCB sheet panels, inspector value field, export menu)
- Create: `apple/Desk/DeskPCBDialogs.swift` (`DeskRulesDialog`, `DeskNetClassesDialog`, `DeskZoneDialog`, `DeskAutorouteDialog`)
- Modify: `apple/Shared/UI/PCBCanvas.swift` (drawing and polygon tools, shared with iPad)
- Modify: `apple/Shared/UI/PCBPanels.swift` (`toolHint` texts for the new tools)

**Interfaces:**
- Consumes: Task 9 `PCBModel` API and decoded types; `InlineError`, `ErrorBanner`, `VFSegmented`, `NumberField` and the Shapr-style controls already in `apple/Shared/UI/Components`; the project window's `flow` (passed in as `FlowModel?`, `nil` when the view is standalone).
- Produces:
  - PCB sheet ribbon panels, left to right: `BOARD` (Outline, Cutout, Update PCB from schematic), `ROUTE` (Route (X), Autoroute..., copper layer segmented control), `COPPER` (Zone, Refill Zones), `RULES` (Design Rules..., Net Classes...), then the existing `MODIFY`, `CHECK`, `3D`, and `OUTPUT` as a menu button (Gerber and Drill, Pick and Place, Bill of Materials, KiCad Board, ODB++ Archive, All Fabrication Files...). Each button runs one model action; disabled states carry a reason (`vfDisabled(_:reason:)`).
  - Dialogs: floating panels with typed fields in the current units, live values from `project.rules`, `project.net_classes`, `zoneSettings`; OK runs the command, the dialog stays open showing the engine message in `InlineError` when it is refused. `DeskAutorouteDialog`: layers (F.Cu, B.Cu), track width, vias, rip-up, Run; while running a progress bar from `model.routing` ("Routing 12 of 23") and a Stop button with `.keyboardShortcut(".", modifiers: .command)`. Inside the project window Cmd-. already reaches `flow.stopJob(stage:)` (`ProjectWindow.swift:572-579`); check it cancels the electronics job and do not edit `ProjectWindow.swift` unless it does not (then one line, shared file rules).
  - Inspector: for a selected component, a Value text field committing on Return through `setValue`, and its net class picker per net through `setNetClass`.
  - `PCBCanvas` draws the outline polygon (not the old rectangle), round cutouts, zone fills per layer with the layer colour at 35 % opacity, vias, silkscreen references on the board sheet, and the draft polygon with a rubber band to the cursor; clicks append to `draft` for `.outline` and `.zone`, a double click or Return closes it (`finishPolygon`), Esc clears `draft`; `.cutout` places on click with `cutoutRadius`.

- [ ] **Step 1: Write the failing self test checks**

Add to `SelfTest.swift` (Mac section): the canvas polygon flow drives the model: `canvasClick` helper (the code path `PCBCanvas` calls on click) with tool `.zone` on three points then `finishPolygon()` yields one zone; Esc path clears `draft` with no command run (`revision` unchanged).

- [ ] **Step 2: Build to verify failure**

Run: the Mac build.
Expected: FAIL (helper and drawing paths missing).

- [ ] **Step 3: Implement the ribbon, dialogs, inspector field and canvas drawing**

Follow the existing `panel` and `big` helpers in `DeskPCBView.swift`; SF Symbols only, ViaForm names (AGENTS.md: never copy another product's icons).

- [ ] **Step 4: Run the Mac self test**

Expected: no `FAIL` line.

- [ ] **Step 5: Check by hand on the Mac**

Launch `build/dd/Build/Products/Debug/ViaForm.app`, open the drone sample, and verify: outline drawn and shown; cutout placed; Design Rules refuses a 0.001 mm grid with the engine message; net class applied; zone drawn on B.Cu and filled with thermal spokes; Autoroute shows progress and Cmd-. stops it with the board unchanged; Export All writes a folder with Gerber, drill, placement, BOM, KiCad and ODB++. Note anything off in the commit message or fix it first.

- [ ] **Step 6: Commit**

```bash
git commit -m "Mac electronics ribbon gains board outline, cutouts, zones, design rules, net classes, part values, autoroute with progress and Cmd-period, and fabrication exports" -- apple/Desk/DeskPCBView.swift apple/Desk/DeskPCBDialogs.swift apple/Shared/UI/PCBCanvas.swift apple/Shared/UI/PCBPanels.swift apple/Shared/Model/SelfTest.swift
```

---

### Task 11: iPad electronics UI (Shapr3D grammar)

**Files:**
- Modify: `apple/Touch/TouchPCBView.swift`
- Create: `apple/Touch/TouchPCBTools.swift` (tool column items, option rows, cards)

**Interfaces:**
- Consumes: Task 9 model API, Task 10 `PCBCanvas` tools (shared), `TouchToolColumn` / `TouchColumnItem`, `TouchValueChip`, `TouchValueKeypad`, `TouchToolModePill` (Shapr3D chrome already in `apple/Touch`), the project's `FlowModel` handle.
- Produces:
  - Tool column on the board sheet, groups in this order: Board (Outline, Cutout, Update Board), Route (Route, Autoroute), Copper (Zone, Refill Zones), Rules (Design Rules, Net Classes), Output (Fabrication Files).
  - Option row at the bottom while a tool is active, as Shapr3D: Outline and Zone show point count, Done, Cancel (and for Zone: net picker, layer, clearance, thermal gap, spoke width as `TouchValueChip`s opening `TouchValueKeypad`); Cutout shows the radius chip; Route shows layer and width.
  - Parameter cards (sheets) for Design Rules and Net Classes with the same fields and `InlineError` as the Mac dialogs; a part card with Value and net class when a part is tapped with Select.
  - Autoroute card: layers, width, vias, rip-up, Run; while running, a progress card "Routing 12 of 23" with Cancel, which also takes Cmd-. from a hardware keyboard (`.keyboardShortcut(".", modifiers: .command)`).
  - Fabrication Files: the model exports to a temporary folder, then `.fileExporter` with that folder as a `FileWrapper` directory.
  - iPhone: the same tools in the compact bottom strip the iPhone chrome already uses.

- [ ] **Step 1: Write the failing self test checks**

In `apple/Touch/TouchChromeSelfTest.swift` (or the PCB block of `SelfTest.swift` under `#if os(iOS)`): the board tool column lists the five groups in order; selecting Zone shows the option row with the thermal gap chip; the autoroute card's Cancel calls `cancelRoute()` (state `cancelled`, board unchanged).

- [ ] **Step 2: Build to verify failure**

Run: build scheme `ViaForm-iOS` for an iPad simulator.
Expected: FAIL.

- [ ] **Step 3: Implement the column, option rows, cards and export**

- [ ] **Step 4: Run the iPad self test, then the Mac self test**

Expected: no `FAIL` line on either.

- [ ] **Step 5: Check by hand on the iPad simulator**

Same list as Task 10 Step 5, by touch and Pencil (simulator pointer), plus Cmd-. with the simulator's hardware keyboard.

- [ ] **Step 6: Commit**

```bash
git commit -m "iPad electronics tools follow Shapr3D: tool column, option rows and cards for outline, cutouts, zones, rules, net classes, values, autoroute with Cancel, and fabrication files" -- apple/Touch/TouchPCBView.swift apple/Touch/TouchPCBTools.swift apple/Touch/TouchChromeSelfTest.swift apple/Shared/Model/SelfTest.swift
```

---

### Task 12: External parity gates (gerbv, tracespace, KiCad 10, ODB++ viewer)

**Files:**
- Create: `pcb/examples/drone_fab.rs` (writes the routed drone's Gerber, drill, KiCad board and ODB++ archive into a folder given as the first argument), `pcb/scripts/parity-gates.sh`
- Modify: `pcb/PARITY.md`, and `pcb/src/fab.rs`, `pcb/src/kicad.rs`, `pcb/src/odb.rs` only for defects the gates find (each fix with a regression test in `pcb/tests/`)

**Interfaces:**
- Consumes: `fab::gerbers`, `fab::drills`, `kicad::export_pcb`, `odb::odb_archive`.
- Produces: `pcb/scripts/parity-gates.sh <out-dir>` exiting non-zero on the first failing gate, printing one `PASS` or `FAIL` line per gate.

- [ ] **Step 1: Ask Quentin, then install the viewers locally**

Ask before installing. Then: `brew install gerbv`, `brew install --cask kicad` (KiCad 10; `kicad-cli version` must print 10.x), `npm install -g @tracespace/cli` (record the version). For ODB++: Siemens' free ODB++ Viewer if it runs here, otherwise ask Quentin which machine or free viewer to use (it may be Windows only). Nothing is uploaded; all files stay on this Mac.

- [ ] **Step 2: Write the gate script**

Gates, in order, each on the folder from `cargo run -p viaform-pcb --release --example drone_fab -- <out-dir>`:
1. gerbv: `gerbv --export=png --output=<out>/gerbv.png <out>/*.gbr <out>/*.drl` exits 0 and its stderr has no line matching `error|unknown|invalid` (case-insensitive).
2. tracespace: `tracespace --out=<out>/tracespace <out>/*.gbr <out>/*.drl` exits 0, and every input layer has an SVG.
3. KiCad 10: `kicad-cli pcb drc --format json --output <out>/drc.json <out>/*.kicad_pcb` exits 0 and the JSON parses (this proves KiCad 10 opened the file); record the violation count.
4. ODB++: printed as a manual gate ("open <out>/*.tgz in the ODB++ viewer, check layers, outline and components").

- [ ] **Step 3: Run the gates**

Run: `pcb/scripts/parity-gates.sh /tmp/a1-gates`
Expected: gates 1 to 3 PASS. For each FAIL: write a failing test in `pcb/tests/` that reproduces the reader's complaint structurally, fix, rerun.

- [ ] **Step 4: Open the files by hand**

Open the `.kicad_pcb` in the KiCad 10 GUI (board, zones refilled, outline, silk), the Gerbers in gerbv's GUI, and the ODB++ archive in the viewer. Note what each shows.

- [ ] **Step 5: Update `pcb/PARITY.md`**

Gerber, Excellon, KiCad (now KiCad 10) and ODB++ rows: Done or Open, with tool name, version, date and the script; zones exported without fill stays a note if KiCad refills them.

- [ ] **Step 6: Commit**

```bash
git commit -m "Parity gates: the drone board's Gerber and drill files open in gerbv and tracespace, the KiCad board in KiCad 10, and the ODB++ archive in a viewer" -- pcb/examples/drone_fab.rs pcb/scripts/parity-gates.sh pcb/PARITY.md
```

(Add any `pcb/src` and `pcb/tests` files fixed in Step 3 to the path list.)

---

## Self-review notes

- Spec coverage, A1 items: 1 bridge swap (Task 4), 2 link on `link.geometry` and mount (Task 5), 3 BOM (Task 6), 4 format bump, `board.vfpcb` and migration (Tasks 4 and 7), 5 `padPosition` (Task 9), 6 UI for outline, cutouts, rules, net classes, values, zones, `route.auto` on the Worker with progress and cancel (Tasks 1, 8, 9, 10, 11), 7 fabrication with silkscreen (Tasks 2, 9, 10, 11), 8 ODB++ with licence stop (Task 3), 9 external gates (Task 12). Section 5 errors: atomic commands and `InlineError` (Global Constraints, Tasks 10 and 11), failed migration banner (Task 7). Section 6 tests: per task. Section 8 risks: ODB++ licence (Task 3 Step 1), legacy list (Task 0), shared files (Global Constraints).
- Out of A1 (spec "Hors lot"): 4 layer routing, push and shove, differential pairs, length tuning, hierarchical sheets. Removing PCBCraft from the binary waits for Quentin (Task 7 feature flag).
- Electron: `viaform-node` keeps compiling on the new core (Task 4 Step 6); the Electron UI and its end-to-end tests are not in this plan.
