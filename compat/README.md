# viaform-compat

Versions and compatibility graph for ViaForm projects. The crate holds the item model, the
interface contracts, the canonical fingerprints, the typed comparators, the firmware reader and
the graph queries. It reads and writes plain files and a `viaform-history` store; it knows
nothing about CAD or boards. The extractors that need the design, the assembly or the board live
in `viaform-core` (`core/src/compat/`, `core/src/asm/compat.rs`) and `viaform-pcb`
(`pcb/src/compat.rs`).

Licence: MIT OR Apache-2.0. Dependencies: `serde`, `serde_json`, `sha2`, `viaform-history`.

User guide: [docs/guides/versions-and-compatibility.md](../docs/guides/versions-and-compatibility.md).
Design: [docs/specs/2026-11-27-versions-compat-design.md](../docs/specs/2026-11-27-versions-compat-design.md).

## Model

- **Item**: one printed or bought part, never one feature. Fields: `id`, `kind` (`part`,
  `board`, `firmware`, `assembly`, `cable`, `bought`), `name`, `sources` (what it is made from:
  `body:<Body Name>`, `component:<id>`, `lib:feetech/STS3215`), `uses` (which provider
  interfaces a firmware item relies on), `origin`, `accepted` (requirement name to the contract
  sha the user accepted) and `manual` (interfaces written by hand).
- **Item id**: lowercase ASCII letters, digits, `.`, `-`, `_`; first character a letter or digit;
  at most 80 characters. Discovered ids are slugs of the name (`arm-block`, `arm-block-2`,
  `part` when nothing is left), stable for the same input order. `<item-id>/<label>` always
  passes `viaform_history::check_ref_name`.
- **Interface**: `{item, name, role, contract, from, want, origin}`. `role` is `provides` or
  `requires`; `contract` is a contract sha; `from` names the provider item of a requirement;
  `want` is the provider interface it wants when that differs from its own name; `origin` is
  `extracted`, `accepted` or `manual`.
- **Item state**: what an extractor found in one item at one save: `source_hash`, the
  interfaces, an `error` when the extractor failed, and the `extractor` id (`part/1`,
  `board/1`, `assembly/1`, `firmware/1`, `cable/1`, `bought/1`).
- **Version**: one distinct source hash of an item. Its ref is `<item-id>@<first 12 hex of the
  source hash>`. A commit that does not change an item's source hash does not make a new
  version of it.
- **Evidence**: `{check, inputs, result, numbers, tool, date}`. `inputs` are version refs,
  sorted. Evidence is content addressed and only ever added.

## Entry layout

The compat entries are entries of the `.viaform` zip and of every history commit. `FORMAT_VERSION`
of `.viaform` stays 2 (the entries are additive) and the history format stays `viaform.history/1`.

```
items/<item-id>.json              the item (id, kind, name, sources, uses, accepted, manual)
compat/interfaces/<item-id>.json  the item's extraction at that save (source hash, interfaces, error)
compat/contracts/<sha>.json       content addressed contracts
compat/evidence/<sha>.json        content addressed check results
firmware/<item-id>/<path>         imported firmware source (*.rs and *.toml)
cables/<item-id>.json             a cable's ends (item, connector, pin to net)
```

`items/`, `compat/interfaces/`, `firmware/` and `cables/` are owned: the compat stage rewrites
them in full, so a save passes them to `finish_save` in `drop` only when the stage ran. A save
that did not run the stage (older ViaForm, a failed stage, a plain design) carries them through
untouched. Contracts and evidence are never dropped. The graph itself is derived, never stored;
`Timeline` caches the per-commit reading in `<Name>.viaform-data/compat-cache/<commit>.json`; `where_used` and `latest_good` read each commit's entries through `compat-cache/views/<commit>.json` (`load_view_entries`, same answers without it)
(a cache that cannot be written only costs time).

`Entries` (`entries.rs`) is the typed view of these paths: `from_files`, `write_files`,
`add_evidence`.

## Contracts and canonical rules

A contract is a tagged enum (`type` in snake_case). Lengths are mm, angles are degrees.

