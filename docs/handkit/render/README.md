# HandKit render (R5)

Since R5 the HandKit dossier, photoreal set and catch film are made by the generic ViaForm tool
`viaform-report` (`report/`, documented in `docs/report/README.md`). Nothing here is drawn by
hand and nothing in the tool is HandKit-specific: `handkit/render` holds only

- `handkit.report.json`: the HandKit settings (titles, part prefix, views, section stations,
  human target dimensions, muscle unit groups, ROM groups, soft parts, episodes, FEA and
  actuator files, photo framing);
- `render_all.sh`: one command that builds the tool and runs it on that config.

## Status: INTERIM, CAD CANDIDATE 513c681e (not FROZEN)

The dossier in `docs/handkit/render/dossier/` was rendered on 2026-11-28 from the CAD
CANDIDATE (`docs/handkit/cad/CANDIDATE`), `docs/handkit/cad/assembly.json` sha256
`513c681e0c3c124478ed2d465c3487d9450f1cbbc707ae664326cf80db2dbf47`, checked identical before
and after the run. `docs/handkit/cad/FROZEN` does not exist: this is an interim render, not
the final one. The cover, the subtitle and revision `R5i` on every title block say so. FEA:
`docs/handkit/fea/results.json` for the same sha.

What it shows: stills `hero.png`, `palm.png` and `forearm.png` (three-quarter forearm) at
3840 x 2160, hand and forearm only; the sheets and the PDF; and, from the sim episodes recorded
on this CAD (`docs/handkit/sim/r5/interim_513c/`, format r5/1, policy r5n, held-out catch rate
15.8 % over 2000 throws, below the 50 % bar), four films at 1920 x 1080, 4x slow motion:
`catch_tennis.mp4` and `catch_fast.mp4` (6.3 s each), `fail_thumb_bounce.mp4` and
`fail_large.mp4` (4.6 s each, labelled FAILURE: bounce), each with a freeze-frame. Every film
opens on a 2.5 s title card (INTERIM, the full sha, the 15.8 % rate, the outcome, the contact
truth count) and carries the INTERIM line in the bottom right corner of every frame.

Every episode declares `cad_assembly.sha256_12 = 513c681e0c3c`, which matches: all five were
accepted (`episode_cad` check). Contact truth per episode (recorded 2 ms frames):

| Episode | Outcome | Frames out of bounds | Worst | Film |
|---|---|---|---|---|
| catch_small | held | 65 of 830 | ring_middle 2.04 mm; pin_ring_fdp_anchor 1.1 mm on 62 frames | blocked: 14 of its 115 film frames fail (pin_ring_fdp_anchor 0.93 mm) |
| catch_tennis | held | 3 of 842 | palm_pad 2.80 mm (2.0 allowed), ring_distal 1.13 mm, little_middle 0.82 mm | rendered, no bad frame shown |
| catch_fast | held | 1 of 814 | pin_little_fdp_anchor 0.94 mm | rendered, no bad frame shown |
| fail_thumb_bounce | bounce | 1 of 350 | palm_pad 2.92 mm | rendered, no bad frame shown |
| fail_large | bounce | 1 of 302 | pin_thumb_fpl_anchor 2.22 mm | rendered, no bad frame shown |

All five contact truth checks fail, so the run exits 1. The bad frames are single impact
frames, except in catch_small, where the ball rests on the ring FDP anchor pin head, which
stands about 1 mm proud of the finger surface the sim collides with.

## Rerun

```sh
handkit/render/render_all.sh            # full quality, into docs/handkit/render/dossier/
handkit/render/render_all.sh preview    # small and fast, into handkit/render/.preview/
handkit/render/render_all.sh final --no-photo   # sheets and checks only
```

The script waits until the CAD exports have been still for 60 s, then reads them fresh. The exit
code is the tool's: 0 every check passed, 1 a check failed (outputs still written), 2 bad input,
3 a render backend failed.

## Outputs (`docs/handkit/render/dossier/`)

