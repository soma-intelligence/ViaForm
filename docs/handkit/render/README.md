# HandKit render (R5)

Since R5 the HandKit dossier, photoreal set and catch film are made by the generic ViaForm tool
`viaform-report` (`report/`, documented in `docs/report/README.md`). Nothing here is drawn by
hand and nothing in the tool is HandKit-specific: `handkit/render` holds only

- `handkit.report.json`: the HandKit settings (titles, part prefix, views, section stations,
  human target dimensions, muscle unit groups, ROM groups, soft parts, episodes, FEA and
  actuator files, photo framing);
- `render_all.sh`: one command that builds the tool and runs it on that config.

## Status: interim (pre-freeze CAD)

The dossier in `docs/handkit/render/dossier/` was rendered on 2026-11-27 from the R5 CAD while it
was still work in progress: `docs/handkit/cad/FROZEN` does not exist yet. It is an interim
render, not the final one. The final render is the same command, run once the CAD session writes
FROZEN with the assembly sha256 and the sim episodes are final.

What the interim run (15:37, CAD export of 11:11, 206 parts) shows: stills `hero.png` and
`palm.png` at 3840 x 2160, hand and forearm only; 37 sheets and the PDF. The catch film and the
freeze-frame are blocked by contact truth: the sim episodes (2026-11-27 00:14) were recorded on
the pass 14 hand, and against the new CAD the ball sits about 1 m from the hand in every contact
frame. New episodes on the R5 CAD are needed for the film.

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
| `photo/tennis_catch_freeze.png` | freeze-frame of the catch, posed from the sim episode |
| `photo/tennis_catch.mp4` | catch film with overlays (time from contact, slow motion factor, pad-ball gap, tendon tensions, contact forces), 1920 x 1080, under 30 s |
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
  rigid part, sinks into a soft pad deeper than its allowed compression (`soft`: pads and TPU,
  1.0 mm), or floats more than `gap_tol_mm` away while the sim says it is in contact. Any failed
  frame blocks the film and the freeze-frame of that episode, and the check fails the run.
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