| `type` | Fields |
|---|---|
| `hole_pattern` | `holes` (`at`, `d_mm`), `tol_mm` |
| `shaft_bore` | `at`, `axis`, `d_mm`, `fit`, `tol_mm` |
| `envelope` | `min`, `max`, `clearance_mm` |
| `board_outline` | `polygon`, `thickness_mm`, `tol_mm` |
| `connector` | `reference`, `footprint`, `at`, `rot_deg`, `pins` (pin to net), `tol_mm` |
| `pinout` | `part`, `pins` (pin to net or function) |
| `protocol` | `name`, `version`, `max_payload`, `accepts` (`[lo, hi]`), `payload_needed` |
| `count` | `what`, `n`, `at_least` |

Canonical JSON (`canon.rs`): keys sorted, no whitespace, integers as integers, lengths rounded to
1 um (3 decimals), every key ending in `_deg` rounded to 0.01 degree (2 decimals), `-0` written
`0`. The fingerprint is the SHA-256 hex (64 characters) of the canonical bytes. So a hole that
moves by 0.4 um keeps its sha and one that moves by 1 um does not. `Evidence::sha` sorts the
inputs first, so input order never changes it.

## Matching rules

`compare(sides, provided, required)` returns `Compatible`, `Incompatible(reason)` or
`Unknown(reason)`. An equal sha is compatible at once. Contracts of different types are
incompatible ("mount: part expects a hole_pattern, board gives a count"). Same type, different
sha, then a typed comparator decides. Tolerances come from the required contract; when it gives
none the default applies.

| Contract | Rule | Default tolerance |
|---|---|---|
| `hole_pattern` | same hole count; each required hole has a nearest unused provided hole within `tol_mm` in position and in diameter | 0.1 mm |
| `board_outline` | thickness within tol; every vertex of each outline within tol of the other's edges | 0.1 mm |
| `shaft_bore` | axes within 0.5 degrees (direction sign ignored); origin within tol; diameter within tol when both give one; fit equal when both give one | 0.05 mm |
| `connector` | footprint equal; position compared only when `tol_mm` is set; then the pinout rule | position not compared |
| `pinout` | every pin the requirer lists exists on the provider with the same net; extra provider pins are ignored | exact |
| `envelope` | provided box inside the required box shrunk by `clearance_mm` in total per axis (half on each side) | 0 mm |
| `protocol` | same name; provided `version` inside `accepts` (else equal to the required version); provided `max_payload` at least `payload_needed` | exact version |
| `count` | with `at_least`, `n` at least that; without, `n` equal | exact |

Reasons name the interface, the pin or hole, and both sides in plain words, for example
`J1 pin 4: board has GND, firmware expects TX`. The pinout comparator reports the first broken
pin in key order, so one edge carries one reason.

