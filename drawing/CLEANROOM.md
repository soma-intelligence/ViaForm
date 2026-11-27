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

ISO 286 is a paid standard. `tolerance.rs` computes the standard tolerance grades and the
fundamental deviations from the published formulas only; no table was copied from the standard.
`data/iso286.json` is that computation written out by the ignored test `write_iso286_table` and
checked by `iso286_table_matches_formulas`, so the file can never drift from the code.

What the computation uses:

- Size bands: the 13 main bands up to 500 mm; a size on a band edge belongs to the lower band.
- `D`: the geometric mean of the band (1 mm is used as the lower end of the first band).
- Standard tolerance factor `i = 0.45 * D^(1/3) + 0.001 * D` micrometres.
- Grade multipliers 7, 10, 16, 25, 40, 64 and 100 for IT5 to IT11.
- Rounding: to 1 micrometre up to 100, to 10 above; IT6 and IT7 up to 18 mm round up.
- Shaft fundamental deviations: f `es = -5.5 D^0.41`, g `es = -2.5 D^0.34`, h `es = 0`,
  js `+/- IT/2`, k `ei = 0.6 D^(1/3)` for grades 4 to 7 (0 otherwise), m `ei = IT7 - IT6`,
  n `ei = 5 D^0.34`.
- Holes: H `EI = 0`, JS `+/- IT/2`; K, M and N mirror the shaft letter with the delta rule
  (`ES = -ei + (IT_n - IT_n-1)`) up to IT8.
- Shafts p and s and hole P are refused with a message: their deviations are tabulated in the
  standard with no closed formula to compute them from.

Pinned by tests (values every public fits chart quotes): H7 at 10, 25, 30, 30.001 and 50 mm,
g6, h6 and js6 at 25 mm, f7 at 10 mm, k6 at 20 mm, n6 at 40 mm, h9 at 60 mm.

Known differences from the values engineering references print, kept as computed (a value is
fixed in the formulas or the rounding rule, never by editing one cell):

- The 0 to 3 mm band: IT7 and coarser come out smaller (IT7 9 against 10, IT9 22 against 25,
  IT10 35 against 40, IT11 54 against 60), and K at 0 to 3 mm keeps the delta rule where the
  standard sets ES to 0.
- Some IT9 to IT11 values above 100 micrometres, where the standard rounds to 5 or 20 rather
  than 10 (for example IT9 at 180 to 250 mm: 120 against 115; IT11 at 400 to 500 mm: 390
  against 400), and a few IT10 values 1 micrometre under the printed one in the 3 to 18 mm bands.

Use a published table for these cells until the rounding is settled; the drawing shows the
class name next to the deviations so the class stays the reference.

## Third-party crates

| Crate | Licence | Use |
|---|---|---|
| `serde`, `serde_json` | MIT OR Apache-2.0 | Document and facade |
| `solidcraft-engine` (and its geometry crates) | MIT OR Apache-2.0 | Design access and geometry layer |
| `solidcore-record` | MIT OR Apache-2.0 | Exact B-rep record types |
| `zip` | MIT | Drawings inside the `.viaform` zip |
| `miniz_oxide` | MIT OR Zlib OR Apache-2.0 | Compressing PDF content streams |
| `lopdf` (dev only) | MIT | Reading the PDF back in tests |
