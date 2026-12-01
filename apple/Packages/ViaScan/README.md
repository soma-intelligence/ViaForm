# ViaScan

Paquet Swift autonome de capture et de traitement de scans 3D, extrait de SomaScan
(`Packages/ScanKit`) pour ViaForm. Fondation F5 de `docs/specs/2026-11-27-viaform-pro-roadmap.md`.
Licence `MIT OR Apache-2.0` (voir `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`).

## Ce qui est extrait

| Produit | Contenu | Plateformes |
|---|---|---|
| `ScanCore` | fusion TSDF, surface nets, raffinage de poses, atlas de texture, photogrammétrie HD, solide étanche, ajustement de primitives (RANSAC), exports PLY, OBJ, STL, 3MF, glTF, stockage des scans | iOS 26, macOS 26, testable sur Mac |
| `ScanCapture` | sessions LiDAR, Object Capture, TrueDepth, RoomPlan, coach de capture | iOS (tout le code est derrière `#if os(iOS)`, cible vide sur Mac) |

Source : commit `82ea53ec342a3d5a820a0908bd54c46f9c67278b` de SomaScan, version commitée
seulement. `ScanUI` reste dans SomaScan : il dépend de SomaUI et ViaForm a sa propre interface.
Aucune dépendance externe, aucun chemin hors de ce dossier.

Ajout propre à ViaScan : `Sources/ScanCore/ViaForm/ViaFormScanExport.swift`.

## Export vers ViaForm

`ViaFormScan.writePackage(scan:mesh:to:references:)` écrit un dossier `<nom>.vfscan` :

- `scan.json` : enregistrement `viaform.scan/1` (schéma de
  `docs/research/real-virtual/2-scan-vers-cao.md`, section 5) avec appareil, capture,
  traitement, objet (`bbox_mm`, `size_class`), cotes de référence et un bloc `scale` :
  `factor`, `verified`, `sigma_mm`, `sigma_basis`.
- `mesh.ply` : maillage binaire en millimètres, Z vers le haut, facteur d'échelle appliqué.

Échelle : sans cote de référence, `verified` vaut `false` et `sigma_mm` vaut le plus grand de
1 % de la plus grande dimension et du budget de la section 3.2. Avec une ou plusieurs cotes,
le facteur est la moyenne des rapports mesuré sur scanné et `sigma_mm` le plus grand du résidu
RMS et du budget. Ces budgets sont des estimations jusqu'au banc de précision E0.

`ViaFormScan.record(...)` construit l'enregistrement seul, `encode` et `decode` le sérialisent.

## Comment ViaForm l'utilisera

1. Branchement (plus tard, un seul rédacteur) : ajouter le paquet local dans `apple/project.yml`
   (`packages: ViaScan: path: Packages/ViaScan`), `ScanCore` pour Mac et iPad, `ScanCapture`
   pour la cible iOS (avec la clé caméra).
2. Sur iPhone et iPad : capture avec `ScanCapture`, traitement avec `ScanCore`, puis
   `writePackage` dans le dossier du projet.
3. Côté moteur : la commande `scan.insert` lit `scan.json` et `mesh.ply` (étape E1). Les
   commandes `scan.*` (échelle, alignement, ajustement) restent en Rust.

## Comment SomaScan pourra en dépendre

Rien n'est changé dans SomaScan pour l'instant. Le jour venu :

1. Publier ViaScan dans son propre dépôt (ou un sous-dossier versionné) avec une étiquette.
2. Dans `SomaScan/Packages/ScanKit/Package.swift`, retirer les cibles `ScanCore` et
   `ScanCapture`, ajouter `.package(url: "<dépôt ViaScan>", from: "<version>")` et faire
   dépendre `ScanUI` des produits `ScanCore` et `ScanCapture` de ce paquet.
3. Supprimer les copies `Sources/ScanCore`, `Sources/ScanCapture` et `Tests/ScanCoreTests`
   de SomaScan, après avoir reporté dans ViaScan les changements faits entre-temps
   (comparer avec le commit source ci-dessus).

## Commandes

```sh
swift build && swift test                     # environ 15 min en debug (ObjectHD est lourd)
swift test -c release -Xswiftc -enable-testing  # environ 20 s
xcodebuild -scheme ScanCore -destination generic/platform=iOS -derivedDataPath /tmp/viascan-dd build
xcodebuild -scheme ScanCapture -destination generic/platform=iOS -derivedDataPath /tmp/viascan-dd build
```

Seul écart de code avec la source : `manifoldRepaired` passe de 8 à 32 tours au plus (voir
`NOTICE`), un test de SomaScan échouait parfois sans cela.
