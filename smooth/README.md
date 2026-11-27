# viaform-smooth

Étape de lissage du génératif de ViaForm (pilier « apprentissage génératif », décision P-D7,
palier 1). Transforme le résultat grumeleux de l'optimisation topologique en pièce propre, et
dit ce que le lissage a coûté. Licence MIT OR Apache-2.0.

## Entrées

- Grille de densités (`DensityGrid` : dimensions, taille de voxel, origine, valeurs 0..1), même
  rangement que `generative::solid::Grid`.
- Ou maillage triangulé (`Mesh`, ou `Mesh::from_flat` depuis le format plat du moteur).
- Boîtes gelées (`Aabb`) : faces d'appui et de charge, jamais déplacées.

## Niveau 1 : Taubin (`Method::Taubin`)

Passes lambda (rétrécit) puis mu (regonfle), constantes du moteur par défaut (12, 0,5, -0,53).
Arêtes vives : angle dièdre au-delà de `feature_angle_deg` ou arêtes nommées ; un sommet sur
une arête vive glisse le long d'elle, un coin reste fixe. `preserve_volume` remet le volume
brut par un décalage final le long des normales.

## Niveau 2 : surface continue (`Method::Surface`, grille seulement)

Seuil, îles et trous parasites supprimés, champ de distance signé exact, filtre gaussien
(`sigma_voxels`), épaisseur minimale imposée (tube autour de l'axe des membres trop fins),
extraction par tétraèdres marchants (famille marching cubes, étanche par construction), volume
remis par déplacement du niveau (décalage implicite, sans repli). Les boîtes gelées gardent le
champ brut : une face d'appui reste plane et en place.

## Mesures et juges

`Metrics` avant et après : volume, masse, aire, épaisseur minimale (centile 1 % des rayons
intérieurs, comme `MeshChecks::min_wall_mm`), qualité des triangles, étanchéité (arêtes
ouvertes, non manifold, mal orientées, sommets en papillon, coquilles, cavités). `Cost` : écarts
de volume, masse, aire, écart max et moyen entre brut et lissé (au niveau 2, mesuré depuis la
pièce nettoyée ; îles et trous sont comptés dans `Cleanup`).

`judges::judge(outcome, brief, base)` rend le `ResultSummary` de `viaform-learn` rempli avec la
pièce lissée, les notes du panel standard plus `smoothing_fidelity` (physique : volume à 2 %,
écart sous un voxel) et `watertight` (fabrication), et le verdict P-D8. `outcome.smoothing` est
le `Smoothing` à enregistrer.

## Commande et sorties

`command::dispatch("generate.smooth", params)` ; `command::schema()` donne les schémas JSON des
paramètres et du résultat (`viaform.smooth/1`). `io::stl` (binaire) et `io::three_mf`.

```sh
cargo run --release --bin smooth-demo -- piece.stl --method surface --min-thickness 2
cargo test && cargo clippy --all-targets
```

## Limites

- Le niveau 2 seuille la densité : les gris sous-voxel sont perdus.
- `Smoothing::Surface { tolerance_mm }` de `viaform-learn` porte l'écart mesuré, pas sigma ni
  l'épaisseur minimale : à étendre côté `learn` si le réglage automatique doit les apprendre.
- Détection des membres fins par axes de la grille : une plaque très inclinée peut échapper.
- Bord des faces gelées : une petite lèvre de matière brute peut rester (démo : paroi mini 1,9 mm pour 2 demandés).
- Pas de remaillage isotrope ni de décimation ; quelques triangles fins restent après extraction.
- Table `[workspace]` vide : branché au workspace racine à l'étape de raccordement.
