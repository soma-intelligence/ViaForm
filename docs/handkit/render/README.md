# HandKit render

Photoreal product stills, the ball-catch film, the assembly plan illustrations and the PDF
assembly guide, all rendered from the latest CAD, sim and assembly files by the scripts in
`handkit/render`. Blender 5.2 (Cycles, Metal GPU), ffmpeg, Python 3 with reportlab.

## Rerun everything

```sh
handkit/render/render_all.sh            # stills, film, assembly images, PDF (final quality)
handkit/render/render_all.sh stills     # or: video | assembly | guide
handkit/render/render_all.sh all preview  # quick look: small, few samples, into handkit/render/.preview
```

The script waits until `assembly_home.glb`, `assembly.json` and `steps.json` have been still for
60 s (the CAD workstream rewrites them in place), then reads them fresh. Nothing is cached
between runs. `HK_EPISODE=docs/handkit/sim/episodes/foam_catch.json` films another episode.
`handkit/render/watch_spec.sh` re-renders the hero, the assembly images and the PDF each time the CAD
writes a newer `spec.json` (`docs/handkit/cad/spec.json`, else `handkit/spec.json`); `watch_spec.sh once`
checks once.

Geometry checks run before any sample is spent, in every still and on film frames (1, the
middle, the last and every 30th). A failure prints `CHECK FAILED`, writes no image and makes
`render_all.sh` exit non-zero.

- Contacts: every visible mesh's world bounding box must touch another one's (0.5 mm
  tolerance). The film leaves the flying ball out.
- Pins: each `pin_<joint>` centre and direction must match the joint origin and axis carried by
  a printed part of its child link (0.5 mm, 2 degrees), and the pin line must pass within 2 mm of
  a printed part of the parent link and of the child link (a 3 mm pin in its bore reads 1.5 to
  1.65 mm). The log prints one line per pin.

Film frames go to `handkit/render/.frames` (ignored by git, cleared at each film run).

## Files

| File | What | Size |
|---|---|---|
| `handkit_hero.png` | three-quarter dorsal view framed on the hand (wrist boot and a little forearm), relaxed pose | 3840 x 2160 |
| `handkit_hand_dark.png` | the hand without the forearm on a near-black background | 3840 x 2160 |
| `handkit_palm.png` | palm view, open hand | 2160 x 2160 |
| `handkit_power_grasp.png` | power grasp on a tennis ball (66.9 mm) | 2160 x 2160 |
| `handkit_pinch.png` | thumb to index pinch on a 22 mm ceramic ball | 2160 x 2160 |
| `handkit_voronoi.png` | close-up of the Voronoi dorsal shells and palm cover | 2160 x 2160 |
| `handkit_fingertip.png` | close-up of the index fingertip and its TPU pad | 2160 x 2160 |
| `handkit_catch.mp4` | ball catch from `sim/episodes/tennis_catch.json`, 30 fps, H.264 yuv420p | 1920 x 1080 |
| `HandKit-assembly-guide.pdf` | cover, kit, hardware, every step with its image, carrier board | A4 |
| `../assembly/images/step_NN_<title>.png` | one image per step of `steps.json` | 1800 x 1350 |
| `../assembly/images/exploded_view.png` | the whole kit exploded | 1800 x 1350 |
| `../assembly/images/print_plates.png` | every plate of `cad/plates`, read from the 3MF files | 1800 x 1350 |

## Scripts (`handkit/render`)

- `hk_common.py`: imports `cad/assembly_home.glb` (it lands in the SPEC hand frame in metres:
  X radial, Y dorsal, Z distal), poses it through the joint chain of `cad/assembly.json`
  (checked against the CAD's own `power_grasp` occurrences: largest difference 2e-16). Pins are
  the CAD's own `pin_<joint>` meshes (no generated pins); each one rides on its joint's child
  link. Bought parts named after a link (knot pins, magnets, FSRs) ride on that link, servos,
  fans and the board on the forearm. Also materials, studio, camera helpers and the geometry
  checks below.
- `shots.py`: the seven stills. The power grasp closes each digit on the ball until it touches
  (per-link BVH distance), the pinch opens the CAD's own thumb-index opposition pose
  (`checks.json`) until the pad gap equals the object.
- `anim.py`: the catch film. The hand is driven by the episode's `hand_q_deg` through the CAD
  kinematics and placed by the sim's forearm pose, so the CAD geometry moves exactly as the sim
  hand; the ball by its world pose. Episode v2 (current): the forearm stands on the sim's bench
  fixture (table, base plate, foot block, 2020 post, two straps), drawn as plain boxes from the
  episode's `static` list. Episode v1 (sim arm) still works and draws the arm as dark tubes.
- `assembly.py`: step images, exploded view, plate overview.
- `make_guide.py`: the PDF (system Python, reportlab), from `assembly/steps.md`,
  `pcb/assembly.md` and the images.
- `render_all.sh`: the one command.

## Look

Reference: Figure AI's published Figure 02 and Figure 03 hand imagery (looked up, not copied;
no image, logo or mark of theirs is used). What that imagery does, in our words: dark, low-key
studio photographs; the hand reads as one sleek object of matte black and graphite composite
shells, with light coming from a large soft source and a thin cool rim tracing the silhouette;
the background is a seamless dark-to-mid-grey gradient with no visible floor or horizon; depth of
field is shallow so only the knuckles or the fingertips are crisp; Figure 03 adds softer, lighter
fingertip and palm materials that contrast with the dark shells and make the grip surfaces read
at a glance. No visible fasteners on the back of the hand.

How HandKit follows it:

