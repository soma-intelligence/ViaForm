# Pad coupon drop test (proposal A, 2026-11-28)

Why: the sim catches 33.70 % held-out with the finger pads at a pad velocity factor of 0.35
against 32.05 % at the default (0.55 finger, 0.35 palm). Proposal A stays sim-only until a
printed coupon shows the factor is reachable. The factor is the pad's coefficient of
restitution divided by the bare base's, for the same ball and drop height (0.35 is about
12 % rebound resilience in energy, the human palm's soft tissue).

## Coupons

- 40 x 40 mm, 5.0 mm thick (the little tip pad is 5 mm over the PETG, the index 4.3).
- Same recipe as the tip pads: Bambu A1, 0.4 mm nozzle, 0.20 mm layers, 3 walls, 20 %
  gyroid, printed flat, in Bambu TPU 95A (the parts and slice.json since export e9cb6044:
  the A1 profile has no 85A preset). Print one more in Bambu TPU 90A, which has an A1
  preset, and say which spool each coupon used.
- Print three variants side by side on one plate, all 5 mm:
  1. the current recipe (20 % gyroid), the baseline;
  2. 10 % gyroid, 2 walls;
  3. foaming TPU if a spool is at hand (e.g. a lightweight foaming TPU printed hot), else skip.
- Label each coupon on its edge. Condition 24 h at room temperature before testing.

## Rig

- Base: a steel plate, granite tile or anvil of at least 2 kg on a concrete floor or a
  solid bench. The coupon sits flat on it, held by two strips of thin tape at the edges
  (no tape under the impact spot).
- Ball: a 20 mm steel bearing ball (about 33 g). Optional second run with the real
  test ball the sim throws.
- Drop from rest out of a release (fingers or a small electromagnet) at a marked height,
  measured from the coupon top to the ball bottom:
  - h0 = 500 mm (3.1 m/s) for every coupon;
  - h0 = 1000 mm (4.4 m/s) for the best coupon (catches impact at 3 to 9 m/s).
- Ruler or tape measure standing behind the drop line, in focus.

## Measure

Do 5 drops on each of 3 spots per coupon (15 drops), and 5 drops on the bare base.

Two ways, either is fine:

- Video: phone slow motion (240 fps), camera level with the expected rebound peak, 1 m
  away. Read the rebound peak height h1 against the ruler. e = sqrt(h1 / h0).
- Sound: record the first two impacts (phone voice memo, look at the waveform). With t the
  time between them, e = g t / (2 v0), v0 = sqrt(2 g h0), g = 9.81 m/s2. Best for low
  rebounds the video cannot read.

Pad factor = mean e on the coupon / mean e on the bare base. Report the mean and the spread
(min, max) for each coupon and height.

## Read the result

- Target: pad factor 0.35 or lower at 500 mm, and no more than 0.40 at 1000 mm.
- If a coupon reaches it: that recipe becomes the finger pad recipe, the CAD changes the
  pad print note and slice profile only (same parts, still 40 printed), and the sim keeps
  HK5_PAD_FINGER=0.35.
- If none does: proposal A stays out; the sim keeps 0.55 and the measured baseline replaces
  the 0.55 assumption (HK5_PAD_FINGER = measured factor).
- Also note if the ball dents or marks the coupon, and if the coupon bottoms out (a sharp
  click on the sound track).
