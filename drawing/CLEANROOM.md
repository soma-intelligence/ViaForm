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

ISO 286 is a paid standard and no table was copied from it (nor from any copy of it).
`tolerance.rs` computes the standard tolerance grades and the fundamental deviations from the
formulas published in engineering references, then checks every computed cell against openly
published tables in `tests/iso286.rs`. A cell the computation cannot reproduce is refused with
a message (the drawing then shows the class name without deviations): no value is ever printed
that the computation does not give. `data/iso286.json` is the computation written out by the
ignored test `write_iso286_table` (refused cells are `null` or left out) and checked by
`iso286_table_matches_formulas`, so the file can never drift from the code.

What the computation uses:

- Size bands: the 13 main bands up to 500 mm; a size on a band edge belongs to the lower band.
- `D`: the geometric mean of the band (1 mm is used as the lower end of the first band).
- Standard tolerance factor `i = 0.45 * D^(1/3) + 0.001 * D` micrometres, grade multipliers
  7, 10, 16, 25, 40 and 64 for IT5 to IT10, and IT11 = 10 x IT6 (from IT6 on, the tolerance is
  multiplied by 10 every fifth grade, as Wikipedia "IT Grade" states).
- Rounding of IT values: to 1 micrometre up to 100, to 5 above 100 up to 200, to 10 above 200.
  Rounding of fundamental deviations: 1 up to 45, 2 above 45 up to 60, 5 above 60. No openly
  published source was found that states these intervals (the standard holds them); they are
  the commonly taught ones, and the per-cell check against public tables is what guards every
  printed value.
- Shafts: f `es = -5.5 D^0.41`, g `es = -2.5 D^0.34`, h `es = 0`, js `+/- IT/2` exactly,
  k `ei = 0.6 D^(1/3)` for grades 4 to 7 above 3 mm and `ei = 0` otherwise, m `ei = IT7 - IT6`,
  n `ei = 5 D^0.34`.
- Holes: H `EI = 0`, JS `+/- IT/2`. K, M (grades 6 to 8) and N (grades 6 to 8) use the delta
  rule above 3 mm, `ES = -ei + (IT_n - IT_n-1)`, with k's ei of grades 4 to 7 for K; up to 3 mm
  delta is 0. N from grade 9: `ES = 0` above 3 mm, `-ei` up to 3 mm. K5, M5, N5 (they need
  IT4) and K, M above grade 8 are refused (not checked against two public sources).
- Shafts p and s and hole P are refused: no closed formula.

### Checks against public tables

| What | Public sources (at least two per cell) |
|---|---|
| IT5 to IT11, all 13 bands | Wikipedia "IT Grade" (https://en.wikipedia.org/wiki/IT_Grade); Engineers Edge "International Tolerance (IT) Grades" (https://www.engineersedge.com/international_tol.htm); mechsheet.com "ISO 286 IT grade table" (https://mechsheet.com/it-grades/). All three agree on every cell. |
| f7, g6, k5, k6, m6, n6, js6; K6, K7, M6, M7, N6, N7, all bands | Mitsubishi Materials fit tolerance tables (https://www.mitsubishicarbide.net/contents/mhg/enuk/html/product/technical_information/information/pdf/fit_tolerance_table_shaft.pdf and ..._hole.pdf); MISUMI tolerance tables (https://uk.misumi-ec.com/files/images/techblog/1_general-tolerances/tolerance-tables-according-to-ji.pdf); mechsheet.com per class (https://mechsheet.com/tolerance/<class>); RoyMech ISO 286-2 tables, 3 to 500 mm (https://www.roymech.co.uk/Useful_Tables/ISO_Tolerances/ISO_286_2s.html, ISO_286_2H.html, ISO_286_2s_2.html, ISO_286_2H_2.html); Miki Pulley JIS B 0401 extract, 3 to 500 mm (https://www.mikipulley.co.jp/en/resources/standards-fitting-tolerances) |
| k7, K8, M8, N8 | mechsheet.com (all bands) and RoyMech (3 to 500 mm); up to 3 mm only mechsheet prints the cell, and it is recomputed from RoyMech's fundamental deviation tables (k ei 0, K/M/N ES 0, -2, -4) and IT7 = 10, IT8 = 14 |
| N9 | mechsheet.com (all bands) and Elesa+Ganter (https://www.elesa-ganter.si/siteassets/technical/DIN_ISO_286_ISO_Fundamental_Tolerances_SL.pdf, up to 250 mm); above 250 mm mechsheet with RoyMech's ES = 0 for N beyond grade 8 |
| k ei = 0 up to 3 mm | RoyMech shaft fundamental deviations (https://www.roymech.co.uk/Useful_Tables/ISO_Tolerances/ISO_SHAFT_LIM_1.html); engineeringwiki (https://engineeringwiki.org/tables/limits-and-fits) |
| Delta rule for K, M, N | skill-lync limits and fits notes (https://skill-lync.com/tools/limits-and-fits-calculator); every K, M, N cell above is the check |

### Refused cells (the computation differs from the public tables)

- IT6: up to 3, 3 to 6, 315 to 400, 400 to 500 mm. IT7: up to 3, 6 to 10, 10 to 18, 400 to
  500 mm. IT9: up to 3, 3 to 6 mm. IT10: up to 3, 3 to 6, 6 to 10, 10 to 18 mm. IT11 (ten
  times IT6): where IT6 is refused. Every class of a refused grade and band is refused with it
  (H7 at 2 mm, for example, is refused rather than printed +0.009).
- Fundamental deviations: f up to 3, 315 to 400, 400 to 500 mm; g up to 3 mm; n up to 3 and 80
  to 120 mm; m wherever IT6 or IT7 is refused.
- M6 at 250 to 315 mm, where the standard departs from the delta rule.

`tests/iso286.rs` pins the full list, so a change that refuses more or fewer cells, or prints
a value other than the public one, fails.

## Third-party crates

| Crate | Licence | Use |
|---|---|---|
| `serde`, `serde_json` | MIT OR Apache-2.0 | Document and facade |
| `solidcraft-engine` (and its geometry crates) | MIT OR Apache-2.0 | Design access and geometry layer |
| `solidcore-record` | MIT OR Apache-2.0 | Exact B-rep record types |
| `zip` | MIT | Drawings inside the `.viaform` zip |
| `miniz_oxide` | MIT OR Zlib OR Apache-2.0 | Compressing PDF content streams |
| `lopdf` (dev only) | MIT | Reading the PDF back in tests |
