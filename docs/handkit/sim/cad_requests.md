# CAD requests from the simulation workstream (R5)

Append only. Each item: what the sim measured, the number, what the CAD should change and why.
The sim model is handkit/sim/py/hk5 (MuJoCo 4.0.1), built on the R5 placeholders until
docs/handkit/cad/FROZEN and the R5 tendon routing exist; the actuator numbers come from
handkit/actuator.json (electronics workstream, 2026-11-27).

## 2026-11-27

1. **The palm has no seat for the ball.** Depth map of a 70 mm ball pushed into the
   preshaped hand along the palm normal (hk5/seat.py, palm frame, z distal from the wrist
   joint, y palmar): with the thumb out of the way the ball reaches the palm (ball centre 50
   to 57 mm in front of the palm frame) only at the heel, z = 10 to 20 mm; from z = 30 to 70 mm
   the preshaped fingers stop it 108 to 144 mm out. With the thumb opposed, the thumb covers
   the radial half of the palm (x <= -10 mm) at 51 to 55 mm. Every first contact is a single
   pad (palm centre, a phalanx, or the heel edge), and with the forearm upright the ball then
   rolls down the flat palm toward the wrist: in 24 held-out throws, 9 had the ball touch the
   forearm (`forearm_distal`). Tested what-if (hk5/model.py `palm_cup`, env HK5_CUP): eminences
   and the distal ridge 8 or 12 mm proud plus a heel ridge, controller NOT retuned: the catch
   rate fell from 39 % to 24 % and 15 % (150 full-envelope throws each), because the proud
   ridges are now the first contact and rebound the ball before the fingers close. So a cup
   alone is not the answer in this model; what the traces show instead is item 7. Ask: keep
   the palm flat until the sim has a retuned cup result; give the CAD a 3 to 5 mm hollow at
   most (human palm with the thumb relaxed) and make the eminences soft (item 3).
2. **Pad thickness against the 9 m/s, 150 g ball.** Ball on a fixed 6 mm palm pad (TPU at an
   effective 4 MPa, 50 % strain allowed = 3 mm), MuJoCo and viaform-phys agree within 4 %
   (median) on the peak compression for 57 g and 150 g balls: 150 g at 9 m/s on a 35 mm
   radius ball compresses 4.0 mm, a 57 g, 20 mm radius ball at 9 m/s 3.8 mm; 8 of 81 cases
   exceed the allowance in phys, 7 in MuJoCo (docs/handkit/sim/r5/crosscheck.json). The
   finger pads (4 mm, 2 mm allowed) are thinner still. Ask: palm pads at least 9 mm (4.5 mm
   allowed) or a progressive two-layer pad (soft 4 mm gyroid over a stiffer 5 mm layer), and
   finger pads at least 5 mm at the distal and middle phalanges.
