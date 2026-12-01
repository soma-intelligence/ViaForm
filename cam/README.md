# viaform-cam

FAO (CAM) de ViaForm, palier 2 de la feuille de route : parcours 2,5 axes puis 3 axes,
simulation d'usinage et post-processeurs G-code. Crate Rust indépendant (table `[workspace]`
vide), sans `unsafe`, licence `MIT OR Apache-2.0`.

Unités : mm, mm/min, tr/min. Axe outil +Z (machine 3 axes qui coupe par le dessus), le même
modèle que la vérification `tool_access` du génératif. Une position de parcours est la pointe
de l'outil.

## Ce que fait le crate

- **Entrées** : profils 2D (polygones avec trous, `Profile`), profondeurs ; maillage triangulé
  (`Mesh`) pour le 3 axes.
- **Outils et matière** (`tool`) : fraise plate, boule, torique, foret, chanfrein (diamètre,
  longueur utile, sortie, porte-outil, nombre de dents) ; matériaux avec vitesse de coupe et
  charge par dent. `n = Vc 1000 / (pi D)` plafonnée, `F = n z fz`.
- **2,5 axes** (`ops2d`) : surfaçage ; poche par décalages successifs ou zigzag, entrée en
  plongée, rampe ou hélice, passes en profondeur, îlots ; contournage avec compensation de
  rayon (FAO ou contrôleur G41/G42) et attaches ; perçage simple ou avec débourrage ;
  chanfrein. Décalages exacts (arcs à la tolérance près), sans auto-intersection.
- **3 axes** (`ops3d`, `mesh`) : ébauche par niveaux en Z (balayage par niveau sur le
  « drop cutter ») et finition parallèle avec fraise boule. Drop cutter exact pour boule et
  plate (facette, sommets, arêtes).
- **Simulation** (`sim`) : carte de hauteurs (un dexel Z par cellule), volume enlevé et restant,
  rapides dans la matière, collisions corps d'outil et porte-outil avec le brut, temps estimé,
  matière restante au-dessus d'une surface cible.
- **Post-processeurs** (`post`) : trait `PostProcessor` ; `Dialect` configurable avec les
  préréglages `grbl()` et `fanuc()` ; arcs G2/G3 (hélicoïdaux si Z varie) ajustés à la
  tolérance.
- **Commandes** (`commands`) : `cam.tools`, `cam.materials`, `cam.feeds`, `cam.offset`,
  `cam.face`, `cam.pocket`, `cam.contour`, `cam.drill`, `cam.chamfer`, `cam.rough3d`,
  `cam.finish3d`, `cam.simulate`, `cam.post`, chacune avec son schéma JSON ; sérialisation
  `serde_json` avec `float_roundtrip`.

## Démo

```sh
cargo run --release --bin viaform-cam-demo -- sortie/
```

Écrit le G-code GRBL et Fanuc d'une plaque (surfaçage, poche avec îlot, perçages, chanfrein,
contour avec attaches) et d'une bosse 3 axes, l'aperçu de la simulation en PNG, les parcours en
SVG et un rapport JSON.

## Vérifier

```sh
cargo test
cargo clippy --all-targets
```

Les tests couvrent : décalages sans croisement et à la bonne distance (îlots, étranglement),
poches entièrement nettoyées selon la simulation, aucun rapide dans la matière, G-code relu par
un petit analyseur qui rejoue les mouvements (arcs compris) et retrouve la même simulation,
temps estimé cohérent, drop cutter juste sur une sphère et un plan incliné.

## Limites

- Ébauche 3 axes en balayage par niveau, pas en contours parallèles ; pas d'usinage adaptatif.
- Torique placé comme une fraise plate dans le drop cutter (jamais dans la pièce, un peu haut
  dans les pentes) ; forets et fraises à chanfrein refusés en 3 axes.
- Simulation en carte de hauteurs : pas de contre-dépouille, pas de dexels multiples.
- Compensation contrôleur simulée sur le parcours nominal ; GRBL la refuse.
- Temps estimé sans accélérations.
