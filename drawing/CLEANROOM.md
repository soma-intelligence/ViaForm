# Clean-room log: `drawing` (viaform-drawing)

Licence: MIT OR Apache-2.0. Rules followed: no GPL or LGPL source was read (not PCBCraft, not
the GPL parts of `handkit/`, not any other GPL drawing or CAD code); no commercial CAD code was
read or driven. The implementation is new and written from the sources below only.

## Sources consulted

| Source | What it gave |
|---|---|
| `docs/specs/2026-11-27-track-a-full-chain.md` (lot A4) and `docs/superpowers/plans/2026-11-27-track-a4-drawings.md` | Scope, command surface, document format, decisions D1 to D9 |
| SolidCraft's public Rust API, used as a library (`engines/solidcraft`, MIT OR Apache-2.0): `geom::hlr`, `geom::drawing_sheet`, `geom::title_block`, `geom::drawing_view`, `kernel::ops`, `io::write_dxf_drawing`, `io::read_dxf`, `doc::naming`, `Session::world_state` | Exact hidden lines, ISO 5457 borders, title block cell layout, ISO 5455 scales, solid cuts, DXF writing and reading, persistent edge names |
| General knowledge of ISO 128 (line types and widths), ISO 129-1 (dimensioning), ISO 286-1 (tolerance grades and fundamental deviations, from the published formulas), ISO 5455 (scales), ISO 5456-2 (first and third angle projection), ISO 5457 (sheets and borders), ISO 6410 (threads), ISO 7200 (title block fields), ISO 7083 (symbol proportions) and public summaries of ASME Y14.1 and Y14.5 | Line styles, dimension layout, tolerance tables, projection symbol, thread representation, title block fields |
| ISO 32000-1 as published by Adobe (PDF reference) | The minimal PDF subset written by `pdf.rs` |
| Autodesk's public DXF reference | DXF layers and linetypes |
| Adobe Core 14 AFM metrics for Helvetica (freely usable) | Character advance widths in `font.rs` |

## ISO 286

ISO 286 is a paid standard. `tolerance.rs` and `data/iso286.json` compute the standard tolerance
grades and fundamental deviations from the published formulas (standard tolerance factor
`i = 0.45 * D^(1/3) + 0.001 * D` micrometres with `D` the geometric mean of the size band, grade
multipliers, the fundamental deviation formula of each letter) and the standard's rounding rules.
No table was copied from the standard; well-known values (H7 and g6 at 25 mm, and others) are
pinned by tests.

## Third-party crates

| Crate | Licence | Use |
|---|---|---|
| `serde`, `serde_json` | MIT OR Apache-2.0 | Document and facade |
| `solidcraft-engine` (and its geometry crates) | MIT OR Apache-2.0 | Design access and geometry layer |
| `solidcore-record` | MIT OR Apache-2.0 | Exact B-rep record types |
| `zip` | MIT | Drawings inside the `.viaform` zip |
| `miniz_oxide` | MIT OR Zlib OR Apache-2.0 | Compressing PDF content streams |
| `lopdf` (dev only) | MIT | Reading the PDF back in tests |
