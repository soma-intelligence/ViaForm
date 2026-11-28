# Versions, files and compatibility graph

Date: 2026-11-27. Status: draft for owner review. Card: to create on approval.

## 1. Goal

Parts, boards, firmware and assemblies change fast (HandKit went through R1 to R5 and from 11 to
12 actuator units in weeks). The owner wants:

1. a file manager that shows every item of a product, its versions and where each version is used;
2. a version manager on top of it;
3. a compatibility graph: which version of each item works with which version of the others,
   and what breaks when one item changes.

Scope chosen (owner answer "A", 2026-11-27): compatibility between items of the same product
(part with part, board with enclosure, firmware with board, assembly with its parts). File
format compatibility with app versions is already handled by format versions and refusals
(`viaform.history/1`, `.viaform` format 2 refusing v1) and stays out of scope.

Constraint: minimal system. No server, no PLM workflow, no manual bookkeeping that drifts.

## 2. Approach

Interfaces and contracts on top of the existing `history` crate.

- Every item version declares the **interfaces it provides** and the **interfaces it requires**.
  These are computed by ViaForm from the item itself, never typed by hand (manual entries are
  possible but marked as such).
- An interface has a **contract**: a small canonical JSON (dimensions, pin list, protocol
  version, tolerances) and its SHA-256 fingerprint.
- Two item versions are **compatible** on an interface when the provided contract satisfies the
  required one (exact fingerprint match, or a rule-based match within tolerance, see 4.3).
- A compatibility edge is **verified** when a real check ran on that pair and passed (assembly
  interference, DRC on a board in its enclosure envelope, firmware tests against a board pinout,
  FEA on the assembled load case). The check result is the **evidence**.

Rejected: plain git plus a hand-kept `compat.json` (drifts within days at the current pace); a
server PLM with releases, change orders and approvals (too heavy for a personal tool).

## 3. Data model

Stored in the project history (`history` crate objects), so it versions, branches, diffs and
syncs with everything else. New files inside the project tree:

```
items/<item-id>.json        one per item: id, kind, name, source paths in the project
compat/contracts/<sha>.json content-addressed contracts
compat/evidence/<sha>.json  content-addressed check results
```

Derived, never stored: the graph itself, rebuilt from commits.

- **Item**: `id` (stable, e.g. `handkit.hk-md`), `kind` (`part`, `board`, `firmware`,
  `assembly`, `cable`, `bought`), `name`, `sources` (paths inside the project: a body set of the
  design, a board file, a firmware crate, an assembly).
- **Item version**: an item at a commit. Label = the nearest tag on that item (`hk-md/rev-c`) or
  the short commit id. A version exists only when the item's source content changed (its source
  hash), so committing an unrelated file does not create a new version of every item.
- **Interface**: `{ item, name, role: provides | requires, contract_sha }`. Names are stable per
  item (`J1`, `outline`, `mount`, `slot.driver`, `protocol`).
- **Contract**: canonical JSON with a `type` and typed fields (4.2). Canonical = sorted keys,
  fixed float precision (1 um for lengths, 0.01 degree for angles).
- **Evidence**: `{ check, inputs: [item versions], result: pass | fail, numbers, tool version,
  date }`. Example: `{check: "asm.interference", inputs: ["hk-md@a1b2", "elbow-cap@c3d4"],
  result: "pass", numbers: {max_overlap_mm: 0.0}}`.

## 4. Where interfaces come from

### 4.1 Extractors (automatic)

| Domain | Provides | Requires |
|---|---|---|
| CAD part | named mating faces and holes from joints (`joint.inspect`): position, axis, diameter, fit class; outline envelope | the same, on the mating side |
| Assembly | its joint list | each component's interfaces used by a joint |
| PCB (viaform-pcb) | board outline, thickness, mounting holes, connector positions and pinouts (net names per pin), component height envelope | none, or an enclosure slot if the board declares one |
| Enclosure part | slot / envelope for a board, connector cutouts | board outline, holes, connector positions |
| Firmware | protocol version, pin map it drives, unit count | board pinout (pin to net), MCU part |
| Cable / harness | connector pinouts at both ends | the two mating pinouts |

Extractors run on commit (and on demand in the UI). Each is a pure function from the item's
source content to contracts, in Rust, in the crate of its domain (`core::asm`, `pcb`, a small
firmware reader). They are deterministic: same source, same contract fingerprint.

