# viaform-system

Le niveau « système » au-dessus d'une carte ViaForm (palier 3 de la feuille de route pro,
`docs/specs/2026-11-27-viaform-pro-roadmap.md` section 5). Crate autonome, licence
`MIT OR Apache-2.0`, sans `unsafe`. Dépend de `viaform-ecadpro` pour les empilements et le
validateur de schémas JSON.

## Ce que fait le crate

- **Projet multi-cartes** (`multiboard`) : cartes, connecteurs, liens (nappe, faisceau, carte à
  carte). Netlist système avec correspondance broche à broche et renommage par carte (`aliases`).
  Vérifications : broches non connectées, connecteur non relié, nets en conflit (noms, masse
  contre alimentation, tensions), courant d'alimentation au-delà des contacts ou des fils (le
  courant traverse les cartes intermédiaires depuis la source), connecteur inversé, nombre de
  broches. Export de la netlist (JSON, texte) et de la liste fil par fil (JSON, CSV).
- **Rigide-flex** (`flex`) : empilement par zone (rigide, flexible, transition), rayon de pliage
  minimum IPC-2223 (rapport par nombre de couches et usage statique ou dynamique), règles de zone
  de pliage (pas de via, de composant ni de renfort, pistes perpendiculaires, distance aux zones
  rigides, couches flex présentes dans les zones rigides), pliage qui donne la pose 3D de chaque
  zone rigide (matrice 3 x 4 au format de `occurrence.move`).
- **Variantes** (`variant`) : monté, non monté, remplacé ; nomenclature et fichier de placement
  par variante (JSON ou CSV) ; vérification que chaque net d'alimentation garde une source
  (régulateurs en chaîne) et qu'aucun net ne reste avec une seule connexion.

## Commandes

`system.netlist`, `system.check`, `system.export`, `flex.min_bend_radius`, `flex.check`,
`flex.fold`, `variant.list`, `variant.bom`, `variant.placement`, `variant.check`. Chacune publie
son schéma d'entrée et de sortie (`commands::schema`) et valide l'entrée avant de tourner.

```sh
cargo run -- demo                        # deux cartes sur nappe, rigide-flex plié à 90°, variantes
cargo run -- commands                    # liste des commandes
cargo run -- schema flex.fold            # schémas
cargo run -- run system.check projet.json
```

## Limites

- Les rapports IPC-2223 (6, 12, 24 en statique ; 100, 150, 200 en dynamique) viennent des
  résumés publics des fabricants, qui divergent sur le multicouche : à confronter à la révision
  courante de la norme avant production.
- Le pliage suit le plan médian : pas de décalage de l'axe neutre, la zone flexible traversée
  par un pli n'a pas de pose unique (listée dans `bent_zones`).
- Le côté mobile d'un pli se déduit du centre de chaque zone (ou de `moves` s'il est donné).
- Pas encore branché au moteur `pcb` ni au lien 3D : les données entrent en JSON.

## Salle blanche

Écrit à partir des résumés publics d'IPC-2223, de géométrie de manuel (rotation de Rodrigues)
et des conventions de `viaform-pcb` et `viaform-ecadpro` (lecture seule). Aucun code GPL lu ni
copié, aucun source d'outil EDA consulté.

## Tests

`cargo test` puis `cargo clippy --all-targets` dans `system/`.