`match_required(req, requirer_kind, provider, provider_label, lookup)` checks one requirement
against the item it points at. A missing provider item or interface is incompatible ("cap v5 has
no slot.driver"); a contract sha with no file is `Unknown`; an extractor error is `Unknown`
with the error.

## Edge states

`edges_of(view)` makes one `Edge` per requirement of every item in a `View` (one commit, or the
working copy, plus every evidence record known project wide). The newest evidence whose inputs
hold both version refs counts (by date; a failure wins a tie).

| State | Meaning |
|---|---|
| `verified` | the contracts match, or no comparator could decide, and a passing evidence exists whose inputs include both versions and no later one failed |
| `compatible` | the contracts match and no evidence covers both versions |
| `broken` | the contracts do not match, a required item or interface is missing, or the latest evidence for these versions failed |
| `unknown` | no comparator or the extractor failed, and no evidence covers both versions |

An unknown verdict with a passing evidence is `verified`, and with a failing latest evidence
`broken`: evidence settles what the comparator could not. Changing either item changes its
source hash, so evidence recorded for the old versions stops covering the pair and the edge
drops back to `compatible`, `broken` or `unknown`.

A broken edge also says why (`cause`): `contract` (the contracts differ), `evidence` (the latest
check of these versions failed) or `missing` (the provider or its interface is gone). It is
`acceptable` when `compat.accept` fixes it: the cause is `contract`, the requirement is the
contract a part or an assembly accepted, and the provider still offers what it wants. A firmware's
pins come from its source, a cable's from its ends and a part to part joint is measured on both
parts, so Accept changes none of those.

## Extractors

| Item kind | Provides | Requires | Where |
|---|---|---|---|
| `board` | `outline`, `holes`, `connector.<ref>` per `J`, `P` or `CN` reference, `pinout.<ref>` per `U` part with at least 8 pins | none | `pcb/src/compat.rs` |
| `part` | `envelope`, `joint.<name>` for joints it sits on side a of | `joint.<name>` from the owner of side a (tol 0.05 mm); `outline` and `holes` of a board it is jointed to | `core/src/asm/compat.rs` |
| `assembly` | `count.joints` | `envelope.<component id>` of every component, from the item that owns it | `core/src/asm/compat.rs` |
| `firmware` | `protocol.<name>` (version, max payload), `count.units` | `pinout.<ref>` of each board in `uses`, limited to the pins the source drives | `compat/src/fw.rs` |
| `cable` | `end.<i>` pinout per end | `connector.<name>` of the item each end plugs into | `compat/src/manual.rs` |
| `bought` | nothing extracted | nothing | `manual` interfaces only |

The firmware reader is a token scan, with no regex and no new dependency. It reads `VERSION`,
`MAX_PAYLOAD`, `N_UNITS`, `FW_VERSION` and `GPIO<n>` bindings from `*.rs` and `*.toml` files.
When one folder holds several binaries, they are read together and the first file in path order
wins where two bind the same pin; the extractor string says so (`firmware/1; 2 binaries share one pin map, first file wins: ...`).

A requirement a part or assembly extracts for a board starts empty ("expects 0 holes") until the
user accepts it: Accept copies the contract the provider offers now into the requirer's
`accepted` map, and later extractions use it. Firmware pins come from the source and cable pins
from `cables/<id>.json`, so accepting does not apply to them.

An extractor that fails (corrupt source, missing design) gives the item a state with an `error`
and no interfaces. Its edges are `unknown` with the error; nothing else is blocked. A renamed
interface reads as removed plus added.

## Graph and queries

`graph::timeline(store, rev, cache)` walks the history oldest first and lists every item's
versions: `number` (order of first appearance, from 1), `label` (the tag, else `V<number>`),
first commit, every commit holding the version, tags and date. `tag_version` creates the tag
`<item-id>/<label>` at the version's first commit (HEAD's version without `vref`).
Two branches give two graphs: queries work on the current branch.

`query.rs`: `items`, `where_used`, `impact`, `config`, `latest_good`, `graph`.

## Engine ops

`core/src/compat/mod.rs` answers these through the `vf_compat_*` bridge calls (`bridge/src/compat.rs`: `vf_compat_new`, `vf_compat_call`, `vf_compat_free`).
Every op takes JSON and answers JSON; paths are absolute.

