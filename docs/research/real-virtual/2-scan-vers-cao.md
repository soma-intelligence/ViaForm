# Boucle réel-virtuel 2 : scan vers CAO

Date : 2026-11-27. Statut : document de conception pour la spec parent du pilier « du réel au
virtuel ». Rien n'est codé. Boucles sœurs : (1) test physique qui recale la simulation, (3)
contrôle de la pièce fabriquée, (4) kit capteur connecté.

## 1. But

L'utilisateur scanne une pièce, une carte, une main ou un poste de travail avec son iPhone ou
son iPad, et le retrouve dans son projet ViaForm comme référence à l'échelle, posée sur des plans
propres. Il en tire des plans, des axes, des sections et, pour les pièces mécaniques simples, un
solide B-rep avec historique qu'il peut modifier. Chaque scan, chaque correction et chaque cote
vérifiée nourrit le modèle commun, qui apprend à mieux segmenter, mieux ajuster et mieux corriger
l'échelle d'un capteur donné.

Promesse honnête : « concevoir autour du réel », pas « métrologie ». Une cote critique (trou de
fixation, connecteur) se confirme au pied à coulisse ou avec la sonde du kit (boucle 4).

## 2. Parcours utilisateur

### iPhone (version réduite : capture et contrôle rapide)

1. Dans un projet ouvert, bouton « Scanner ». L'app propose le mode selon la taille annoncée :
   Objet (photogrammétrie Object Capture), Proche (TrueDepth, objet de moins de 15 cm), Pièce ou
   poste (LiDAR).
2. Capture guidée : carte de couverture rouge à vert, coach en direct (ralentir, s'approcher,
   lumière, surface brillante), déjà dans ScanKit.
3. Fin de capture : traitement sur l'appareil (fusion TSDF ou photogrammétrie réduite), aperçu.
4. « Cote de référence » : l'utilisateur touche deux points et tape la valeur lue au pied à
   coulisse (ou la reçoit de la sonde BLE). L'échelle est corrigée. Étape proposée, sautable,
   mais le scan reste marqué « échelle non vérifiée » tant qu'elle manque.
5. Envoi au projet : le paquet `.vfscan` part dans le fichier du projet (iCloud Drive ou
   AirDrop vers le Mac). Sur iPhone, on s'arrête là, plus une mesure point à point.

### iPad (Shapr3D : capture et conception au même endroit)

1. Même capture que l'iPhone (iPad Pro avec LiDAR), ou import d'un `.vfscan` reçu.
2. Le scan apparaît comme corps maillé gris clair, arêtes vives seules (rendu du commit
   `54a328e`). La colonne d'outils gagne un groupe « Scan » : Aligner, Échelle, Régions,
   Ajuster, Section, Convertir, Écart.
3. Aligner : un geste pose le scan sur la gravité et le sol, ou sur deux plans choisis.
4. Régions : le moteur colore les zones planes, cylindriques, sphériques. Un tap au crayon sur
   une zone lance « Ajuster » : plan, axe ou point de construction apparaît avec son erreur RMS.
5. Section : un plan coupe le scan, les courbes ajustées (droites, arcs) deviennent une esquisse
   normale, contrainte automatiquement, prête à extruder.
6. Convertir : pour une pièce prismatique, un solide avec historique ; sinon refus clair et
   l'utilisateur garde le maillage comme référence.
7. Écart : carte de couleur entre le scan et le solide, avec max, moyenne, p95 en mm.

### Mac (Fusion : traitement lourd et conception)

1. Insérer > Scan (ou glisser un `.vfscan`). Si le paquet contient les photos, le Mac relance
   la photogrammétrie au niveau de détail que l'iPhone n'a pas (voir 3.3).
2. Onglet MESH comme dans Fusion : Generate Face Groups (régions), Fit Primitives, Create Mesh
   Section Sketch, Convert Mesh, plus nos commandes Échelle, Aligner, Écart, Enveloppe.
3. Cas typiques :
   - Boîtier autour d'une carte existante : scan de la carte, Enveloppe avec marge (volume
     interdit pour les composants hauts), plans ajustés sur le PCB, trous de fixation ajustés
     puis confirmés au pied à coulisse, boîtier dessiné autour. Si la carte vient de ViaForm, le
     scan sert seulement à vérifier le montage réel.
   - Support qui épouse une pièce : surface du scan fermée, décalée de la marge, soustraite
     d'un bloc (voir risque R3 pour la forme libre).
   - Adaptation à un robot ou à une main : scan aligné dans l'assemblage, joints posés sur les
     axes ajustés, la pièce nouvelle dessinée en contexte.

