# XING2 2207: drop-in alternatives and rotor inertia

Written 2026-11-27 by the electronics workstream, from knowledge only (no vendor page was read
for this note). Every number marked "unverified" must be checked on the vendor page before an
order. The chosen motor and why: `actuator-choice.md`.

## What "drop-in" means here

The unit (cycloid, spool, HK-ENC mount) is built around the XING2 2207 1855KV. An alternative
is drop-in when all of these hold:

- 16 x 16 mm M3 base pattern, bell diameter at most about 29.5 mm, body length 18 to 20 mm;
- 5 mm shaft (the cycloid input bore), with at least 12 mm protruding;
- 12N14P (7 pole pairs: `fw-core` `r5::params` pole count unchanged);
- KV 1700 to 2000. Kt = (sqrt 3 / 2) x 60 / (2 pi KV) moves at most +9 % / -7 % from the
  0.004458 N m/A model. `r5::ident` measures Kt, R and J at bring-up, so only the starting
  values change;
- interphase resistance 40 to 70 mOhm. Above that, the 34 A peak does not reach the motor at a
  sagging bus;
- sold in a shop SPEC 4T allows (Amazon, Micro Center, DigiKey).

## Candidates (all unverified)

| Motor | KV | Base, shaft | Mass | Shop | Notes |
|---|---|---|---|---|---|
| **EMAX ECO II 2207** | 1700 or 1900 | 16 x 16 M3, 5 mm, M5 thread | about 33 g | EMAX's Amazon store | First pick. Same class and pole count, sold on Amazon in singles and 4-packs, about 15 to 20 USD. Interphase resistance is not on the box: measure it before committing |
| T-Motor Velox V2207.5 V2 | 1950 | 16 x 16 M3, 5 mm | about 33 g | T-Motor's Amazon store | Bell about 28 mm, rotor 0.5 mm longer: check the encoder magnet gap. About 20 USD |
| iFlight XING-E Pro 2207 | 1800 | 16 x 16 M3, 5 mm | about 32 g | iFlight's Amazon store | Same maker as the XING2, cheaper bearings. About 13 to 16 USD |

Pick order: ECO II 1900KV, then the Velox, then the XING-E Pro. None of them is on DigiKey.
Before ordering, check three things on the vendor page: KV, interphase resistance and shaft
protrusion. Measure the rest at bring-up.

## Rotor inertia

`actuator.json` carries 2.3e-6 kg m2 as an unverified estimate. The vendor publishes no rotor
mass or inertia, so the actuator data cannot give J directly. The derivation below uses the
published outer diameter (29.08 mm) and mass (31.6 g with the leads) plus typical 2207
construction (22 mm stator, 7 mm stack). The construction values are assumptions.

| Rotor part | Assumed geometry | Mass | J |
|---|---|---|---|
| Steel back-iron ring | r 12.8 to 13.8 mm, 8 mm high | 5.2 g | 0.92e-6 kg m2 |
| 14 arc magnets (N52) | r 11.6 to 12.8 mm, 8 mm high, 90 % fill | 5.2 g | 0.78e-6 kg m2 |
| Aluminium bell skirt (Unibell) | r 13.8 to 14.5 mm, 13 mm high, 40 % vented | 1.4 g | 0.28e-6 kg m2 |
| Aluminium top, 50 % open | r 14.5 mm, 1.5 mm thick | 1.3 g | 0.14e-6 kg m2 |
| Titanium shaft | 5 mm x 32 mm | 2.8 g | 0.01e-6 kg m2 |
| **Rotor** | | **15.9 g** (half the motor) | **2.1e-6 kg m2** |

Assume +-20 % on the ring and magnet masses. J then lies between 1.7e-6 and 2.6e-6 kg m2,
which brackets the 2.3e-6 estimate. With the cam (x 1.25), the model value is 2.9e-6 kg m2.
The top of the range is 1.13 x the estimate. The closure target fails only past about 1.7 x
(`actuator.json` `rotor_inertia_note`), and the power SIL passes at 2 x
(`docs/handkit/pcb/power.md`). The real value comes from `fw-core r5::ident` (spin-up and coast-down) at bring-up.
GAPS records this item.