| Op | Params | Answers |
|---|---|---|
| `compat.items` | `history`, `project?` | every item the project holds now (the working copy's, else HEAD's; a removed item is not listed) with its current version, label, `dirty`, `worst` edge state, `broken_requirements` (the ones Accept can fix) and versions; with `project`, extracts the working copy first |
| `compat.discover` | `project` | the items the project holds that are not known yet |
| `compat.item.add` | `item` | queues an item (an edit that leaves `accepted` empty keeps the earlier acceptances) |
| `compat.item.remove` | `id` | queues a removal and drops its pending firmware and cable files |
| `compat.firmware.import` | `item`, `folder` | queues the folder's `*.rs` and `*.toml` files (not `target/`, `.git/`, hidden folders or symlinks; at most 2 MB, else "firmware folder too large (N MB, at most 2 MB): pick the crate folder"); replaces the item's earlier import in full |
| `compat.cable.from_connector` | `id`, `name`, `board`, `connector`, `project` | a cable item with one end on the board's connector and one end open |
| `compat.accept` | `item`, `use` | accepts what a requirement points at now; refuses an edge broken by a failed check, a missing provider or a requirement measured on the item itself, with what to do instead |
| `compat.uses` | `item` | `{uses, choices}`: the board pinouts the item uses, and every board pinout it could use |
| `compat.broken` | `history` | the requirements Accept can fix per item, from the last extraction (what `broken_requirements` of `compat.items` holds, without extracting) |
| `compat.history.adopt` | `from`, `to`, `replace?` | Save As: copies the source project's history to the destination when it has none; with one, `replace` false keeps it and true moves it aside (`backup`) and copies; `{copied, backup}` |
| `compat.history.settle` | `to`, `copied`, `backup?`, `ok` | closes `adopt`: `ok` deletes the backup; otherwise removes the copy and puts the backup back |
| `compat.uses.set` | `item`, `uses` | queues the item with `uses` (`[{item, interface}]`) replaced; refuses an item that is not firmware, a used item that is not a board, and an interface the board does not provide |
| `compat.impact` | `project`, `history` | `{breaks}`: edges broken in the working copy that were not broken at HEAD, with reasons |
| `compat.stage` | `staging`, `history`, `source?` | extracts from the staging zip's compat entries, else `source`'s (the project the save came from), then the pending edits; writes the owned entries and the contracts they reference into the staging zip, answers `{breaks, states}`; refuses when an item of the source would be lost. The state binds to `source`; with no `source`, a state bound to another project starts from nothing. The pending items keep what the stage accepted, with its contracts, so a cancelled save loses no accept |
| `compat.saved` | `project`, `staged` | the save reached `project`: with `staged`, the pending edits are in it and go (evidence added after the stage waits for the next save); without, they wait for the next save |
| `compat.reset` | | forgets everything (the window opened another project) |
| `compat.record` | `project`, `history`, `message`, `author?` | one history commit of the saved zip; none when it equals HEAD |
| `compat.tag` | `history`, `item`, `label`, `vref?` | the tag `<item>/<label>` |
| `compat.where_used` | `history`, `item`, `vref` | `{used_by, configurations}` |
| `compat.config` | `history`, `root` | `{root, whole, interfaces}`: whole when every requirement reached from `root` is verified or compatible |
| `compat.latest_good` | `history`, `root` | newest commit where every edge of the configuration is verified, with its versions; null when none |
| `compat.graph` | `history`, `root`, `depth?` (2) | `{nodes, edges}` within `depth` steps, both ways |
| `compat.timeline` | `history`, `item` | the item's versions with their commit message, tags and checks |
| `compat.evidence.add` | `evidence`, `project?`, `versions?` | queues evidence: `{check, items | components, result | checks, numbers?}`; a `checks` reply from `pcb.checks` gives the result and numbers. With `project`, the versions are those the check ran on: a fresh extraction with the open design (`versions: "live"`, the default) or the versions the saved file records (`"file"`). An entry with a component no item stands for is skipped; the reply lists their indices in `skipped`. Send a check's whole list in one call: one extraction |
| `compat.verify` | `project`, `history` | runs assembly interference with adjacent pairs, queues one `asm.interference` evidence per joint pair, answers the edges |

Every Save of a project goes `compat.stage`, `finish_save` (with `drop` naming the owned
folders only when the stage ran), `compat.saved`, then `compat.record`. The state belongs to one
project file: every extraction starts from that file's own compat entries plus the pending edits,
and a call that names another project starts from nothing. The history lives in
`<Name>.viaform-data/history/`; Save As copies it to the new data folder once and leaves the
old one alone. A save identical to HEAD commits nothing.

## CLI

`viaform-compat evidence` records a check that ran outside ViaForm:

```
viaform-compat evidence --project <p.viaform> --history <dir> --check <id> \
    --items <a,b> --result pass|fail [--number k=v]...
```

It adds one evidence record on the current versions of the named items, commits the project and
prints the commit id (`unchanged` when nothing changed). A problem prints the reason on stderr
and exits 2. `scripts/fw-evidence.sh <project.viaform> <firmware item> <board item>` runs the
tests of the crate the firmware item was imported from and records the outcome as the check
`fw.test` with `tests=<count>`. It refuses with "firmware changed since import: re-import first"
when the crate differs from the project's imported copy, before or after the run, and when the
crate reaches outside its folder (a `path` dependency elsewhere, `workspace = true`). A failing run
is recorded too, and the script exits with the test run's status.

## Tests

```
cargo test --release -p viaform-compat
cargo test --release -p viaform-pcb --test compat
cargo test --release -p viaform-core compat
cargo test --release -p viaform-core --test compat_handkit --test compat_evidence
```

Fixtures are snapshots of HandKit sources (`compat/tests/fixtures/fw`, `pcb/tests/fixtures/compat`,
`core/tests/fixtures/compat`), so the tests do not depend on files that other sessions edit.
The apps run `--compat-selftest` (see the README).
