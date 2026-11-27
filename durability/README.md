# viaform-durability

Palier 2 de ViaForm pro, volet simulation (`docs/specs/2026-11-27-viaform-pro-roadmap.md`,
section 4) : fatigue, solveur non linéaire matériau de référence, études de mouvement. Crate
autonome, sans dépendance aux autres crates ViaForm. Licence MIT OR Apache-2.0.

Unités : MPa, mm et N pour la fatigue et le non linéaire (comme `generative/`, tenseurs en Voigt
`xx yy zz xy yz zx`, cisaillements de l'ingénieur) ; SI pour le mouvement (comme `phys/`).

## Modules

- `fatigue` : courbes S-N (construction de Shigley entre 10^3 cycles et le coude, forme de
  Basquin `σa = σf' (2N)^b`, coude plat, pente continue ou Haibach), matériaux types avec source
  (AISI 1020 HR, 1045 CD, 4340, Al 6061-T6, 7075-T6, PLA, PETG et ABS imprimés ; `verified` faux
  et source préfixée `[non vérifié]` quand les chiffres n'ont pas été recoupés), contrainte
  moyenne (Goodman, Gerber, Soderberg, SWT), facteurs de Marin (surface, taille, charge,
  température, fiabilité, divers), rainflow ASTM E1049 avec filtre d'hystérésis, cumul de Miner,
  durée de vie, coefficient de sécurité (échelle de charge qui amène `D = 1` à la durée visée),
  von Mises signé, plus grande contrainte principale, plan critique en contrainte normale.
- `fatigue::history` : le pont avec les autres modules. `LoadHistory` (voies de charge dans le
  temps), `WrenchSeries` (même forme et mêmes noms de champs que `WrenchHistory` de `phys/`, son
  JSON se lit tel quel) et `superpose` : contrainte par unité de charge (un calcul linéaire, par
  exemple le FEM voxel de `generative/`) fois l'historique de charge.
- `nonlinear` : barre 1D et plaque en contraintes planes (Q4 2x2, Q8 serendipity 3x3),
  plasticité J2 à écrouissage isotrope linéaire (retour radial, tangente cohérente, contraintes
  planes par Newton local sur `εzz`), Newton-Raphson en pilotage en charge avec découpe du pas,
  déplacements imposés appliqués par la tangente, contact unilatéral par pénalité sur un plan
  rigide. Petit et dense : c'est la référence de validation du futur solveur 3D.
- `motion` : mécanisme en JSON (corps rigides, liaisons pivot, glissière, rotule, moteurs à loi
  imposée : vitesse constante, polynôme, sinus, table cubique). Coordonnées absolues et
  multiplicateurs de Lagrange, index 1 stabilisé par Baumgarte, intégrateur trapézoïdal
  implicite (Newton sur jacobien par différences finies). Vitesses initiales projetées sur les
  liaisons, liaisons redondantes (boucle plane en pivots) résolues en multiplicateurs de norme
  minimale. Sorties : positions, vitesses, accélérations, efforts de liaison (repère monde et
  repère du corps), effort moteur et puissance, énergies, travail moteur, et `wrench` / `loads`
  d'une liaison vers la fatigue.
- `commands` + `schema` : commandes JSON avec schéma d'entrée et de sortie, entrée vérifiée
  contre le schéma publié (l'erreur donne le chemin du champ). `serde_json` avec
  `float_roundtrip`.

## Commandes

| Commande | Rôle |
|---|---|
| `durability.materials` | matériaux types et leurs sources |
| `durability.sn_curve` | courbe S-N, Marin optionnel, résistances de 10^3 à 10^9, vies |
| `durability.marin` | facteurs ka à kf et produit |
| `durability.mean_stress` | amplitude équivalente et coefficient de sécurité d'un cycle |
| `durability.rainflow` | comptage ASTM E1049 et histogramme |
| `durability.life` | étude complète en un point (scalaire, tenseur, superposition, torseur) |
| `durability.plasticity` | calcul non linéaire barre ou plaque, chemin de charge, contraintes |
| `motion.simulate` | étude de mouvement complète |
| `motion.loads` | torseur d'une liaison, voies de charge, et fatigue si `unit` + `fatigue` |
| `motion.schema` | schéma JSON du mécanisme |

## CLI de démonstration

```sh
cargo run --release --bin durability -- demo rainflow     # exemple ASTM E1049
cargo run --release --bin durability -- demo fatigue      # barreau 6061 usiné, bloc de charge
cargo run --release --bin durability -- demo plasticity   # éprouvette Q8, courbe bilinéaire
cargo run --release --bin durability -- demo motion       # bielle-manivelle puis fatigue du maneton
cargo run --release --bin durability -- run durability.life requete.json
cargo run --release --bin durability -- schema motion.simulate
```

## Tests

`cargo test` et `cargo clippy --all-targets` dans `durability/`.

- Rainflow sur l'exemple de la norme ASTM E1049 (portées 9, 8, 6, 4, 3 ; 4 cycles en tout).
- Goodman à la main (`n = 1 / (Sa/Se + Sm/Su)`), Gerber, Soderberg et SWT cohérents avec leur
  droite de charge, Miner à la main sur un bloc imbriqué exact, Marin (exemple de Shigley).
- J2 : traction uniaxiale en barre et en plaque Q4 et Q8, courbe bilinéaire retrouvée à 1e-6,
  déformation latérale (Poisson élastique plus incompressibilité plastique), tangente cohérente
  contre différences finies, convergence quadratique.
- Console Q8 élastique : flèche à 0,35 % de Timoshenko, contrainte de flexion à mi-portée.
  Console parfaitement plastique : charge limite à 10 % au-dessus de `Mp / L` (maillage 10 x 4).
- Contact : barre contre un mur après fermeture du jeu, bloc pressé sur un plan (effort et
  contrainte uniformes), décollement.
- Mouvement : pendule simple (période exacte en grand angle à 0,1 %, énergie conservée, tension
  au point bas `m g (3 - 2 cos θ0)`), bielle-manivelle entraînée (cinématique exacte, équilibre
  du coulisseau, puissance moteur égale à `dE/dt`, travail moteur égal à la variation d'énergie),
  bielle-manivelle libre (énergie conservée), glissière entraînée (effort `m ẍ`), pendule
  sphérique.

## Limites

- Fatigue en contraintes (grand nombre de cycles) : pas de déformation-vie (Coffin-Manson,
  Neuber), pas d'effet de séquence. Plan critique en contrainte normale seulement (pas de
  Findley ni de Fatemi-Socie). Données polymères `[non vérifié]` : à recaler sur éprouvettes
  (`testlab/`), comme 4340 dont les coefficients sont cités de mémoire.
- Non linéaire : petites déformations, écrouissage isotrope linéaire seulement (pas de
  cinématique ni de Bauschinger), pilotage en charge sans longueur d'arc (pas de branche
  descendante), matrices denses (quelques milliers de ddl au plus), contact sans frottement,
  nœud contre plan uniquement.
- Mouvement : pas de contact entre corps ni de frottement dans les liaisons, pas de liaison
  encastrement ni cardan, jacobien du pas par différences finies (petits mécanismes), angles
  moteur supposés tourner de moins d'un demi-tour par pas. L'écart de suivi de loi moteur est de
  l'ordre de 1e-5 rad avec `dt = 1e-3`.
- Pas encore branché sur `generative/` (contrainte par unité de charge) ni sur `phys/` : les
  interfaces (`UnitStress`, `WrenchSeries`, `LoadHistory`) sont prêtes, le câblage relève du
  pas d'intégration au workspace.