| File | What |
|---|---|
| `HandKit-R5-dossier.pdf` | every sheet in one A3 PDF |
| `sheets/NN_*.png` | each sheet at 220 dpi: cover with checks, orthographic views with dimensions, human target dimensions, forearm sections at 3 stations, muscle unit mapping, tendon x-ray, exploded view with balloons, parts and fasteners table, assembly steps, BOM and plates, ROM ghost sweeps, check tables, FEA, actuator torque-speed charts, catch analysis per episode, photoreal page |
| `photo/hero.png`, `photo/palm.png` | photoreal stills, hand and forearm only |
| `photo/<episode>_freeze.png` | freeze-frame of each rendered episode, posed from the sim |
| `photo/<episode>.mp4` | episode film: title card, then overlays (time from contact, slow motion factor, FAILURE label, pad-ball gap, muscle unit forces, contact forces, INTERIM line), 1920 x 1080, under 30 s |
| `assembly_steps.json`, `bom.csv` | planner steps, bill of materials |
| `episode_N_contact.json` | per-frame pad-ball gap and penetration for each episode |
| `checks.json`, `mass_properties.json`, `index.json` | machine-readable results (schema `viaform-report/1`) |

## R5 rules and how they are met

- **Hand and forearm only.** The tool renders the project's parts and the episode's prop, and
  nothing else: the sim's bench fixture, arm or stand are never imported. Films frame the hand
  (`photo.frame_parts`), so the elbow end leaves the frame; the background is a seamless dark
  procedural studio.
- **Contact truth.** For every film frame the signed distance from the ball surface to the
  nearest part is measured on the real meshes (BVH). A frame fails when the ball sinks into a
  rigid part, sinks into a soft pad deeper than its allowed compression, or floats more than
  `gap_tol_mm` (0.5 mm) away while the sim says it is in contact. Allowances (`soft`): pads and
  TPU 2.0 mm, every other part 0.5 mm, tendons left out (see Decisions). Any recorded frame out
  of bounds fails the check and the run (exit 1). The film is gated on the frames it shows:
  every film frame is checked before Blender starts, and one bad frame blocks that episode's
  film and freeze-frame.
- **Technical sheets.** White A3 sheets, thin black lines, one accent colour, ISO title block
  with drawing number, part numbers `HK-R5-NNN`, paper scale and mm.

## Decisions

- **Generic tool instead of HandKit scripts** (coordinator ruling): the earlier Blender and
  reportlab scripts (`shots.py`, `anim.py`, `assembly.py`, `make_guide.py`, `hk_common.py`)
  were removed; they stay in git history.
- **Line art by an owned rasterizer, photoreal by headless Blender**: see
  `docs/report/README.md`, "Renderer choice".
- **The film is gated, not faked.** When the sim episode has the ball inside a rigid shell, the
  film is not rendered; the tool does not move the ball or the fingers to hide it.
- **Sim bodies against CAD links (interim_513c episodes).** The r5/1 episodes record 37 MuJoCo
  bodies. The finger, thumb and palm bodies sit on the CAD link frames; `elbow` and `forearm`
  have their origin at the elbow pivot (317 mm behind the wrist; the CAD puts the elbow frame at
  the wrist), and the sim calls the CAD links `radius` and `carpus` `forearm` and `wrist_cross`
  (`link_map` in the config). The tool reads joint angles from the body orientations and places
  the hand from the bodies that agree with the CAD (palm, fingers, thumb), so the forearm
  follows the CAD kinematics; in every episode the largest ball gap while the sim reports
  contact is 0.24 mm or less, which says the mapping is right.
- **Contact truth allowances.** Pads and TPU 2.0 mm: the sim's own `allowed_compression_mm` for
  the pads in these episodes. Every other part 0.5 mm: the sim collides with primitive shapes,
  not the CAD meshes, and 0.5 mm is the same tolerance the check already allows for a ball that
  floats while in contact. Tendons (`dyneema`) are left out of contact truth and out of every
  posed image (`photo.hide_posed`): the CAD models them straight, at home, on the elbow link,
  and the sim has no collision body for them, so in a flexed hand they would cut through the
  fingers in the picture and fail every frame for a reason that is not the ball.
- **Orthographic sheet.** The config names the CAD's STEP as `exact_source`, so the tool asks
  `viaform-drawing` (the apps' drawing engine) for the exact orthographic drawing. On the
  2026-11-27 11:11 export (241 MB STEP, mostly faceted bodies) the engine stops with "hidden
  lines: curve budget exceeded", so the tool warns and draws the views from the meshes. A
  lighter exact STEP from the CAD, or a larger budget in the drawing engine, switches the sheet
  to exact hidden lines with no change here.
- **Assembly images** are no longer written into `docs/handkit/assembly/` (the CAD
  workstream's folder); the steps live in the dossier.

## Requests to other workstreams

See `requests.md`.
