# viaform-gdt

Palier 2 de ViaForm pro : GD&T et tolérances sur le modèle (MBD), chaînes de tolérances. Coeur
Rust indépendant, sans `unsafe`, licence MIT OR Apache-2.0. Unités : mm et degrés.

## Contenu

- **ISO 286-1** (`iso286`) : IT1 à IT18, écarts fondamentaux des arbres a à u (j5 à j7) et des
  alésages par règle générale, règle spéciale avec delta (J à N jusqu'à IT8, P à U jusqu'à IT7) et
  table J6 à J8. Tailles de 0 à 500 mm. Ajustements `H7/g6` : jeux mini et maxi, type (jeu,
  incertain, serrage), système.
- **Modèle MBD** (`model`, schéma `viaform.gdt/1`) : cotes (bilatérale, ±, limites, classe
  ISO 286, basique, E et I), références A/B/C et références communes A-B avec RMB/MMB/LMB, cadres
  ASME Y14.5-2018 et ISO 1101 (14 symboles, zone largeur, Ø ou SØ, MMC/LMC/RFS, zone projetée,
  état libre, plan tangent, profil inégal, ST, zone commune, motif `4X`). Chaque annotation vise
  une entité par son nom persistant (`target.persistent_name`, fourni par le noyau).
- **Validation** (`validate`) : symbole selon l'entité, références interdites (forme), requises
  (orientation, battement, localisation), axe exigé pour le battement, modificateurs valides,
  MMC seulement sur une entité dimensionnelle liée à sa cote, symboles retirés d'ASME 2018.
  Chaque problème a un code stable, un chemin et une phrase qui dit quoi changer.
- **Évaluation** (`evaluate`) : planéité, cylindricité, position (axe ajusté ou points dérivés,
  bonus MMC ou LMC), profil de surface (avec ou sans références, recalage rigide sans
  références), en zone minimale ou moindres carrés. Sortie : valeur, incertitude fournie,
  verdict ISO 14253-1 à trois états, et une caractéristique au format `viaform.measure/1` que
  `viaform-inspect` sait juger (limite basse à `-upper` pour que son verdict bilatéral reproduise
  le verdict unilatéral).
- **Chaînes** (`stackup`) : 1D (sensibilités) et 3D linéarisée (translations, rotations autour
  d'un pivot, déplacement d'un point cible le long d'une direction). Pire cas, RSS, Monte Carlo
  déterministe (normale, uniforme, normale décalée), contributions par maillon, taux de
  non-conformité (loi normale et Monte Carlo avec intervalle de Wilson). Maillon défini par une
  classe ISO 286 possible.

## Commandes

`commands()` liste les 15 commandes et leur schéma JSON : `gdt.iso286.limits`, `gdt.iso286.fit`,
`gdt.model.new`, `gdt.model.load`, `gdt.model.get`, `gdt.datum.add`, `gdt.dimension.add`,
`gdt.frame.add`, `gdt.remove`, `gdt.validate`, `gdt.evaluate`, `stackup.new`,
`stackup.contributor.add`, `stackup.analyze`, `stackup.get`. `Session::call` vérifie les
paramètres contre le schéma avant d'agir. JSON stable (clés triées, `float_roundtrip`).

```
cargo run --bin viaform-gdt -- schemas
cargo run --bin viaform-gdt -- demo
cargo run --bin viaform-gdt -- call gdt.iso286.fit '{"nominal_mm": 25, "fit": "H7/g6"}'
cargo run --bin viaform-gdt -- run script.json
```

## Tests

`cargo test` : tables ISO 286 contre les valeurs normalisées (H7, g6, K7, N9, P7, s6, u6...),
empilement classique calculé à la main (pire cas ±0,24, RSS ±0,1288), Monte Carlo qui converge
vers RSS à 1 % près, normale décalée et uniforme, chaîne 3D à levier, bonus MMC, planéité exacte
sur damier, cylindricité sur section trilobée et cône, position et profil sur nuages
synthétiques, règles de validation une par une, session complète par les commandes.

## Pas encore

Lecture et écriture STEP AP242 (PMI), évaluation des autres symboles (rectitude, circularité,
orientation, battement), décalage de référence (MMB) crédité, propagation de l'incertitude de la
taille dans le bonus, cylindre enveloppe réel (la taille ajustée est celle des moindres carrés),
tables ISO 286 au-delà de 500 mm et lettres v à zc, chaînes 3D non linéaires. Pas encore branché
au workspace, au bridge ni à `inspect`.