3. **Rebound of the pads.** TPU 95A has about 50 % rebound resilience (velocity factor 0.71),
   which does not kill the rebound as SPEC 4T asks. The sim assumes a lossy palm layer
   (velocity factor 0.35, viscoelastic PU or TPU foam) and 0.55 on the finger pads. Lowering
   the palm factor to 0.2 did not raise the catch rate (easy throws 71 % to 67 %, full 29 % to
   31 %, 280 throws each, within noise): the escapes are not set by the palm pad's energy
   return alone (the fingers' own impact and the closure kick the ball, item 7). Ask: keep a
   lossy palm layer in the BOM (it costs nothing in the sim), and make the finger pads lossy
   too (finger pads take most first contacts in the failed throws).
4. **PIP extension spring with preload.** Without it, a single FDP tendon curls the finger
   distal-first (light distal links accelerate first) into a claw above the ball; with a
   preloaded TPU spring at the PIP (0.12 N m/rad, 45 deg preload, about 0.09 N m holding the
   PIP straight) the finger closes MCP first and wraps (oracle throws: 4 of 4 caught at the
   best setting against at most 3 of 4 without, same throws and grid). Ask: a TPU leaf or torsion spring at each PIP
   (dorsal side), 0.10 to 0.15 N m/rad with about 45 deg of preload.
5. **Thumb base in the ball's path.** At opposition the thumb metacarpal and proximal phalanx
   stand 30 to 35 mm in front of the radial half of the palm (item 1, opp = 1). A ball aimed
   at the palm centre lands on the thumb first. Ask: thumb CMC 10 to 15 mm more proximal and
   ulnar (inside the thenar eminence), so the opposed thumb wraps under the ball instead of
   standing in front of the palm.
6. **Friction.** Not a request, a finding: the first R5 runs had frictionless hand pads (a
   priority bug in the sim's contact setup, fixed). Every grasp failed until the pads had the
   ball-pad friction; the pad material's friction matters as much as the force. Keep the TPU
   pad surface unpolished (mu 0.8 to 1.2 against the ball materials).
7. **The closing fingers kick the ball; slow fingers let it bounce out.** Bounce is the main
   failure (75 of 150 full-envelope throws with the easy-stage parameters, 39 % caught). A
   closure trace of a 2.4 m/s ball shows the R5 flexors at full force (80 N, 3.1 m/s tendon)
   hitting the ball and sending it away at up to 5 m/s, faster than it came. Limiting the
   flexor tendon speed (`vclose`, hk5/catch.py) does not fix it: 0.2 m/s gives 4 %, 0.4 m/s
   19 %, 0.8 m/s 29 %, 1.5 m/s 29 % (280 throws each, pooled): a finger slow enough not to
   kick arrives after the pad rebound (contact lasts 3 to 8 ms) has already sent the ball
   off the flat palm. A human hand avoids both because the palm is a soft, deep cup that
   holds the ball for tens of ms with almost no rebound, so the fingers can close at a
   moderate speed. Finger pad what-if: finger pad velocity factor 0.3 instead of 0.55 gave
   39 % against 39 % (150 throws), so the finger pad alone is not the lever either. Ask, in
   order: (a) a palm surface that absorbs the arrival, not just a lossy skin: 10 to 15 mm of
   soft foam (about 0.1 to 0.3 MPa, velocity factor 0.2 or less) over the palm centre and the
   proximal phalanges, so the contact lasts 20 ms or more; (b) the 3 to 5 mm hollow of item 1
   under that foam; (c) thumb CMC as in item 5. The sim will re-run with these when the CAD
   gives the pad stack; until then the 95 % catch rate is out of reach in this model, and
   this item is the physical reason.

## 2026-11-27, after the R5 CAD (assembly.json handkit-assembly/r5, tendons.json) landed

Items 1 to 7 were measured on the sim's placeholder hand before the R5 CAD appeared at 10:24;
the sim now reads the R5 joint frames, limits and link masses (thumb chain palm -> thumb_cmc
(abduction, passive) -> thumb_metacarpal (CMC flexion)), and its numbers are re-run on it.

8. **The R5 thumb stands 100 mm in front of the palm at home.** With every joint at 0 (the
   CAD home pose) the thumb tip is at x 32, y -101, z 89 mm in the palm frame (y palmar,
   palm pad face at y -15); at CMC flexion -15 deg (full reposition) it is still at y -109,
   x 49. Over CMC flexion -15..60 the tip sweeps x 49 to -39 at y -109 to -27: there is no
   pose where the thumb lies beside the palm, out of the way. The metacarpal and proximal
   phalanx cross the ball's path for every ball over about 70 mm aimed at the palm centre.
   The same e1 controller parameters catch 23 % (40 slow throws, cell D 40-60 mm) against
   71 % on the placeholder thumb. In 30 slow easy-stage throws on the R5 model, 22 failed
   (21 bounces); the thumb (metacarpal or proximal phalanx) touched the ball in 19 of the
   22, and the ball never reached the palm centre pad in any of them. The CAD's own
   opposition and ball_contact checks are red.
   Ask: a CMC reposition range that brings the thumb into the palm plane (human thumb at
   rest lies about 20 to 30 mm palmar of the index metacarpal, not 100 mm), that is CMC
   flexion limit to about -45 deg or a CMC abduction range of about 0 to 60 deg like the
   pass-14 joint, with the OPP reposition strand able to hold it there.
   Sim what-if (HK5_THUMB_REP_DEG=-45, controller not retuned): 20 % and 17 % on the same
   throws, no gain yet; the retuned result follows in the README once the R5 training
   run ends.
