# prop5, 0.3 mm, 16 revolutions (2026-11-30): invalid, domain recirculation

Run of `docs/fluid/examples/prop5_vs_51466.json` with `cells_per_diameter=440 levels=5
revolutions=16 fwh=solid`, GPU refined, 16.0 M cells, 7 h 51 min. Stopped after prop5; the
Gemfan 51466 half was not run.

Thrust rises to about 2.4 N by revolution 9 or 10 and then collapses to 0.23 N by revolution 16
(power 40 W to 16 W). The averaged window (last 6.4 revolutions) gives 1.29 N and 28.6 W, flagged
`not_stationary` (power -24 % between halves). These numbers are not a hover result.

Cause, from the final mid-plane slice: the domain is 4 D across with the wake face 4 D below the
rotor, all faces `far_field` (anti-bounce-back pressure). The wake jet runs at -16 m/s 2 D below
the rotor, -6.7 m/s at 3 D and -1.3 to -1.9 m/s at the bottom face, which carries the highest
mean pressure (+0.38 Pa); flow rises at about +2.4 m/s near the side faces. The jet stagnates
before the outlet and recirculates into the rotor once the starting vortex reaches the face
(about revolution 9, consistent with a wake speed near 10 m/s).

Fix in progress: absorbing layers next to far-field and outlet faces, and a longer, wider
propeller bench domain.