## 3. Faisabilité : précision réelle

### 3.1 Ce que disent les mesures publiées

| Méthode | Résultat publié | Source |
|---|---|---|
| LiDAR iPhone 12 Pro | environ ±1 cm absolu pour des objets de plus de 10 cm de côté | Luetzenburg et al. 2021, Sci. Rep. [1] ; confirmé sur iPhone 12 à 15 Pro par Yanchuk [2] (moins de 1 % de la dimension) |
| LiDAR iPad Pro, très petits objets | briques Lego : trop peu fiable pour chiffrer | ISPRS 2022 [3] |
| LiDAR et TrueDepth iPad Pro contre scanner industriel | le scanner industriel reste meilleur pour les petits objets ; TrueDepth donne des écarts sous le mm à courte distance | Vogt et al. 2021 [4], lu par des résumés secondaires [non vérifié] |
| Object Capture (photogrammétrie Apple) | écart moyen 0,23 à 0,47 mm sur des bifaces, mis à l'échelle par leur longueur totale ; 1,5 à 1,9 mm avec un repère d'échelle de 2,8 mm | PMC11637407 [5] (une étude, objets de pierre mats) [non vérifié ailleurs] |
| Photogrammétrie smartphone contre ATOS 5 | « à peine inférieure » à un reflex | HCU Hambourg, ISPRS 2024 [6] (chiffres non lus) |
| Polycam, intérieurs LiDAR | ±1/2 pouce annoncé ; mode photo faux en échelle sans recalage | aide Polycam [7] (éditeur) |

Points durs communs : l'échelle de la photogrammétrie doit venir d'ailleurs (LiDAR, poses ARKit
ou cote connue) ; le LiDAR iPhone a une carte de profondeur basse résolution (256 x 192) et une
portée d'environ 5 m ; surfaces noires, brillantes ou transparentes cassent les deux méthodes.

### 3.2 Budget retenu par taille d'objet (estimation à confirmer à l'étape E0)

| Taille | Exemple | Méthode conseillée | Écart attendu après cote de référence | Usage |
|---|---|---|---|---|
| < 3 cm | connecteur, capteur | aucune fiable ; photo + pied à coulisse | 0,3 à 1 mm, au mieux | placement, pas de cote |
| 3 à 15 cm | carte, pièce de HandKit | Object Capture ou TrueDepth | 0,3 à 1 mm | boîtier avec jeu de 0,5 à 1 mm |
| 15 à 60 cm | segment de robot, boîtier | Object Capture, LiDAR en appoint | 0,5 à 2 mm | supports, interfaces |
| 0,6 à 5 m | poste, cellule robot | LiDAR (fusion TSDF ScanKit) | 1 à 2 cm | implantation, gabarit |

Les primitives ajustées moyennent le bruit sur des milliers de points : un plan ou un diamètre
ajusté est bien plus stable qu'un point isolé. Elles ne corrigent pas un biais d'échelle ni
l'arrondi des arêtes vives par le LiDAR. D'où la cote de référence, et d'où le modèle commun qui
apprend le biais par capteur et par taille (section 5).

### 3.3 Mac et iPhone ne font pas la même photogrammétrie

Selon la conception SomaScan (`docs/superpowers/specs/2026-11-26-somascan-design.md`, section 2),
`PhotogrammetrySession` sur iOS ne propose que le détail réduit. Sur macOS, les niveaux complets
existent. Le paquet `.vfscan` garde donc les photos et les poses quand l'utilisateur le veut, et
le Mac reconstruit plus fin. Gain réel en précision à mesurer en E0 [non vérifié].

### 3.4 État de l'art à viser et à dépasser

- Geomagic Design X : segmentation automatique en régions, primitives solides et surfaces par
  région, esquisses par section avec ajustement auto, transfert d'arbre vers SolidWorks [8].
  C'est la référence métier, sur poste Windows, avec scanner dédié.