- Shells (PETG, dorsal): soft-touch graphite, base 0.016 linear, roughness 0.58, a 0.32 satin
  clear coat at 0.42 roughness and a little sheen, so highlights are broad and soft rather than
  glossy. Inside the Voronoi cells a local ambient-occlusion term (2.5 mm reach) darkens the
  cavity and roughens it; convex edges (mesh pointiness) get a faint lighter, slightly polished
  wear line so the lattice struts read. A very fine noise bump gives the matte print grain.
- Cores and mechanism parts: the same shader a step lighter.
- Pads (TPU 95A): warm grey 0.135 / 0.127 / 0.118, roughness 0.62, subsurface 0.35 with a
  1.2 mm warm radius, sheen 0.35, fine bump.
- Pins: brushed stainless (anisotropic metal with radial tangents), visible only at the joints.
- Geometry is never changed: smooth shading, a Weighted Normal modifier (face area, sharp edges
  kept) and a render-time Bevel shader node (0.35 to 0.4 mm) round the printed edges in shading.
- Lights: large soft warm key camera left and high, a cool strip rim behind the opposite side,
  a second rim, a top strip and a weak fill; an emissive gradient card behind the subject is the
  seamless backdrop (light grey-brown to near black; near-black for `hand_dark`). Lights and card
  are placed relative to each camera so every shot has the same language.
- Camera: 85 to 100 mm, f/2.8 to f/5.6 focused on the knuckles, the ball or the fingertip.
- Colour: AgX, Medium High Contrast look; OpenImageDenoise (albedo + normal), adaptive sampling.

## Settings and render times (M5 Max, Metal)

Measured on the 2026-11-26 runs (each Blender run first imports the 540 to 610 MB GLB, about
10 s, and rebuilds the BVH of about 15 M triangles).

| Stage | Settings | Time |
|---|---|---|
| Stills, 7 shots | Cycles GPU, adaptive (threshold 0.006), OIDN; hero and hand_dark 3840 x 2160 at 768 spp max, palm, grasp, pinch 2160 x 2160 at 640, close-ups 2160 x 2160 at 768 | 484 s in all: hero 69 s, palm 61 s, power grasp 63 s, pinch 38 s, Voronoi 100 s, fingertip 71 s, hand_dark 60 to 117 s |
| Stills and film, run of 2026-11-26 21:00 (with geometry checks) | same settings | hero 215 s, palm 196 s, power grasp 265 s, pinch 170 s, Voronoi 148 s, fingertip 145 s, hand_dark 102 s; film 4746 s (312 frames, GPU shared with other work) |
| Final run on frozen CAD pass 14 (2026-11-26 23:30 to 2026-11-27 00:45) | same settings | stills 502 s (hero 86 s, palm 55 s, power grasp 62 s, pinch 53 s, Voronoi 91 s, fingertip 81 s, hand_dark 62 s); film 3118 s (374 frames, 12.5 s); assembly 143 s; guide 2 s |
| Catch film | 1920 x 1080, 64 spp max (threshold 0.02), motion blur shutter 0.5, 312 frames (252 at 10x slow motion + 60 held), ffmpeg libx264 CRF 17, yuv420p, 30 fps, 10.4 s | 2184 s (about 7 s a frame) |
| Assembly images, 25 | 1800 x 1350, 64 spp, Standard view transform, white world + sun | 654 s |
| PDF | reportlab, images as 1600 px JPEG | under 10 s, 5 MB, A4 |
| Whole pipeline | `render_all.sh` | about 57 min, plus up to 60 s wait for settled inputs |

Preview quality (`render_all.sh all preview`) is about 1/16 of the pixels and 1/8 of the samples.

## Not done or weak

- The CAD was mid revision R2 during this run. The stills and the film were rendered from the
  latest GLB at the time of the run; rerun `render_all.sh` once the CAD workstream settles, the
  pipeline reads everything fresh. `assembly.json` (kinematics, part links) and the GLB must be
  from the same CAD build: the script does not check that they agree.
- Pins: all 17 joint pins come from the CAD (frozen pass 14), with its knot pins, magnets and
  FSRs. Until 2026-11-26 20:00 the CAD pins had no link, stayed at the home pose and floated
  beside posed fingers, next to generated pins; both are fixed and the checks guard it.
- Tendons, PTFE sheaths, screws and wiring are not modelled, so they do not appear in any image
  (steps 14, 15, 19 and 21 show the parts they route through, not the line itself).
- Servos and the board are the CAD's simplified boxes (dark), as exported.
- The film's hand geometry is the CAD; the sim's collision geometry is slightly different
  (capsules, its own link offsets), so at contact the ball can sit a few mm off the CAD pads.
  The ball pose is the sim's, unchanged. The film plays to 0.45 s after first contact, then holds
  2 s on the last pose with a slow camera drift.
- The bench fixture is not part of HandKit and is drawn as plain boxes (sizes and materials from
  the episode), without fillets or fasteners.
- The power grasp still is not the CAD's `power_grasp` pose (that pose is too tightly closed for
  a 67 mm ball): each digit is closed on the ball until it touches, and the resulting angles are
  printed in the log. The pinch object is a 22 mm ceramic sphere.
- Step images frame the step's parts automatically; a few (for example the knuckle block and
  thumb steps) would read better with a hand-picked camera.
- The Voronoi relief is the CAD's own geometry: open cells are see-through on the forearm covers.
  The darker cavity and the edge wear are shading only (ambient occlusion and pointiness).
- No colour-managed proofing for print; images are 8-bit sRGB PNG from AgX (stills) and Standard
  (assembly images).
