# viaform-spice

Simulateur de circuits SPICE autonome pour ViaForm (palier 3, « bibliothèques pro ...
simulation SPICE »). Écrit d'après les manuels publics et la littérature, voir
[CLEANROOM.md](CLEANROOM.md). Licence MIT OR Apache-2.0, pur Rust, sans `unsafe`.

## Ce qu'il sait faire

- **Netlist** SPICE courante : R, L, C, K, V, I, E, F, G, H, D, Q, M, X ; `.model`,
  `.subckt` (paramètres, imbrication), `.param` et expressions `{...}`, `.include`,
  `.options`, `.ic`, `.meas`. Erreurs avec fichier, ligne et colonne.
- **Analyses** : point de fonctionnement (Newton-Raphson avec limitation des jonctions,
  puis gmin stepping, puis source stepping), balayage DC, AC petit signal (dec, oct, lin),
  transitoire (trapèze ou Gear 2, pas adaptatif par erreur de troncature locale, points de
  rupture des sources PULSE, SIN, EXP, PWL), bruit (thermique et grenaille, densité de
  sortie et ramenée à l'entrée, totaux intégrés).
- **Modèles** : diode (Shockley, RS, capacités de jonction et de diffusion, claquage),
  bipolaire Gummel-Poon simplifié (Ebers-Moll aux valeurs par défaut), MOSFET niveau 1
  (Shichman-Hodges) avec capacités de Meyer et diodes de substrat.
- **Solveur** : LU creux maison, pivotage partiel à seuil, réel ou complexe.
- **Sorties** : traces JSON et CSV, mesures `.meas` (MAX, MIN, PP, AVG, RMS, INTEG, FIND AT,
  FIND WHEN, WHEN, TRIG/TARG pour temps de montée et retards).

## Utilisation

```sh
cargo run --release -- run examples/rc.cir --csv out_ --json out.json
cargo run --release -- parse examples/cmos_inverter.cir
cargo run --release -- command spice.run params.json
cargo run --release -- schema spice.run
```

Commandes JSON : `spice.parse`, `spice.run`, `spice.schema` (entrée vérifiée contre le
schéma publié). Côté Rust : `viaform_spice::run_text`, `run_file`, `parse_netlist`, `simulate`.

Exemples dans `examples/` : diviseur, RC, RLC, redresseur, amplificateur à émetteur commun,
inverseur CMOS, régulateur linéaire à zener.

## Tests

`cargo test` compare aux solutions analytiques : diviseur, sources commandées, RC en
transitoire (trapèze et Gear) et en AC (constante de temps, -3 dB, phase), RLC (fréquence de
résonance, facteur Q, réponse indicielle et dépassement), redresseur demi-onde, point de
repos bipolaire calculé à la main, seuil de l'inverseur CMOS, bruit kT/C, transformateur,
échelle RC de 2000 cellules, circuits difficiles (chaîne de diodes sous 1 kV, bascule
bipolaire forcée en gmin et source stepping, anneau de trois inverseurs).

## Limites

- Température : seule la tension thermique suit `.temp` ; IS, BV et VTO ne varient pas.
- MOSFET : niveau 1 seulement (un autre `LEVEL` est simulé en niveau 1 avec un avertissement).
- Gummel-Poon sans substrat, sans RB variable, sans effet de phase ; pas de bruit en 1/f.
- Pas de balayage `.dc` imbriqué, ni de sources B, interrupteurs, lignes de transmission,
  `.lib` à sections, `.four` ou `.control`.
- Le point de fonctionnement s'arrête dans `reltol` (1e-3 par défaut) : pour plus de
  précision, `.options reltol=1e-6`.
