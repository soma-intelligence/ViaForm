# HandKit strength (FEA)

Every printed part of HandKit is stress-tested by ViaForm's own solver on its real STL, with load
cases inferred from the CAD assembly file. No case is placed by hand and no AI is involved: the
rules are in `docs/generative/STRESS.md`, and each part's report lists what was inferred and why.

## Files

- `load_cases.md`: the loads, their sources and the materials (with references).
- `load_cases-input.json`: the electronics workstream's input (impact peaks from the SIL).
- `handkit_params.json`: the loads in machine form (tendon forces, hits, infill, rules per part).
- `results.json`: per part and per case: max von Mises (MPa, and the raw peak at loaded voxels),
  interlayer index, safety factor, failure mode, critical location, max displacement and where,
  rigid and pivot shares and `ill_posed` (see below), each case tagged `primary`, `bending` or
  `impact`.
- `candidate/<part>.json`: the full report of each part (voxel, fill, infill share, bores, every
  inferred fixture and load, every case). `candidate/<part>.png`: safety map (1/SF, worst case,
  the critical point ringed). `candidate/<part>_von_mises.png`: von Mises map.
  `candidate/results.json`: the CLI's own summary.
- `cad_requests.md`: the parts still under SF 2, with causes and fix hints, for the CAD
  workstream.
- `joint_<part>_on_<onto>` entries: two printed parts of one link mated in `mates[]` (the split
  forearm frame) are also checked as one bonded body, reported as their own entry.

## Rerun

One command reruns the whole FEA on a CAD export and rewrites `results.json`, `candidate/`,
`candidate/table.md`, `candidate/requests.md` and `cad_requests.md`:

```sh
docs/handkit/fea/tools/run.sh [CAD_DIR] [THREADS_PER_GROUP] [FIRST_MD]
```