### 4.2 Contract types (v1)

`hole_pattern`, `shaft_bore` (diameter, fit class, axis), `envelope` (box or extruded outline,
clearance), `board_outline` (polygon, thickness), `connector` (position, orientation, footprint
id, pin to net map), `pinout` (pin to function), `protocol` (name, version, frame limits such as
max payload), `count` (e.g. actuator units).

### 4.3 Matching rules

- Exact fingerprint: compatible.
- Same type, different fingerprint: a typed comparator decides, within tolerances stored in the
  required contract (hole pattern within 0.1 mm, envelope fits with clearance >= stated,
  pinout equal on the pins the requirer uses, protocol version within the declared range,
  payload limit >= what the sender emits). The comparator returns `compatible`, `incompatible`
  with a reason ("J1 pin 4: board has GND, firmware expects TX"), or `unknown` (no comparator).
- Missing interface on the provider: `incompatible` ("cap v5 has no slot.driver").

### 4.4 Evidence (automatic)

Existing checks write evidence when they run on a set of item versions: assembly interference
and ROM (core::asm), DRC/ERC (pcb), firmware tests (cargo test of fw crates), FEA (report /
viaform-fea), Make checks. Edge state:

- `verified`: compatible and a passing evidence exists for exactly these versions;
- `compatible`: contracts match, no evidence yet;
- `broken`: contracts do not match, or the latest evidence for these versions failed;
- `unknown`: no comparator and no evidence.

## 5. Graph and queries

Nodes: item versions. Edges: one per (requirer version, provider version, interface), with state
and reason. Queries the engine answers (new `compat.*` engine commands, same JSON op style as
`history.*`):

- `compat.items`: items, current version, versions list.
- `compat.where_used {item, version}`: assemblies and configurations that use it.
- `compat.impact {item}`: for the working copy, which edges would turn `broken` if committed
  now, with reasons. Shown before saving.
- `compat.config {root, versions}`: is this configuration (e.g. "HandKit R5 as built") whole?
  Lists every required interface and its state.
- `compat.latest_good {root}`: newest set of versions where every edge is `verified`.
- `compat.graph {root, depth}`: nodes and edges for drawing.

## 6. User interface

Mac (Fusion-identical): a **Data Panel** on the left like Fusion's, listing items with version
badges and state dots; an item opens its **version timeline** (Fusion's version history look)
and a **Compatibility** tab: the graph centred on that item, edges coloured by state, a side list
of reasons. Saving shows a sheet when `compat.impact` is not empty ("3 links would break:
elbow-cap v4 slot.driver ...") with Save anyway / Cancel.

iPad and iPhone (Shapr3D-identical): the project library grid with version badges; an item opens
a sheet with its timeline and a compact compatibility list (graph view on iPad only).

The existing Pro window Versions screen stays as the raw history view; the new panel reads the
same history.

## 7. Errors and edge cases

- An extractor fails on a source (corrupt file): the item version gets no contracts and the edge
  state is `unknown` with the extractor error; nothing else is blocked.
- Renamed interface between versions: treated as removed plus added; the impact view shows it.
- Item deleted: its versions stay in history; current configurations that require it show broken.
- Large histories: contracts and evidence are content-addressed and deduplicated; the graph is
  rebuilt incrementally per commit and cached in the project data folder.
- Two branches: the graph is per branch; `latest_good` works on the current branch.

## 8. Testing

- Rust unit tests per extractor on fixtures (HandKit HK-MD board, elbow cap, fw-core): same
  source gives same fingerprint; a 0.2 mm hole move changes it; the comparator accepts 0.05 mm.
- Integration test on HandKit history: change the HK-MD connector pin map, `compat.impact` names
  the firmware and cable edges with the pin reason.
- Evidence test: run assembly interference on two versions, the edge becomes `verified`; change
  one, it drops to `compatible` or `broken`.
- App self-tests (Mac and iPad): Data Panel lists items, impact sheet appears on a breaking save.

## 9. Out of scope (v1)

Approval workflows, change orders, multi-user locking, cloud sync of the graph beyond what
`history` already syncs, file-format compatibility across app versions.

## 10. Open decisions

- C-V1: item granularity for CAD. Proposal: one item per printed or bought part (body), not per
  feature.
- C-V2: version labels. Proposal: per-item tags (`hk-md/rev-c`) created from the Data Panel; no
  global release numbers.
