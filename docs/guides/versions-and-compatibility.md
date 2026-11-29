# How do I see which versions of my parts, boards and firmware work together?

Open a project (a `.viaform` file). On the Mac, the **Data** panel gets an **Items** section: one
row per part, board, firmware, cable and assembly of the product, each with a version badge and a
state mark. Click a row to see its versions and what it is compatible with. Saving the project
makes a new version of every item whose source changed, and warns you before a save breaks a
link that worked.

Nothing here is typed by hand. ViaForm reads each item's interfaces (hole patterns, board
outline, connector pins, shaft bores, envelopes, protocol versions) from the design, the board
and the firmware source, and compares what one item provides with what another requires. The
engine lives in the `viaform-compat` crate; see [compat/README.md](../../compat/README.md) for
the data model and the matching rules.

## What an item is

One item per printed or bought part, never per feature:

| Kind | Made from |
|---|---|
| Part | one design body, or one assembly component that has no body |
| Board | the project's board (`board.vfpcb`) |
| Assembly | the project's assembly (`assembly.json`) |
| Firmware | a folder of Rust source you import |
| Cable | the ends you define from a board connector |
| Bought | one library part, such as `lib:feetech/STS3215` |

Click **Add Suggested Items** at the bottom of the Items section and ViaForm adds the board, the
assembly, one part per body and one bought item per library part it finds. Items that are already
there are left alone.

## Versions and tags

An item has a new version when its own source changes, not when something else in the project
does. Saving an unrelated sketch does not move every item.

Every version shows a badge. A version without a tag shows `V1`, `V2`, and so on, in the order
they first appeared. To name one, right-click the row (Mac) and choose **Add Tag**, or open the
item and click **Add Tag** on a version in its **Versions** tab. Type a label such as `rev-c`:
lowercase letters, digits, `.`, `-` and `_`, no spaces. A label that does not fit is refused with
the reason. The tag is kept in the project history as `<item id>/<label>`, for example
`handkit.hk-md-l/rev-c`, and the badge shows `rev-c` from then on. A small accent dot beside the badge
means the item changed since the last save.

The **Versions** tab lists each version with its label, short commit id, date, the message of the
save that made it, and the checks that ran on it (Passed or Failed).

## The compatibility marks

Each item row, and each link in the **Compatibility** tab, has one of four marks. Shape and
colour both say it, and nothing animates.

| Mark | State | Meaning |
|---|---|---|
| Filled check, green | Verified | The contracts match and a check that covered both versions passed |
| Hollow ring, grey | Compatible | The contracts match; no check has run on this pair |
| Cross, red | Broken | The contracts do not match, something required is missing, or the latest check on these versions failed |
| Dashed ring, light grey | Unknown | ViaForm could not decide (no comparator, or it could not read the source) and no check covers the pair |

An item row shows the worst state among the things it requires. Hover a mark to read the reason.
Reasons are plain: `J1 pin 4: board has GND, firmware expects TX`, or `outline: board is 1.2 mm
thick, part expects 1.6 mm`.

A check ran on exact versions. When you change either item, that check no longer covers the new
pair, and the link falls back to Compatible, Broken or Unknown until the check runs again.

## The item sheet (Mac)

Click an item to open its sheet. A segmented control at the top switches between two tabs.

- **Versions**: the timeline described above.
- **Compatibility**: a graph centred on the item, one node per item and one line per
  requirement, coloured by state. The list on the right gives each link: the interface, who
  needs whom (`HK-MD needs Main board`) and the reason. Below the graph, a line says
  `Latest good set: ...` with the newest set of versions where every link is verified, or `No
  verified set yet.`

### Accept Changes

When a board changes, the part that sits on it shows a broken link, because the part still
expects the old outline or hole pattern. If the new board is what you want, the part should
follow it. For a broken link on a **part** or an **assembly**, the list shows **Accept**. It
takes what the board offers now as what the part expects, for that one link. The sheet then says
`Accepted. Save the project to apply it.` and the link turns Compatible after the save. The same
choice for every broken link of an item is in the row's context menu as **Accept 1 Change** or
**Accept N Changes**.

Firmware and cables have no Accept. Their pins come from the firmware source and from the cable
file, so accepting could not change them. A broken firmware link says `Change the firmware to
match` and a broken cable link says `Edit the cable to match`.

Accept is not offered either when accepting would not fix the link. A link broken by a check
that failed says `Fix it and run the check again`, one whose provider is gone says `Nothing
provides this any more`, and a part to part joint says `Change the part to match`. Both sides of a
joint come from the same measure of the joint, so within one version of the design a part to part
joint cannot break by itself: only a failed check (Verify) breaks it. A save that is cancelled at the impact sheet, or that fails, keeps what you accepted,
imported and checked: the next save writes it.

### Verify

**Verify** (bottom right of the Compatibility tab) runs the assembly interference check on every
pair of components that a joint ties together, and records one result per pair. A pair that
passes turns its link Verified. A pair that overlaps turns it Broken, with the check named in the
reason. The result is kept with the next save. An interference check run from the Assemble tab
records its pairs the same way. While the assembly has unsaved edits, the result waits and the
next save records it, unless you change the assembly again before saving.

## The impact sheet (Mac)