`CAD_DIR` (default `docs/handkit/cad`) holds `assembly.json` and `parts/`. The script copies it
to `$TMPDIR/viaform-fea-<sha8>` and checks the copy's sha256 against the source (another session
may rewrite the export during a run), builds `viaform-fea`, runs `forearm_frame` and the frame
joint each in its own group beside `FEA_GROUPS` (env, default 4) groups of the other parts, merges
them and writes the tables (`tools/merge.py`, `tools/summary.py`, `tools/requests.py`,
`tools/report.py`). `STEP=solve` only solves (into the snapshot's `out/`), `STEP=report` only
rewrites the docs from an existing `out/`. The frame takes about 1.5 CPU hours with the thin-wall
cubes; on a loaded machine the whole run takes hours, so run it in the background. Do not edit
`run.sh` while it runs: `sh` reads the script as it goes. `FIRST_MD` is an
optional hand-written "First, in order" list for `cad_requests.md`; without it the list is the
five weakest stiff parts. One part by hand:

```sh
cargo build --release -p viaform-generative --bin viaform-fea
./target/release/viaform-fea docs/handkit/cad/assembly.json --auto --json \
    --params docs/handkit/fea/handkit_params.json --out /tmp/fea --threads 4 --part forearm_frame
```

`--case NAME` keeps the cases whose name holds NAME, `--refine-check` also solves each thin-wall
cube 1.5 times finer (down to 0.05 mm, else 1.5 times coarser: the convergence check below),
`--no-refine` gives the part grid alone.
Exit code 0 when every part keeps SF 2, 1 when some part is under it or has an ill-posed case,
2 bad input, 3 a part could not be solved.

## Thin walls (submodel)

The part grid has 250,000 elements, so a voxel of 0.3 to 0.8 mm, and a wall of 1 to 1.8 mm is
two or three voxels thick: its bending stress (1 / t^2) moves by a factor of two with a
one-voxel shift of the grid. A case under 1.5 times the target (SF 3) whose critical point sits
in a wall thinner than six voxels (`options.refine` in `handkit_params.json`) is solved again in
a cube round that point (half side 6 mm or three walls, 2 million voxels at most) at a voxel of
a sixth of the wall (0.1 mm at least), aligned on the part grid. The cube is force driven: the
part's elements outside it act on it through the cut faces, each face patch takes their
resultant force and moment as a linear traction, a piece of the cube no fixture holds is held
3-2-1 (statically determinate; a cube whose holds take over a quarter of its load is rejected),
pieces join through faces only (an edge is a hinge), and a band of 1.5 part voxels or a quarter
of the half side at each cut face, and of one part voxel round each load and hold, is not
judged. Every cube is solved a second time at a voxel 1.5 times finer (`check`, down to
0.05 mm): the cube is used only when the two figures agree within 10 % (`agree`), and then
gives the lower one. A cube that does not agree is listed but not used: the stress there
depends on the voxel (a sharp inside corner, a knife edge of the mesh, a cord on a corner), so
neither grid sizes it and the part-grid figure stands. The case keeps the lowest of the used
cube figures and the part-grid figure outside them; a second cube goes where the part grid
still governs. Each refined case carries `coarse_safety_factor`, `refine_note` and
`submodels[]` (centre, fine voxel, wall, both figures, `converged`) in its part report.

Tests (`generative/tests/stress_loads.rs`): a 1.2 mm strip on 0.6 mm voxels bent by a pure
moment: the part grid gives SF 2.69, the beam 1.33, the cube 1.28 at 0.12 mm and 1.20 at
0.075 mm (6 % apart, used). The strip pressed at its middle by a cord-sized patch inside the
cube: no cube falls far under the beam (the band round the load). A torque on a lopsided target
puts no net force on the part.

## Critical distance (notch-insensitive judgement)

The voxel peak at a sharp inside corner or the root of a notch grows without bound as the voxel
shrinks (a singular elastic field), so a part's SF there says more about the voxel than about
the part. Since 2026-11-30 every case is judged by the theory of critical distances, point
method (Taylor 2007, The Theory of Critical Distances; Susmel and Taylor): the index that
judges a hot spot is the linear-elastic index at L / 2 under the surface, with

    L = (1 / pi) (K_Ic / sigma_0)^2

and sigma_0 the in-layer strength (for a printed polymer that stays near linear to failure,
sigma_0 = UTS, Ahmed and Susmel 2018, Fatigue Fract Eng Mater Struct 41(10) 2071-2098,
doi 10.1111/ffe.12746).

| Material | K_Ic MPa m^0.5 | sigma_0 MPa | L mm | Source |
|---|---|---|---|---|
| PETG | 1.9 | 45 | 0.57 | printed PETG 1.81 to 2.09 MPa m^0.5, Polymers 11 (2019) 1220 (PMC6680790) |
| PLA+ | 3.7 | 52 | 1.6 | Ahmed and Susmel 2018 fit L = 4.6 mm on printed PLA (sigma_0 = UTS 42.9 MPa, so K_Ic 5.2); 3.7 keeps L shorter, closer to the peak, on the safe side |
| TPU 95A | - | - | 0 | no TCD: the pads are a strain screen, judged at the voxel peak |

How it is read (`tcd_point` in `generative/src/solid/stress.rs`): every judged element on the
surface is read at depth d along the path into the body (an oblique path stops at half the
material it crosses), among the 26 lattice directions and
the geometric inward normal, where the index has fallen most (the notch bisector at a notch,
through the wall in bending, the radius at a hole; along a notch's tip line the index does not
fall, so that line is never taken). The index is interpolated between solid element centres.
d = L / 2, or an eighth of the wall across the surface (along the geometric inward normal) when
that wall is thinner than 4 L, so a
thin wall in plain bending keeps at least three quarters of its surface stress: the TCD is
calibrated on bodies thicker than L, and the relief it would give a smooth bent wall is capped
at 4 / 3. An element deeper than L / 2 is read at its centre. The case SF is the lowest over
all of these. In a refined case the cubes are judged the same way, and the part grid outside
them too.

Both figures are reported: `safety_factor` (judged, by critical distance) and
`peak_safety_factor` with `peak_at` (the worst voxel, for information), plus
`critical_distance` (L, mm; 0 when judged at the peak). `results.json` carries both per case
and `min_primary_peak_safety_factor` per part, `candidate/table.md` has a "Worst voxel
(primary)" column and each request line gives the worst voxel beside the judged SF.
`viaform-fea --no-tcd` (or `options.tcd: false`) judges the peak as before.

Tests (`generative/tests/stress_loads.rs`):

- a 40 x 12 x 4 bar with a 60 deg V notch 4 mm deep pulled at 400 N (L = 1 mm) at voxels 0.25,
  0.18 and 0.12 mm: the voxel peak SF falls with the voxel (1.02, 0.87, 0.76) and the TCD SF
  does not (1.95, 1.91, 1.94, within 2 %);
- a 60 x 40 x 1 plate with a 12 mm hole (d / w 0.3, Heywood Kt 2.34) pulled at 600 N, L 0.57 mm,
  voxel 0.15 mm: the voxel peak reads 17 % under Kt sigma_net (a staircase circle), and the TCD
  over the peak follows Kirsch's decay from h / 2 to L / 2 within 10 % (0.85 against 0.93; the
  edge voxels of the staircase read a few per cent over the field one voxel in). The TCD
  index is 22 % under Kirsch's decayed Kt sigma_net, the same under-read as the peak;
- a 1.2 mm strip bent as a cantilever (L 0.57 mm, so the wall is under 4 L), voxel 0.1 mm: the
  TCD over the peak is 0.80, the linear bending profile gives 0.82 (the point at t / 8).

## Critical distance on a92a2dc6 (primary cases under SF 2 only)

The 176 primary cases under SF 2 on a92a2dc6 (25 entries) were solved again with the critical
distance, same snapshot, same params (`tcd_a92a2dc6.json`: before, worst voxel, TCD per case).
174 stay under SF 2 (24 entries); 2 pass: elbow_cap screw preload (1.68 before, 3.15 by TCD in
a 0.26 mm cube) and one little_proximal case (1.59 to 2.08).

Why so few move: on the part grid the voxel (0.3 to 0.8 mm) is coarser than L / 2 (0.29 mm for
PETG), so the TCD point lies inside the surface voxel and the figure is the peak. The TCD acts
in the thin-wall cubes (0.10 to 0.15 mm), where it makes some converge that did not
(thumb_metacarpal epl 0.42 coarse to 0.18 fine, little_middle 0.96 to 0.62, palm 0.22, spool_wrist
1.83): there the fine figure is lower, a real thin wall, not a voxel artefact.

Real part defects (resolved wall of 6 voxels or more, or a converged cube), worst first:
thumb_metacarpal 0.18 (epl site), palm 0.22, the four proximal phalanges 0.38 to 0.53 and
thumb_proximal 0.54 (fdp/epl site, 8 mm walls), the distal phalanges 0.54 to 0.58 (fdp end),
little_middle 0.62, carpus 0.86, thumb_trapezium 1.05, spool_wrist 1.83; wrist_skin 0.64 is TPU
(strain screen). Still unresolved (the cubes do not agree even by TCD: a contact or a screw
thread): forearm_frame_elbow 0.036 (set screw), the frame joint and forearm_frame (0.07, at the
opp_opponens site), thumb_distal, middle_middle, index_middle, ring_middle, forearm_sleeve.

