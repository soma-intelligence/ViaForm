# viaform-scancad

Cœur Rust de la boucle réel-virtuel 2, « scan vers CAO » (palier 1 de
`docs/specs/2026-11-27-viaform-pro-roadmap.md`, conception dans
`docs/research/real-virtual/2-scan-vers-cao.md`). Il porte les commandes `scan.*`, étapes E1 à
E3 et E4 en partie. Licence MIT OR Apache-2.0 ; le RANSAC vient de SomaScan (voir `NOTICE`).
Toutes les longueurs sont en mm, repère moteur +Z vers le haut.

## Le paquet `.vfscan`

Un dossier (paquet sur Apple) :

| Fichier | Contenu |
|---|---|
| `scan.json` | enregistrement `viaform.measure/1` de kind `scan` (crate `viaform-measure`), validé à la lecture |
| `mesh.ply`, `mesh.glb` ou `mesh.obj` | le maillage tel que capturé, dans `content.mesh_unit` ; SHA-256 et taille vérifiés |
| `cad.json` | `viaform.scan/1`, optionnel : capture, traitement, régions, primitives, conversion, écart, journal des commandes (ce qu'apprend le modèle commun), lié à `scan.json` par son empreinte |
| `poses.json`, `photos/` | optionnels : une pose caméra et des intrinsèques par photo (`viaform.scan.poses/1`) |

Le maillage n'est jamais réécrit : `scale_factor` et `alignment` du record disent comment
l'amener dans le repère du projet. Ordre au chargement : unité vers mm, `cad.frame` (`gravity` :
Y haut vers Z haut, comme ScanKit et glTF), échelle, alignement.

## Commandes

| Commande | Rôle |
|---|---|
| `scan.insert` | lit `.vfscan`, `.ply`, `.glb`, `.obj` ; rend le maillage de référence (`scan::insert` côté Rust), `scale_verified`, `sigma_mm` |
| `scan.scale` | cote de référence (deux points, diamètre d'une primitive, ou distance de deux plans) ; incertitude GUM propagée (`relative_u`, `u_per_100mm`), `ScaleReference` écrite dans le record |
| `scan.align` | `floor` (plan de pose), `gravity_floor`, `principal` (axes principaux), `face` (face choisie), `planes` (références A, B, C) |
| `scan.segment` | régions RANSAC, ids stables (générateur à graine), région 0 libre |
| `scan.fit` | primitives plan, cylindre, sphère (toutes, par région, ou au point cliqué), écart RMS, incertitude de la normale |
| `scan.section_sketch` | coupe plane chaînée, ajustée en droites, arcs et cercles ; extrémités partagées exactement, profil fermé |
| `scan.deviation` | écart du scan aux primitives bornées : max, moyenne, p95, par primitive |
| `scan.to_solid` | `primitives` : description `viaform.scan.solid/1` (primitives bornées et pile d'extrusions de sections, avec l'écart au solide) ou refus motivé ; `prismatic` renvoie vers `mesh.convert` du moteur |
| `scan.record` | écrit le paquet (record, maillage, `cad.json`) ; avec accord, rend le JSON partagé exact |

Chaque commande a un schéma JSON d'entrée et de sortie (2020-12), vérifié à l'exécution.

```
cargo run -- list
cargo run -- schema scan.section_sketch
cargo run -- schema viaform.scan/1
cargo run -- run script.json        # [{"name": "scan.insert", "params": {...}}, ...]
cargo run -- demo /tmp/demo          # scan synthétique de bout en bout
```

## Tests

```
cargo test && cargo clippy --all-targets
```

Couverts : test synthétique porté de `ParametricTests.swift` (en mm, plus strict : normales et
axes à moins de 0,5°, rayons à 0,25 mm sous un bruit de 0,8 mm), maillage bruité (normales à
moins de 0,5°, trou à 0,05 mm), section qui se referme (4 droites et un cercle), échelle avec une
deuxième cote dans le budget, alignements, paquet aller-retour (PLY, GLB), maillage altéré
refusé, pièce étagée convertie en deux extrusions, sphère refusée, session complète.

## Limites

- Pas de cône : la source Swift n'en a pas.
- Pas de 3MF ni d'USDZ en entrée ; les 3MF passent par `file.insert_mesh` du moteur.
- `scan.to_solid` traite les pièces 2,5D (empilement de prismes le long d'une direction) ;
  pas de recoupe de faces façon Point2CAD, pas de congés, pas de stratégie `features`.
- Les commandes ne gèrent pas l'annulation : le moteur s'en charge quand il les enveloppe.
- Le crate est autonome (table `[workspace]` vide) ; branchement au workspace, au bridge et à
  `FeatureKind::ScanFit` à l'étape commune.