When a save would turn working links Broken, the save stops and a sheet asks first. Its title is
`1 link would break` or `N links would break`, and each row says what needs what and why.

- **Save Anyway** saves. The earlier version stays in the history, so nothing is lost.
- **Cancel** (the default) cancels the save and writes nothing.

Closing the window while the sheet is up answers no. iPad and iPhone do not show this sheet: a
save there goes ahead, and a link that broke shows its red mark and reason in the Items grid.

## Firmware

Right-click a firmware row and choose **Import Firmware…**, or click **Import Firmware…** at the
bottom of the section, and pick the firmware crate folder. With a firmware row selected the
import goes into that item; otherwise ViaForm makes a new item named after the folder. Importing
the same folder again replaces the files, it does not make a second item.

Only `*.rs` and `*.toml` files are kept. `target/`, `.git/`, hidden folders and symlinks are
skipped, and more than 2 MB is refused with `firmware folder too large (N MB, at most 2 MB): pick
the crate folder`. The files are stored in the project under `firmware/<item id>/`, so the
firmware version is whatever you imported, not whatever is on disk now. Import again to update
it.

From the source ViaForm reads the protocol version and payload limit, the unit count, and which
pins the firmware drives.

### Recording a firmware test run

A test run is evidence. `scripts/fw-evidence.sh` runs the tests of the crate a firmware item was
imported from and records the outcome on the versions of the firmware item and a board item:

```bash
scripts/fw-evidence.sh MyProject.viaform handkit.hk-md-fw handkit.hk-md-l
```

The evidence names the firmware version imported in the project, so the crate must still be that
copy: when a file differs from the import (before or after the run), the script stops with
"firmware changed since import: re-import first". It prints the id of the history commit that
holds the evidence and exits with the test run's status. A failing run is recorded too, and turns the link Broken until a passing run on those
same versions. Save the project first so both items have a version.

The import holds only the crate folder. A crate that reaches outside it (a `path` dependency to
another folder, or `workspace = true`) is refused with "firmware reaches outside its crate
folder": a change out there would alter what was tested without showing in the imported copy.
Vendor that code inside the crate folder and import again.

For any other check, `viaform-compat evidence` records it by hand:

```bash
viaform-compat evidence --project MyProject.viaform \
  --history MyProject.viaform-data/history \
  --check fw.test --items handkit.hk-md-fw,handkit.hk-md-l --result pass --number tests=212
```

## Cables

Choose **New Cable from Connector…** (Mac, bottom of the section) and pick a connector reference
(`J1`, `P2`, `CN3`) of the open board. ViaForm makes a cable item whose first end plugs into that
connector with the board's pin map, and whose other end is open. The cable's pins are stored in
`cables/<item id>.json`. When the board's pin map changes, the cable link breaks with the pin
and both net names.

## iPad and iPhone

In the project sheet, under **Pipeline outputs**, choose **Items**. It opens a grid with one tile
per item: kind symbol, name, version badge and state mark. The toolbar has **Add Suggested
Items** and **Import Firmware**, which opens the folder picker. A tile's menu has **Add Tag** and
**Remove Item**, which asks `Remove this item?` first.

Tap a tile for the item sheet. It shows the item's **Versions** (the latest five, with **Show
all N** for the rest), then **Compatibility**: the graph on iPad only, then the list of links
with their marks and reasons. A firmware item's sheet also lists **Uses**, the board pinouts it
can drive. Accept, Verify and the impact sheet are Mac features for now.

## Where it is stored

Everything is inside the project, so it travels with the file and is versioned with it:

- `items/<item id>.json`, `compat/interfaces/<item id>.json`, `compat/contracts/`,
  `compat/evidence/`, `firmware/<item id>/` and `cables/<item id>.json` in the `.viaform` zip.
- A history commit of the whole project on every save, in `<Name>.viaform-data/history/`. A save
  that changed nothing makes no commit. Save As copies the history to the new project.
- A reading cache in `<Name>.viaform-data/compat-cache/`. It is safe to delete.

Older ViaForm versions open the file and leave these entries alone.

## What it does not do

Version 1 covers compatibility between the items of one product. It has no approval workflow, no
change orders, no multi-user locking and no cloud sync of the graph beyond what the project
history already syncs. Compatibility between a project file and the app version that opens it is
handled by the format version (see [the .viaform file format](viaform-file-format.md)) and is
not part of this graph.

Other limits to know about:

- A firmware item requires a board pinout only when it uses one: tick the pinout under Uses in
  the firmware item's sheet (Mac and iPad). The requirement appears with the next save.
- The Versions screen of the Pro window shows the app's own history. A project's history is read
  through the item sheets (Versions tab); the read only project mode of that screen has no menu
  entry yet.

## Related

- [The .viaform file format](viaform-file-format.md)
- [Architecture of the Rust core and FFI](architecture-rust-core-ffi.md)
- [compat/README.md](../../compat/README.md)

### Save As onto a project that has a history

When you use Save As on a project and the destination already has a history of its own, ViaForm
asks. **Keep History and Add This Save** (the first choice) keeps the destination's history and
records this save on top of it, as one more version on the same timeline. **Replace with This
Project's History** deletes the destination's history and gives it the history of the project you
save from; it asks a second time, because it cannot be undone. Cancel leaves both projects as they
were. If the save then fails, the destination's own history comes back.