## Run of 2026-11-30 on the CAD CANDIDATE a92a2dc6 (final, against 7e0462dd)

Input: `assembly.json` sha256
`a92a2dc653f7c1bf4ff89d05ba3c76b2ed56448c9ba585ca44bbf4cc34cdd8fc` (commit a668660). The whole
FEA ran on e4c3ee5b (commit 10f005b); a92a2dc6 differs from it only in `thumb_proximal.stl` and
`thumb_proximal_pad.stl` (sha256 of every STL compared) and in the FPL route, so those two parts
ran again on a92a2dc6; every other part was checked at a coarse grid on both exports (same
inferred loads, same figures) and keeps its e4c3ee5b report. Tool fixes during this run (commits
50787c9, c031f79, tests in `stress.rs` and `stress_loads.rs`): a load that lands on held nodes
only is ill posed (it read SF 999 and passed), and a set screw (ISO 4026) has no head: its
thread is pulled back and the face it bears out of is held (it was a 300 N head footprint on
the boss rim). The parts with set screws or a seat under a hold (forearm_frame, the joint,
forearm_frame_elbow, elbow_cap, forearm_sleeve_elbow) ran again with them. No load magnitude
changed. Rerun: `docs/handkit/fea/tools/run.sh` on the export (see "Rerun").

Result, 7e0462dd (previous section, same tool but the two fixes) / a92a2dc6: entries under SF 2
40 / 40 of 44, primary 24 / 25, ill posed 7 / 13 (forearm_sleeve_elbow is not judged: its
countersunk M2.5 seats sit under the contact hold with the frame elbow, and its press fixture
finds no surface; GAPS.md). Passing: spool_single 3.02, spool_loop 2.32, little_middle_pad 5.27
(forearm_sleeve_elbow passed at 2.31 on 7e0462dd). Changes: elbow_cap drop 0.36 to 0.15 (the
round cap), forearm_frame_elbow 0.12 to 0.04 (the set screw lock now loads its 2.2 mm of thread),
thumb_proximal 0.38 to 0.37 (ball) with primary 0.54, forearm_frame 0.13 to 0.015 and the joint
0.13 to 0.021 at the opp_reposition idler and lane end (the same points read 0.028 and 0.024 on
7e0462dd without converging: a singular cord corner, not a CAD regression), forearm_sleeve
0.25 to 1.13 (its bore 5 cube no longer agrees, the part grid stands).

The opp_opponens idler (judged by hand): its 3 x 3.2 mm dowel is placed in `assembly.json` on
the idler's centre, between the two clevis cheeks, so it rings no wall and the tool skips its
207 N on the frame. Moved 2 mm into the far cheek (1.5 mm engaged, a copy of the export), the
cheek reads SF 0.21 under the force alone; the 2 mm overhang adds about 410 N mm, an edge
pressure near 400 MPa on PETG. The dowel itself sees 156 MPa. Request 1 of `cad_requests.md`:
the pin through both cheeks again.

Weakest stiff entries on a92a2dc6: forearm_frame 0.015, the frame joint 0.021,
forearm_frame_elbow 0.036 (set screw boss), palm 0.11 (little_abd across), elbow_cap 0.15
(drop); then thumb_metacarpal 0.16. 143 cases went to cubes (229 cubes, 40 agree within 10 %).

## Run of 2026-11-30 on the CAD CANDIDATE 7e0462dd (FEA tool fixes, same CAD)

Input: the same export as the next section (`assembly.json` sha256 `7e0462dd`), binary at
commit 932dc9d, `docs/handkit/fea/tools/run.sh` with `handkit_params.json` `options.refine`
(wall 6 voxels, below SF 3, check on, agree 10 %). Only the tool changed, so this run says how
much of the previous figures came from the tool. Fixes, each with a test in
`generative/tests/stress_loads.rs` or `stress_auto` unit tests:

- `carried_by`: a joint carried by a pin loads that pin's bore, not the joint's own bore (palm
  little_abd across: 0.03 to 0.11; the "along" case is now ill posed: no wall faces the load).
- Screw head seat: the preload is reacted on a ring round the hole on the clamped face, not on a
  notch or pocket beside it (forearm_sleeve_elbow 0.58 to 2.31, elbow_cap primary 0.65 to 3.29).
  The elbow cap M3 rings were this artifact: no CAD request.
- Thin walls: the force-driven cube of "Thin walls" above, with the convergence check.
- A torque is a pure couple about the centroid of the loaded nodes. Before, the per-node forces
  were taken about the target's axis point, which left a net force (43 N on the strip test) when
  the target was lopsided. The moment is unchanged, so no physical load changed: the tendon,
  pin, screw, ball and fall magnitudes are those of the previous runs.