- Fusion : onglet Mesh avec sections et conversion prismatique ; module Backflip (GA août 2026)
  qui reconstruit un arbre extrude, revolve, congé depuis un maillage, surtout pour pièces
  fraisées 3 axes et tournées ; tests de presse partiels [9].
- Shapr3D : le maillage reste une référence visuelle, ni mesure ni édition [10]. L'iPad est donc
  libre pour un vrai flux scan vers CAO.
- Recherche : Point2CAD (CVPR 2024) segmente, ajuste primitives et surfaces libres, puis
  recoupe les voisins pour retrouver arêtes et coins [11] ; View2CAD (2025) montre que la
  segmentation HPNet sur-segmente sur de vrais scans RGB-D [12]. Le manque de vrais scans
  bruités annotés est justement ce que notre modèle commun peut combler.

## 4. Composants

### 4.1 Décision ScanKit

- Aujourd'hui : `SomaScan/Packages/ScanKit` expose `ScanCore` (pur Swift, testable sur Mac),
  `ScanCapture` (iOS, ARKit), `ScanUI` (dépend de SomaUI). Cibles iOS 26 et macOS 26, comme
  ViaForm (`apple/project.yml`). Pas de fichier de licence dans SomaScan.
- Décision proposée : extraire `ScanCore` et `ScanCapture` dans un paquet Swift autonome
  (dépôt `scankit`, licence MIT/Apache, base open core), dont SomaScan et ViaForm dépendent par
  version. `ScanUI` reste dans SomaScan : ViaForm a sa propre interface Fusion et Shapr3D.
- Pas de dépendance par chemin vers le dépôt SomaScan : le manifeste de ScanKit tire SomaUI par
  chemin relatif (`../../../SomaUI`), ce qui casse toute construction hors du Bureau de Quentin.
- Transition : tant que l'extraction n'est pas faite, ViaForm lit seulement les fichiers produits
  (PLY, GLB, 3MF déjà lus par le moteur) ; aucune ligne Swift de ScanKit n'est copiée.

### 4.2 Partage Swift et Rust

Règle parent : toute action passe par une commande du moteur, pas de logique métier en Swift si
elle peut vivre en Rust.

| Traitement | Où | Pourquoi |
|---|---|---|
| Capture ARKit, Object Capture, TrueDepth, coach, couverture | Swift (ScanCapture) | API Apple seulement |
| Fusion TSDF, surface nets, atlas de texture, photogrammétrie Apple, raffinage photométrique | Swift (ScanCore) | déjà réglé pour la mémoire iPhone, lié aux images et à Metal ; à reconsidérer plus tard |
| Fermeture étanche (`Watertight`, `DetailSolid`) | Swift d'abord, Rust ensuite | utile à la capture ; la version Rust sert à `scan.envelope` |
| Échelle, alignement, segmentation, ajustement de primitives, sections, conversion B-rep, écart, enregistrement | Rust | logique CAO, partagée Mac, iPad, agent (piste C) et MCP |

Le RANSAC efficace de `ScanCore/Parametric/PrimitiveFitter.swift` (Schnabel 2007) est porté en
Rust, avec ses tests synthétiques (`Tests/ScanCoreTests/ParametricTests.swift`) comme référence.
SomaScan garde sa version Swift.

Placement Rust : la géométrie générique (ajustement, segmentation, alignement ICP) part en PR
vers `engines/solidcraft/crates/kernel` (nouveau `fit/`), à côté de `mesh_convert.rs`. Les
commandes `scan.*`, le paquet `.vfscan` et l'enregistrement pour le modèle commun vivent dans
`core/src/scan/` côté ViaForm, avec un module bridge `bridge/src/scan.rs`.

### 4.3 Commandes du moteur