Result: 40 of 44 entries under SF 2 in some case (before 41), 24 in a primary case (26), 7 ill
posed (8). Passing now: spool_single 3.02, spool_loop 2.32, little_middle_pad 5.27,
forearm_sleeve_elbow 2.31. 139 cases went to cubes (224 cubes): 31 cubes converged within 10 %,
30 cases take a fine figure, 109 keep the part-grid figure because their cubes do not converge
(the fine figure keeps falling at 0.1 to 0.05 mm: cords on 1 mm edge radii, ball patches, inside
corners, mesh slivers; a singularity, so the part-grid figure there is not conservative, see
GAPS.md). The fine figures that converged lowered: forearm_frame_elbow 0.32 to 0.12 (tab_adductor
lane), index_middle 0.44 to 0.21, palm fdp_index primary 0.54 to 0.22, thumb_metacarpal
across 0.34 to 0.16, forearm_sleeve bore 5 along 1.07 to 0.25, little_middle 0.46 to 0.27.
Weakest stiff entries: palm 0.11 (little_abd via pin_little_mcp across), forearm_frame_elbow
0.12 (tab_adductor lane), forearm_frame 0.13 (opp_reposition lane end), frame joint 0.13
(fdp_ring lane end), thumb_metacarpal 0.16 (thumb_mcp across).

## Run of 2026-11-29 on the CAD CANDIDATE 7e0462dd (after the dc53ed5a requests)

Input: `assembly.json` sha256
`7e0462dd4bfbd33219c7a5ce5f567e490d26bbf871b505aea738e25b9731b727` (commit 0d7dbb0), parts read
from a copy of that export. The CAD changed on the dc53ed5a requests (see `cad_requests.md`, "The
six requests"): cord edge seats on the proximal phalanges and the thumb, elbow cap boss rings,
a 5 mm frame lane plate, a lane clip at `fdp_little_lane_bend`, OD 12.7 tapped flange bosses,
`carried_by` on the finger abduction joints. Tendon routes and rest lengths are unchanged.
Binary at commit 29982f2 (same load model as dc53ed5a). The parts ran on 3fbbd979, an export
identical to 7e0462dd except for the middle phalanges and the palm; those five ran again on
7e0462dd (their STLs equal dc53ed5a's and so do their figures). Every other STL and its
assembly entry is byte-identical between the two exports, and the solver gives identical
figures on identical input (checked on five parts across two exports).
`candidate/results.json` is rebuilt from the per-part reports.

Result: 41 of 44 entries under SF 2 in some case (dc53ed5a: 41), 26 in a primary case (26).
8 cases are ill posed (11): the four fdp_little cases on the frame and the joint now find the
lane clip. Gains: thumb_proximal primary 0.53 to 0.65, little_proximal 0.41 to 0.43,
elbow_cap drop 0.33 to 0.36. The weakest stiff entries: palm 0.03 (little_abd across, see
request 3), frame joint 0.13 and forearm_frame 0.14 (lane ends), middle_distal 0.22 and
little_distal 0.27 (tennis ball). The frame's lane-end cases move by a factor of two with a
one-voxel shift of its grid (opp_opponens 0.24 on c5098ade, 0.14 here, same lane plate): walls
of 1.0 to 1.8 mm at a 0.77 mm voxel; read them as unresolved, not as a regression.

## Run of 2026-11-29 on the CAD CANDIDATE dc53ed5a (contact at every site)

Input: `assembly.json` sha256
`dc53ed5ab964f8cd6560f723a9dcac007271654643e695c511865135b5590613` (commit 57254c1, the
forearm reshaped on 13 stations, separate frame liner, elbow race 33.5 mm), parts read from a
copy of that export. The CAD was not changed. Its `results.json`, `candidate/*` and the two
request files are superseded by the 7e0462dd run above. Binary
at commit 29982f2; `candidate/results.json` is rebuilt from the per-part reports (two
invocations).

Load model change since d420e8f4: no tendon site is a 1.5 mm patch any more. A site where the
cord bends is a pressure over the arc of a virtual drum tangent to both legs and touching the
real surface (its rim found by marching from the legs' corner along the resultant to the first
solid voxel; a rounded lip gives its own radius, a sharp edge the cord's radius, 1 mm); a
tendon end is its knot on a patch of the cord width (2 mm). Test: a 90 deg bend over a rounded
beam end finds the 5 mm radius and loads it as the explicit arc does
(`generative/tests/stress_loads.rs`). Of 125 bend sites in the home pose, 60 read the 1 mm
floor: their edge is sharp where the cord turns.

Result: 41 of 44 entries under SF 2 in some case (d420e8f4: 42), 26 in a primary case (27).
spool_single (3.02), spool_loop (2.32) and little_middle_pad (5.27) pass. 11 cases are ill
posed; two of them are fdp_little cases on the frame, whose `fdp_little_lane_bend` site has no
surface within 10 mm (the cord is in air there).

Worst primary SF, d420e8f4 then dc53ed5a: frame joint 0.27 / 0.20 (fdp_ring lane end),
forearm_frame 0.19 / 0.21 (flange screw preload), thumb_metacarpal 0.31 / 0.31,
forearm_frame_elbow 0.52 / 0.32 (tab_adductor lane), middle_middle 0.47 / 0.32 (A4_out),
middle_proximal 0.73 / 0.38, index_proximal 0.43 / 0.39, ring_middle 0.49 / 0.40. The phalanges
drop because their pulley entries and exits are sharp; elbow_cap rises 0.19 / 0.70 (its bosses
in this export). The opp_opponens idler is now held by the frame's clevis cheeks.

## Run of 2026-11-29 on the CAD CANDIDATE d420e8f4 (load model VF-4)

Input: `assembly.json` sha256
`d420e8f43aff0cb6379849149ad55ad3bb748862f1f238be48bb9df650862642`, read from a copy of that
export (its `checks.json`, `tendons.json` and README match the committed CANDIDATE). The CAD was
not changed. Its figures are superseded by the dc53ed5a run above; at the time
`candidate/requests.md` and `cad_requests.md` still described the 513c681e run.

What changed in the load model (generic, `docs/generative/STRESS.md`, tests in
`generative/tests/stress_loads.rs`):
- A tendon on a drum is a pressure T/(r w) over its arc of contact on the real surface (w = cord
  width, 2 mm), no longer a 1.5 mm patch at the side site off the surface. Beam check: within
  7 % of beam theory.
- A tendon on a bought pin is a cosine bearing on the bores that hold the pin (check: within 5 %
  of the bearing estimate F/(d t)). A pin the part does not ring is noted `skipped` on it.
- No load or hold falls back to the nearest node: one that finds no surface fails its case as ill
  posed ("a load has no place on the part").
- A screw preload is reacted on the clamped face or the head footprint, not on the pins.

Runs: the parts at commit d8cf5f2; carpus, forearm_frame_elbow and thumb_metacarpal again at
f6ed3bb (same figures); spool_loop, palm, forearm_frame and the frame joint at 7ecb2d5 (a pin
that only passes by a part, such as the opponens idler beside spool_loop and forearm_frame, no
longer loads it). `candidate/results.json` is rebuilt from the per-part reports in the CLI's
format, since the run was done in parts.

Result: 42 of 44 entries (43 parts and the frame joint) are under SF 2 in some case (before: 43);
27 in a primary case (before: 27). wrist_skin (2.94) and little_middle_pad (5.27) pass. 9 cases
are ill posed and not judged: forearm_frame wrist_flex bearing along and across and the joint's
wrist_flex along (no bore wall faces the pin), palm thumb_cmc_abd along and across and
little_abd along, middle and ring middle phalanges DIP across, forearm_sleeve_elbow press (its
fixture finds no surface).

Worst primary SF (before: 513c681e; old model: the 2026-11-28 model on this CAD):

| Part | Before | Old model | VF-4 | Governing case |
|---|---|---|---|---|
| elbow_cap | 0.13 | - | 0.19 | screw_elbow_cap_4 preload |
| forearm_frame | 0.09 | 0.17 | 0.19 | tendon opp_opponens 139 N |
| frame joint | 0.09 | - | 0.27 | tendon fpl 131 N |
| thumb_metacarpal | 0.26 | 0.26 | 0.31 | tendon fpl 131 N |
| little_distal | 0.41 | 0.41 | 0.41 | tendon fdp_little 131 N |
| index_proximal | 0.24 | 0.46 | 0.43 | tendon edc 35 N |
| middle_middle | 0.47 | 0.47 | 0.47 | tendon fdp_middle 131 N |
| palm | 0.45 | 0.30 | 0.49 | tendon opp_opponens 139 N |

Up from before: carpus 0.31 to 0.70, thumb_trapezium 0.32 to 0.85, middle_proximal 0.24 to
0.73, forearm_frame_elbow 0.25 to 0.52, forearm_sleeve_elbow 0.40 to 0.67, thumb_distal 0.34 to
0.57. Down: the distal phalanges (index 0.79 to 0.58, middle 0.74 to 0.55, ring 0.65 to 0.54),
where the DIP drum is now a 2 mm wide pressure band instead of a patch spread by the side site.

Still under 2, and why: the plain tendon sites (lane ends, pulley mouths, insertions) are still
1.5 mm patches carrying up to 184 N (forearm_frame opp_opponens lane end, 238 MPa); the elbow cap
M3 bosses under a 300 N preload; the TPU pads under the 150 g ball and the falls (impact cases,
a strain screen); palm little_abd bearing across (0.03, bending).

## Run of 2026-11-28 on the CAD CANDIDATE

Input: `docs/handkit/cad/CANDIDATE`, `assembly.json` sha256
`513c681e0c3c124478ed2d465c3487d9450f1cbbc707ae664326cf80db2dbf47` (checked before the run and
again after it; the run read a copy of that file and its `parts/` taken once the sha256 matched).
Not FROZEN: rerun when `docs/handkit/cad/FROZEN` appears. Every figure from the earlier
CANDIDATE (100a572f) is dropped.

This export: forearm 317 mm with row D at the elbow, TAB on its dorsal slot (row C is FPL and OPP
only), frame and sleeve split at hand z -215 for the 256 mm bed (four pieces: `forearm_frame`,
`forearm_frame_elbow`, `forearm_sleeve`, `forearm_sleeve_elbow`), palm pad rebuilt, palmar TPU
pads on the proximal and middle phalanges and the thumb proximal.

Model: voxels of 0.30 to 0.91 mm (about 250,000 per part), PETG / TPU 85A / TPU 95A with FDM
layer anisotropy, 1.2 mm solid skin over 15 % PETG infill, tip pads 20 % and palm pad 12 % gyroid,
spools solid, linear elastic. Sprung flexors (FDP, FPL) pull 131 N at impact: 12.5 N/mm series
spring, 5 N preload, 5.5 mm travel to its hard stop at 74 N, tendon peak 131 N (source: the CAD
workstream's spring spec in `assembly.json` and its GAPS line; the stop is what caps the peak).
Other motor tendons 138.8 N (SIL `impact_peak_tendon_n_sil`, actuator.json, no spring), wrist
tendons 128.6 N, ORL loops 69 N. 44 parts checked plus the frame joint, fit_coupon skipped.

Solver (generic, in ViaForm, see STRESS.md rules 1b, 1d, the well-posedness check and joint
pairs): every case holds the part's other seated joint pins; a part left on fewer than two pins
also holds its screw hole walls; pin, press and hit cases hold the tendon ends; a case still on
one hold adds its tendon sites, or in a tendon case the object the hand closes on. A pin whose
axis has no solid round it (it passes the part) is skipped; a joint whose axis runs along the
part is not a pin through it; pads and skins do not take bores as pins. A case that still turns
about one pin or one line of holds (more than 80 % of the field is that turn), or whose solve
does not converge, fails as ill posed.

Result: 43 of 44 parts are under SF 2 in some case, 27 in a primary case; only the wrist skin
(2.94) passes everything. 7 cases are ill posed and are not judged: palm thumb CMC pin along and
across (its remaining holds lie on one line), middle and ring middle phalanges DIP pin across
(one pin left, no tendon site), and the frame joint's two FDP index cases (near-singular, see
below; the same cases on `forearm_frame` alone solve, 0.13).

What the CAD expected and what came out:
- little_middle EDC: 4.37 (CAD: about 4.5). Confirmed.
- Elbow cap M6 bosses: the M6 insert (ball loading plug) 1.43 and its set screw
  `screw_elbow_cap_6` 1.85 (CAD: about 2.0; 1.99 and 1.67 on the earlier export). Close but under
  2. The inner M3 boss `screw_elbow_cap_1` (PRO unit mount) is at 0.13 and the 1 m drop at 0.09.
- Palm wrist pivot: the palm now hangs on `wrist_dev` (its wall held) and its primary minimum is
  0.45 (FDP index at the A1 mouth, 201 N, power grasp). Its lowest case, 0.02, is the little
  abduction pin pushed across (bending).

### Frame joint (forearm_frame on forearm_frame_elbow)

`joint_forearm_frame_on_forearm_frame_elbow`: the two frame halves as one body, the distal piece
on the elbow piece's 8 mm spigot, bonded. It carries every tendon pull of both halves at its
impact peak (131 / 138.8 / 128.6 N, the spring stop and SIL figures above, so the impact loads are
the tendon cases), the screw and insert preloads and the 20 N press. It is held at its elbow end
(rule 1b) and on the screw and insert hole walls of both halves (rule 1d). Voxel 0.91 mm,
249,111 elements.

- Primary minimum 0.09, `tendon fdp_middle 131 N`: the fdp_middle idler seat of the distal piece
  (194 N), as on `forearm_frame` alone (0.09). No tendon case peaks at the split: the worst
  tendon peaks sit 45 mm and more from the set screw plane.
- Set screws of the joint: `screw_forearm_frame_elbow_4` 0.43, `screw_forearm_frame_elbow_3`
  0.61 (300 N preload) in the joined body; 0.30 and 0.25 on the elbow piece alone, where the
  1.6 mm liner bends 22 mm with no spigot inside it.
- Joining moves some peaks: EDC 0.12 (0.22 on the distal piece alone), WFX extensor 0.14 (0.20),
  fdp_little 0.49 (1.27): the elbow end is now the support, so the bending moment at the
  distal piece's row C and D sites grows.
- Two cases ill posed: `tendon fdp_index 131 N` (home, power grasp), near-singular stiffness
  (the solve does not converge; at 0.91 mm the body has 5 pieces and 21 mm3 left out, a thin
  wall at the fdp_index idler is the likely cause). On the distal piece alone at 0.79 mm
  the same pull gives 0.13.
- Not modelled: the spigot clearance, slip of the set screws, the shear the set screws carry. The
  joint figures are for the frame material at the spigot, not for the screws holding it; a keyed
  or bolted flange would make that a material question only.

### Primary safety factor per part (the loads the hand really puts on the part)

| Part | Material | Primary SF | Governing primary case | Mode, where (mm, print frame) | Largest load in that case | Max disp. mm |
|---|---|---|---|---|---|---|
| joint_forearm_frame_on_forearm_frame_elbow | PETG | 0.09 | tendon fdp_middle 131 N (home) | in-layer, (107, 101, 108) | fdp_middle_idler 194 N | 15.08 |
| forearm_frame | PETG | 0.09 | tendon fdp_middle 131 N (home) | in-layer, (107, 101, 108) | fdp_middle_idler 194 N | 16.77 |
| elbow_cap | PETG | 0.13 | screw_elbow_cap_1 preload | in-layer, (128, 129, 103) | 300 N preload | 1.42 |
| index_proximal | PETG | 0.24 | tendon edc 35 N (power_grasp) | in-layer, (136, 108, 9) | hood_arc 39 N | 2.16 |
| middle_proximal | PETG | 0.24 | tendon edc 35 N (power_grasp) | in-layer, (136, 106, 10) | hood_arc 40 N | 2.51 |
| forearm_frame_elbow | PETG | 0.25 | screw_forearm_frame_elbow_3 preload | in-layer, (107, 153, 35) | 300 N preload | 22.10 |
| thumb_metacarpal | PETG | 0.26 | tendon fpl 131 N (home) | in-layer, (120, 109, 12) | CMC_palmar 55 N | 2.07 |
| carpus | PETG | 0.31 | tendon epl 139 N (power_grasp) | in-layer, (139, 145, 6) | dorsal_carpal_rod 106 N | 0.50 |
| thumb_trapezium | PETG | 0.32 | tendon tab_adductor 139 N (power_grasp) | in-layer, (122, 131, 14) | tab_drum 233 N | 0.41 |
| thumb_distal | PETG | 0.34 | tendon epl 139 N (power_grasp) | in-layer, (135, 120, 10) | IP_dorsal_drum 197 N | 0.74 |
| forearm_sleeve_elbow | PETG | 0.40 | screw_forearm_sleeve_elbow_2 preload | in-layer, (128, 84, 7) | 300 N preload | 0.31 |
| little_distal | PETG | 0.41 | tendon fdp_little 131 N (home) | in-layer, (125, 130, 7) | insertion 131 N | 0.18 |
| palm | PETG | 0.45 | tendon fdp_index 131 N (power_grasp) | in-layer, (138, 150, 3) | A1_mouth 201 N | 6.19 |
| middle_middle | PETG | 0.47 | tendon fdp_middle 131 N (power_grasp) | interlayer, (121, 139, 14) | A4_out 162 N | 0.32 |
| ring_middle | PETG | 0.49 | tendon fdp_ring 131 N (power_grasp) | interlayer, (121, 138, 7) | A4_out 166 N | 0.25 |
| index_middle | PETG | 0.56 | tendon fdp_index 131 N (power_grasp) | interlayer, (121, 136, 7) | A4_out 158 N | 0.29 |
| little_proximal | PETG | 0.60 | tendon fdp_little 131 N (power_grasp) | in-layer, (126, 141, 9) | A2_out 186 N | 0.32 |
| thumb_proximal | PETG | 0.61 | tendon epl 139 N (power_grasp) | in-layer, (135, 114, 10) | MCP_dorsal 98 N | 0.16 |
| little_middle | PETG | 0.63 | tendon fdp_little 131 N (power_grasp) | interlayer, (121, 134, 12) | A4_out 151 N | 0.25 |
| ring_distal | PETG | 0.65 | tendon fdp_ring 131 N (home) | in-layer, (125, 128, 8) | insertion 131 N | 0.13 |
| middle_distal | PETG | 0.74 | tendon fdp_middle 131 N (power_grasp) | in-layer, (121, 121, 9) | DIP_palmar 222 N | 0.16 |
| ring_proximal | PETG | 0.77 | tendon fdp_ring 131 N (power_grasp) | in-layer, (123, 148, 10) | A2_out 186 N | 3.00 |
| index_distal | PETG | 0.79 | tendon fdp_index 131 N (power_grasp) | in-layer, (121, 122, 9) | DIP_palmar 218 N | 0.15 |
| spool_wrist | PETG | 1.67 | tendon wfx_flexor 129 N (home) | in-layer, (130, 122, 4) | wfx_flexor_spool 129 N | 0.09 |
| spool_loop | PETG | 1.74 | tendon opp_reposition 139 N (home) | in-layer, (122, 134, 4) | opp_reposition_spool 139 N | 0.07 |
| forearm_sleeve | PETG | 1.84 | bore 2 bearing along | interlayer, (139, 163, 86) | bore 2 91 N | 0.23 |
| spool_single | PETG | 1.97 | tendon fdp_index 131 N (home) | in-layer, (120, 130, 4) | fdp_index_spool 131 N | 0.05 |
| index_tip_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| index_proximal_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| index_middle_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| middle_tip_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| middle_proximal_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| middle_middle_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| ring_tip_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| ring_proximal_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| ring_middle_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| little_tip_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| little_proximal_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| little_middle_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| thumb_tip_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| thenar_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| thumb_proximal_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| palm_pad | TPU 85A | - | no primary case (pad or skin) | - | - | - |
| wrist_skin | TPU 95A | - | no primary case (pad or skin) | - | - | - |

At the electronics design load of 170 N (fw-core, the 2 x rotor-inertia SIL peak) every sprung
flexor case scales by 131 / 170: a part keeps SF 2 at 170 N only with SF 2.6 here. No printed
part reaches that in its FDP or FPL cases.

### All cases

| Part | Material | Min SF (all cases) | Governing case | Min SF (primary) | Voxel mm | Fill |
|---|---|---|---|---|---|---|
| palm | PETG | 0.02 | little_abd bearing across | 0.45 | 0.56 | 1.00 |
| palm_pad | TPU 85A | 0.05 | ball 150 g 9 m/s | - | 0.51 | 1.00 |
| ring_proximal_pad | TPU 85A | 0.06 | ball 150 g 9 m/s | - | 0.30 | 1.00 |
| joint_forearm_frame_on_forearm_frame_elbow | PETG | 0.09 | tendon fdp_middle 131 N (home) | 0.09 | 0.91 | 1.00 |
| elbow_cap | PETG | 0.09 | drop 1 m on the elbow cap | 0.13 | 0.80 | 1.01 |
| forearm_frame | PETG | 0.09 | tendon fdp_middle 131 N (home) | 0.09 | 0.79 | 1.00 |
| thenar_pad | TPU 85A | 0.11 | ball 150 g 9 m/s | - | 0.30 | 1.00 |
| middle_proximal_pad | TPU 85A | 0.14 | ball 150 g 9 m/s | - | 0.30 | 1.00 |
| index_proximal_pad | TPU 85A | 0.14 | ball 150 g 9 m/s | - | 0.30 | 1.00 |
| little_proximal_pad | TPU 85A | 0.18 | ball 150 g 9 m/s | - | 0.30 | 1.00 |
| thumb_proximal_pad | TPU 85A | 0.19 | ball 150 g 9 m/s | - | 0.30 | 1.01 |
| middle_distal | PETG | 0.22 | ball tennis 58 g 9 m/s | 0.74 | 0.30 | 0.99 |
| index_proximal | PETG | 0.24 | tendon edc 35 N (power_grasp) | 0.24 | 0.34 | 0.99 |
| middle_proximal | PETG | 0.24 | tendon edc 35 N (power_grasp) | 0.24 | 0.35 | 1.00 |
| forearm_frame_elbow | PETG | 0.25 | screw_forearm_frame_elbow_3 preload | 0.25 | 0.63 | 1.00 |
| thumb_metacarpal | PETG | 0.26 | tendon fpl 131 N (home) | 0.26 | 0.37 | 1.00 |
| little_distal | PETG | 0.27 | ball tennis 58 g 9 m/s | 0.41 | 0.30 | 1.01 |
| middle_middle_pad | TPU 85A | 0.28 | ball tennis 58 g 9 m/s | - | 0.30 | 1.00 |
| ring_tip_pad | TPU 85A | 0.29 | fall 1 m on the fingertips | - | 0.30 | 1.02 |
| middle_middle | PETG | 0.29 | middle_dip bearing across | 0.47 | 0.30 | 1.01 |
| middle_tip_pad | TPU 85A | 0.30 | fall 1 m on the fingertips | - | 0.30 | 1.01 |
| index_distal | PETG | 0.31 | ball tennis 58 g 9 m/s | 0.79 | 0.30 | 0.99 |
| ring_distal | PETG | 0.31 | ball tennis 58 g 9 m/s | 0.65 | 0.30 | 1.00 |
| carpus | PETG | 0.31 | tendon epl 139 N (power_grasp) | 0.31 | 0.32 | 1.00 |
| thumb_trapezium | PETG | 0.32 | tendon tab_adductor 139 N (power_grasp) | 0.32 | 0.30 | 1.00 |
| thumb_distal | PETG | 0.32 | ball tennis 58 g 9 m/s | 0.34 | 0.30 | 1.00 |
| ring_middle | PETG | 0.37 | ring_dip bearing across | 0.49 | 0.30 | 1.01 |
| thumb_proximal | PETG | 0.37 | ball 150 g 9 m/s | 0.61 | 0.30 | 1.00 |
| index_middle | PETG | 0.40 | index_dip bearing across | 0.56 | 0.30 | 1.00 |
| forearm_sleeve_elbow | PETG | 0.40 | screw_forearm_sleeve_elbow_2 preload | 0.40 | 0.54 | 1.00 |
| ring_middle_pad | TPU 85A | 0.45 | ball tennis 58 g 9 m/s | - | 0.30 | 1.00 |
| index_tip_pad | TPU 85A | 0.50 | fall 1 m on the fingertips | - | 0.30 | 1.01 |
| little_tip_pad | TPU 85A | 0.51 | ball tennis 58 g 9 m/s | - | 0.30 | 0.99 |
| thumb_tip_pad | TPU 85A | 0.54 | ball tennis 58 g 9 m/s | - | 0.30 | 1.00 |
| little_middle | PETG | 0.56 | little_dip bearing across | 0.63 | 0.30 | 1.00 |
| little_proximal | PETG | 0.60 | tendon fdp_little 131 N (power_grasp) | 0.60 | 0.30 | 0.99 |
| index_middle_pad | TPU 85A | 0.67 | ball tennis 58 g 9 m/s | - | 0.30 | 1.00 |
| ring_proximal | PETG | 0.77 | tendon fdp_ring 131 N (power_grasp) | 0.77 | 0.33 | 1.00 |
| forearm_sleeve | PETG | 1.07 | bore 5 bearing across | 1.84 | 0.72 | 1.00 |
| spool_wrist | PETG | 1.67 | tendon wfx_flexor 129 N (home) | 1.67 | 0.30 | 0.96 |
| little_middle_pad | TPU 85A | 1.74 | ball tennis 58 g 9 m/s | - | 0.30 | 0.96 |
| spool_loop | PETG | 1.74 | tendon opp_reposition 139 N (home) | 1.74 | 0.30 | 0.97 |
| spool_single | PETG | 1.97 | tendon fdp_index 131 N (home) | 1.97 | 0.30 | 0.98 |
| wrist_skin | TPU 95A | 2.94 | press 20 N | - | 0.70 | 1.00 |
| fit_coupon | - | - | skipped: print test coupon, carries no load | - | - | - |

Case kinds:
- primary: a tendon at peak pull at every site it passes on the part, in the home and power grasp
  poses; a joint pin pushed along the part (128.6 N); screw and insert preload (300 N).
- bending: a joint pin pushed across the part and the 20 N press.
- impact: balls, drops and falls as quasi-static peak forces.

Bending and impact cases hold the part's other pins and tendon ends, but a load across a part is
still carried by bonded holds: a hand whose joints give would see less. The pads (TPU 85A) under
SF 2 are a strain screen, not a rejection: TPU 85A at 9 m/s ball impact is past its linear range.

What the numbers cannot tell (see `docs/handkit/GAPS.md`, FEA lines): no contact sliding, no
plasticity or TPU hyperelasticity, infill power laws not measured on HandKit prints, no dynamic
amplification, tendon sites loaded on a 1.5 mm patch (a wrap arc spreads them more: the site
peaks are the upper bound), thin features under two voxels (the forearm frame at 0.79 mm and the
frame joint at 0.91 mm), bonded joints (the frame spigot, the set screws).