Toutes typées (contrat d'entrée, schéma de sortie, comme `inspect.section`). Unités en mm dans le
moteur ; ScanKit travaille en mètres, la conversion se fait à l'import.

| Commande | Entrée | Sortie | Annulable |
|---|---|---|---|
| `scan.insert` | `path` (.vfscan, .ply, .glb, .obj, .3mf), `units?`, `frame?: gravity\|file`, `name?` | `scan`, `body` (corps maillé), `cloud?`, `bbox_mm`, `method`, `scale_verified: bool`, `sigma_mm` estimé | oui |
| `scan.scale` | `scan`, `a`, `b` (points sur le maillage) ou `feature` (primitive), `measured` (expression, ex. `"42.30 mm"`), `source: caliper\|probe\|known` | `factor`, `before_mm`, `after_mm` | oui |
| `scan.align` | `scan`, `mode: gravity_floor\|planes\|to_body`, `planes?: [p1, p2, p3?]`, `body?`, `max_iter?` | `matrix` (4x4), `rms_mm` | oui |
| `scan.segment` | `scan`, `tolerance?`, `max_angle_deg?`, `min_support?` | `regions: [{id, guess: plane\|cylinder\|sphere\|cone\|free, points, area_mm2}]` (ids stables tant que le scan ne change pas) | non |
| `scan.fit` | `scan`, `regions?` ou `seed` (point cliqué), `kinds?`, `tolerance?`, `create?: construction\|none` | `primitives: [{id, kind, origin, axis, radius?, height?, outline?, rms_mm, support}]`, `coverage` | oui si `create` |
| `scan.section_sketch` | `scan`, `plane`, `offset?`, `auto_constrain?: bool` | `sketch`, `curves`, `rms_mm` | oui (réutilise `sketch.fit_curves_to_section` et `sketch.auto_constrain`) |
| `scan.to_solid` | `scan`, `strategy: prismatic\|primitives\|features`, `primitives?`, `tolerance?` | `body`, `features: [...]`, `deviation: {max_mm, mean_mm, p95_mm}` ou `refused: reason` | oui |
| `scan.deviation` | `scan`, `body`, `tolerance?`, `color?` | `max_mm`, `mean_mm`, `p95_mm`, `regions` | non (enveloppe `inspect.compare`) |
| `scan.envelope` | `scan`, `offset_mm`, `closed: bool` | `body` (maillé fermé, volume interdit ou surface d'appui) | oui |
| `scan.record` | `scan`, `share: bool` | `record_id`, `path` | non |

Fonctions du document : `FeatureKind::ScanFit` (primitive liée au scan, réajustable) et
`FeatureKind::ScanConvert` (comme `MeshConvert`). Si l'utilisateur rescanne, les fonctions se
réajustent sur le nouveau maillage par recherche de la région la plus proche.

Stratégies de `scan.to_solid` :
- `prismatic` : la commande existante `mesh.convert` (pièce fermée, section constante, 50 000
  triangles au plus). Disponible tout de suite.
- `primitives` : plans, cylindres, sphères ajustés, adjacences calculées sur le maillage, faces
  recoupées comme dans Point2CAD, puis B-rep. Historique : une fonction par primitive.
- `features` : reconstruction d'un arbre extrude, revolve, perçage, congé (classe Backflip).
  Fonction payante, modèle servi depuis le cloud, résultat toujours vérifié par `scan.deviation`.

### 4.4 Cloud (payant, Azure)

- Stockage des paquets `.vfscan` et des enregistrements (section 5), sur Blob.
- Photogrammétrie lourde pour qui n'a pas de Mac, et modèle `features` sur GPU.
- Entraînement du modèle commun et publication de petits modèles embarqués (segmentation,
  correction d'échelle par capteur) rendus au moteur Rust comme poids versionnés.

## 5. Données pour le modèle commun

Un enregistrement par scan, JSON, versionné, écrit par `scan.record` dans le `.viaform` (local
d'abord) puis envoyé au cloud. Les charges lourdes sont référencées, envoyées en Wi-Fi.

```json
{
  "record": "viaform.scan/1",
  "id": "uuid", "created": "2026-11-27T10:00:00Z",
  "app": "viaform 0.x", "engine": "solidcraft@<commit>",
  "device": { "model": "iPhone18,2", "os": "27.2", "sensor": "lidar|truedepth|photo" },
  "capture": { "method": "object_capture|lidar_tsdf|truedepth_tsdf", "duration_s": 94,
    "keyframes": 212, "images": 140, "coverage": 0.91, "coach_tips": ["slow_down", "shiny"],
    "frames_dropped_blur": 18, "thermal_state": "nominal" },
  "processing": { "where": "iphone|ipad|mac|cloud", "preset": "hd", "voxel_mm": 5,
    "photogrammetry_detail": "reduced|full", "refine_rms_mm": 0.4, "from_scan_ratio": 0.93 },
  "object": { "bbox_mm": [92.1, 61.4, 18.0], "size_class": "3-15cm",
    "category": "pcb|bracket|robot_link|hand|room|other", "surface": ["matte", "dark"] },
  "references": [ { "source": "caliper|probe|known", "measured_mm": 42.30,
    "scan_mm": 42.95, "after_mm": 42.31 } ],
  "alignment": { "mode": "planes", "rms_mm": 0.6 },
  "regions": [ { "id": 3, "guess": "cylinder", "points": 4120 } ],
  "fits": [ { "region": 3, "kind": "cylinder", "params": { "radius_mm": 1.62 },
    "rms_mm": 0.21, "accepted": true,
    "user_edit": { "param": "radius_mm", "from": 1.62, "to": 1.60, "reason": "caliper" } } ],
  "conversion": { "strategy": "primitives", "ok": true, "refused": null,
    "features": [ { "type": "extrude", "distance_mm": 18.0 } ],
    "deviation": { "max_mm": 1.9, "mean_mm": 0.31, "p95_mm": 0.8 } },
  "commands": [ { "t_ms": 0, "name": "scan.align", "ok": true } ],
  "downstream": { "parts_designed_around": ["body:Case"], "inspection_record": null,
    "test_record": null, "fabricated": false },
  "payload": { "mesh": "blob://.../mesh.ply.zst", "region_samples": "blob://.../regions.npz",
    "photos": "blob://.../photos/ (optionnel, lourd)" }
}
```

Signaux d'apprentissage : régions acceptées ou corrigées (segmentation sur vrais scans bruités),
écart cote de référence contre scan (biais d'échelle par capteur, taille, matière), primitives
retouchées (ajustement), conversions refusées et écarts (reconstruction d'arbre), journal des
commandes (comment un humain passe du maillage au solide). Retirés avant envoi : géotag GPS
(SomaScan géotague tout), visages et personnes masqués sur les photos.

## 6. Interfaces

- Boucle 1, test physique : le scan donne la géométrie réelle (pièce déformée, montage réel) que
  la simulation recalée utilise ; un essai sur une pièce scannée référence `test_record`.
- Boucle 3, contrôle de la pièce fabriquée : même capture, même `scan.align` (mode `to_body`) et
  même `scan.deviation`. La boucle 2 possède ces trois briques ; la boucle 3 les consomme et
  ajoute tolérances, rapport et verdict. Le champ `inspection_record` relie les deux.
- Boucle 4, kit capteur : la sonde ou le pied à coulisse BLE fournit `scan.scale` et les
  confirmations de cotes (`source: probe`), sans saisie manuelle. Format d'échange à fixer avec
  la boucle 4.
- Boucle génératif : `scan.envelope` donne volumes interdits et surfaces d'appui ; les primitives
  ajustées donnent les interfaces imposées (alésage, plan de fixation) ; le juge
  « fabrication et physique » reçoit l'écart du scan comme incertitude sur ces interfaces.
- Pistes parent : B (noms persistants : les fonctions `ScanFit` doivent survivre à un rescan ;
  limites du boîtier en règles DRC alimentées par `scan.envelope`), C (l'agent appelle les
  commandes `scan.*`, ex. « fais un boîtier pour cette carte avec 1 mm de jeu »).

## 7. Ce qui existe et ce qui manque

### Existe dans SomaScan (`/Users/quentin/Desktop/Soma/SomaScan/Packages/ScanKit/Sources/`)

- `ScanCapture/LidarCaptureSession.swift`, `ObjectCapture.swift`, `TrueDepthCapture.swift`,
  `RoomCapture.swift`, `CaptureCoach.swift` : les modes de capture et le coach.
- `ScanCore/Fusion/` : `TSDFVolume.swift`, `SurfaceNets.swift`, `PoseRefiner.swift`,
  `TextureAtlas.swift`, `CoverageMap.swift`, `MemoryBudget.swift`.
- `ScanCore/Photogrammetry/` : `ObjectHD.swift` (poses, intrinsèques, raffinage, atlas 8K),
  `MeshRefiner.swift`, `PhotoSet.swift`.
- `ScanCore/Geometry/` : `Watertight.swift`, `DetailSolid.swift` (solide imprimable, `PrintCheck`).
- `ScanCore/Parametric/PrimitiveFitter.swift`, `ParametricModel.swift`,
  `ParametricExporters.swift` : plans, cylindres, sphères ; export script Fusion et OpenSCAD.
- `ScanCore/Export/MeshExporters.swift`, `ThreeMF.swift` : PLY, OBJ, STL, 3MF en mm.

### Existe dans ViaForm (`engines/solidcraft/crates/`)

- `engine/src/cmd/file.rs` : `file.insert_mesh` (STL, OBJ, 3MF, glTF, PLY).
- `engine/src/cmd/point_cloud.rs` : `pointcloud.insert` et `edit` (PLY, XYZ, PTS).
- `engine/src/cmd/mesh.rs` + `kernel/src/mesh_convert.rs` : `mesh.convert`, prismatique seulement.
- `engine/src/cmd/sketch_project.rs` : `sketch.fit_curves_to_section` (section ajustée en droites
  et arcs).
- `engine/src/cmd/compare.rs` : `inspect.compare` (écarts max, moyen, régions colorées).
- `engine/src/cmd/section.rs` : `inspect.section`. `kernel/src/meshbody.rs` : corps maillés.
- `core/src/scene.rs` et `apple/Shared/Model/ImportCheck.swift` : rendu propre des maillages
  importés et import sans fenêtre (commit `54a328e`).

### Manque

- Lecture du paquet `.vfscan` et des métadonnées (méthode, capteur, poses) ; USDZ non lu.
- Échelle, alignement ICP, segmentation, ajustement de primitives en Rust.
- Conversion `primitives` et `features` ; la conversion actuelle refuse toute forme libre.
- Enveloppe décalée fermée en Rust ; surface libre B-spline ajustée sur une région.
- Capture dans l'app ViaForm iOS (pas de clé caméra dans `apple/project.yml`), groupe d'outils
  Scan sur iPad, onglet MESH sur Mac.
- Paquet ScanKit autonome, licence, version.
- Enregistrement `viaform.scan/1`, envoi Azure, modèles appris.

## 8. Étapes livrables

| Étape | Contenu | Critère de fin vérifiable |
|---|---|---|
| E0 | Banc de précision : une cale étalon imprimée (plans, cylindres, sphère, trous connus), une carte, une pièce HandKit, scannées en LiDAR, TrueDepth, Object Capture iPhone et Mac | Tableau moyenne et p95 par méthode et taille, mesuré par `inspect.compare` contre la CAO, versé dans ce dossier ; section 3.2 remplacée par les chiffres mesurés |
| E1 | `scan.insert`, format `.vfscan` (maillage PLY ou GLB, `scan.json`, photos et poses en option) | Un scan SomaScan de la cale s'ouvre sur Mac et iPad ; `--import-check` passe ; boîte englobante à moins de 2 % du pied à coulisse |
| E2 | `scan.scale`, `scan.align`, `scan.section_sketch` | Après une cote de référence, une deuxième cote mesurée tombe dans le budget E0 ; l'esquisse de section s'extrude sans retouche |
| E3 | Port Rust du RANSAC, `scan.segment`, `scan.fit`, fonction `ScanFit` | Tests synthétiques portés de `ParametricTests.swift` verts dans `cargo test` ; sur la cale, normales à moins de 0,5° et rayons dans le budget E0 |
| E4 | `scan.to_solid` (`prismatic` puis `primitives`), `scan.deviation`, outils Mac et iPad | La cale devient un solide avec historique ; changer un diamètre de trou reconstruit ; p95 de l'écart sous 1 mm en Object Capture |
| E5 | Paquet ScanKit autonome, capture dans ViaForm iPhone et iPad | Une capture sur iPhone 17 Pro Max arrive dans le projet ouvert sur iPad directement et sur Mac par iCloud ou AirDrop, sans passer par SomaScan |
| E6 | `scan.envelope`, liens génératif et DRC, cas boîtier et support | Boîtier de la carte scannée imprimé : la carte entre avec le jeu prévu ; support de pièce HandKit : jeu mesuré sous 1 mm (contrôle par la boucle 3) |
| E7 | `scan.record`, envoi Azure, premier modèle (correction d'échelle par capteur) | Enregistrements valides contre le schéma ; sur des scans tenus à part, l'erreur d'échelle sans cote baisse d'au moins moitié |
| E8 | Stratégie `features` (cloud, payante) | Sur 20 pièces fraisées ou tournées du banc, au moins 12 arbres valides avec p95 sous 1 mm ; chaque refus est expliqué |

## 9. Risques et questions pour Quentin

- R1 / Q1. Plafond de précision : un téléphone ne fait pas de la métrologie (±1 cm en LiDAR,
  0,3 à 1 mm au mieux en photogrammétrie mise à l'échelle). Valides-tu la règle « cote de
  référence demandée, et cotes critiques confirmées au pied à coulisse ou par la sonde » ?
- R2 / Q2. ScanKit : extraction en dépôt public MIT/Apache (base open core) partagé par SomaScan
  et ViaForm, ou copie embarquée dans ViaForm comme DesignBridge dans OnePass ?
- R3 / Q3. Pièces libres (main, robot) : le noyau refuse la conversion libre. Option rapide :
  enveloppe maillée fermée pour imprimer, sans B-rep. Option longue : surfaces B-spline ajustées
  par région (classe Design X Mesh Fit). Laquelle d'abord ?
- R4 / Q4. Données communes : les photos et scans d'environnement montrent des lieux, des gens,
  des pièces de clients. On retire GPS et visages ; envoie-t-on les photos brutes (lourdes) ou
  seulement maillages et échantillons par région ?
- R5 / Q5. Partage gratuit et payant : `prismatic` et `primitives` dans la base ouverte,
  `features` et la photogrammétrie cloud en payant ; la photogrammétrie Mac complète reste-t-elle
  gratuite ?

## Sources

1. Luetzenburg, Kroon, Bjørk, « Evaluation of the Apple iPhone 12 Pro LiDAR for an application in
   geosciences », Scientific Reports 2021 : https://www.nature.com/articles/s41598-021-01763-9
2. Yanchuk, Geodetski vestnik 70/1 : https://geodetski-vestnik.com/arhiv/70/1/47_Yanchuk.pdf
3. ISPRS Archives XLIII-B4-2022-303 :
   https://isprs-archives.copernicus.org/articles/XLIII-B4-2022/303/2022/isprs-archives-XLIII-B4-2022-303-2022.pdf
4. Vogt, Rips, Emmelmann, « Comparison of iPad Pro's LiDAR and TrueDepth capabilities with an
   industrial 3D scanning solution », Technologies 9(2) 25, 2021 (page refusée au robot, chiffres
   lus via FIG 2022) : https://www.mdpi.com/2227-7080/9/2/25 ;
   https://www.fig.net/resources/proceedings/fig_proceedings/fig2022/papers/ts03g/TS03G_zaczek-peplinska_kowalska_11458.pdf
5. « Assessment of Apple's object capture photogrammetry API for rapidly creating research quality
   cultural heritage 3D models » : https://pmc.ncbi.nlm.nih.gov/articles/PMC11637407/
6. HCU Hambourg, ISPRS Archives XLVIII-2-W8-2024-211 :
   https://isprs-archives.copernicus.org/articles/XLVIII-2-W8-2024/211/2024/
7. Polycam, « How accurate are Polycam scans » :
   https://learn.poly.cam/hc/en-us/articles/50434745985556-How-Accurate-Are-Polycam-Scans
8. Geomagic Design X, revendeurs : https://www.goengineer.com/en-us/blog/geomagic-design-x-features-and-tutorials ;
   https://hawkridgesys.com/blog/hybrid-modeling-with-geomagic-design-x
9. Backflip pour Fusion : https://www.autodesk.com/products/fusion-360/blog/backflip-add-in-autodesk-fusion/ ;
   https://develop3d.com/ai/backflip-ai-reverse-engineering/ ;
   https://www.engineering.com/welcome-to-the-vibe-cad-era/
10. Shapr3D, formats : https://www.shapr3d.com/product/cad-file-types ; forum :
    https://discourse.shapr3d.com/t/working-with-scanned-mesh/12293
11. Liu et al., Point2CAD, CVPR 2024 :
    https://openaccess.thecvf.com/content/CVPR2024/papers/Liu_Point2CAD_Reverse_Engineering_CAD_Models_from_3D_Point_Clouds_CVPR_2024_paper.pdf
12. View2CAD, 2025 : https://arxiv.org/pdf/2504.04000
