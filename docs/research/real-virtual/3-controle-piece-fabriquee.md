# Boucle 3 : contrôle de la pièce fabriquée

Date : 2026-11-27. Statut : document de conception, rien n'est codé. Alimente la spec parent du
pilier « du réel au virtuel ». Boucles sœurs : (1) test physique qui recale la simulation, (2) scan
vers CAO, (4) kit capteur connecté. Elles sont citées ici, pas conçues.

## 1. But

La pièce sort de l'imprimante. L'utilisateur la mesure (scan, pied à coulisse), ViaForm la recale
sur le modèle, montre la carte des écarts et dit **conforme, non conforme ou indéterminé** pour
chaque tolérance. Chaque contrôle enrichit le profil de déformation du couple machine + matériau +
réglages : la fabrication suivante part pré-compensée, et le juge génératif reçoit une note réelle
de fabricabilité.

## 2. Parcours utilisateur

**Préparation (une fois par profil, Mac ou iPad).**
1. Make (piste A, lot A5) sait déjà quelle machine, quel matériau, quels réglages. Un profil
   `machine + matériau + réglages` existe dès le premier dossier Make (ex. « Bambu A1, PETG Basic,
   buse 0,4, couche 0,2, PEI texturé »).
2. Option recommandée : ViaForm génère une **pièce témoin** pour ce profil (étape E0) avec cotes
   connues, trous de 3 à 10 mm, parois, longueur 100 mm et plus, une tour Z. L'utilisateur l'imprime
   et la mesure au pied à coulisse : le profil a ses premiers chiffres (retrait XY, Z, trous).

**Contrôle d'une pièce (iPhone puis Mac ou iPad).**
1. iPhone, onglet Contrôler : choisir la pièce dans la liste des fabrications du projet (lue dans le
   `manifest.json` du dossier Make). La révision et le profil sont repris, rien à ressaisir.
2. Poser la pièce sur le **tapis de mesure** (plaque à marqueurs codés et trois billes d'acier de
   diamètre connu), face d'impression en bas : l'orientation d'impression sert d'alignement initial.
3. Capture guidée (ScanKit, mode photos Object Capture) : 40 à 120 photos en tournant, avec les
   conseils du `CaptureCoach`. Si la pièce est brillante ou translucide, l'app demande un spray
   matifiant et le note dans l'enregistrement.
4. Cotes critiques : l'app liste les caractéristiques qu'un scan téléphone ne peut pas juger (section
   3) et demande de les prendre au pied à coulisse Bluetooth. Chaque valeur arrive seule dans la
   bonne case (boucle 4 ou pied à coulisse BLE direct).
5. Les photos partent vers le Mac du même compte (ou restent sur l'iPhone en mode réduit, section 3).
6. Mac : reconstruction en détail complet, mise à l'échelle par les billes, recalage, carte des écarts
   colorée sur la pièce, tableau des caractéristiques avec verdict. Bouton « Enregistrer le contrôle ».
7. Si non conforme : ViaForm propose « Compenser la prochaine fabrication » (aperçu de la géométrie
   compensée et de l'écart résiduel attendu) ou « Corriger le modèle » (ouvre la cote fautive).

**iPad (identique Shapr3D dans la grammaire).** Mêmes étapes 6 et 7 : carte des écarts au doigt,
sonde au Pencil (toucher un point affiche l'écart signé), carte de paramètres pour les tolérances.
L'iPad peut aussi capturer (caméra arrière) mais reconstruit en détail réduit, comme l'iPhone.

**Mac (identique Fusion).** Menu INSPECT, entrée « Manufactured Part Check » à côté de Measure et
Interference. Dialogue à onglets Scan, Align, Tolerances, Result, aperçu en direct dans la vue,
résultat dans le navigateur (« Check 3 (Palm v14) ») et dans la timeline du projet (pas du design).

**iPhone (version réduite).** Capture, saisie des cotes au pied à coulisse, lecture du verdict et de
la carte une fois calculée. Pas de réglage d'alignement ni d'édition de tolérances.

## 3. Faisabilité honnête

**Ce qu'on cherche à mesurer.** Sur une imprimante FDM grand public, l'erreur typique est de l'ordre
de 0,4 à 0,6 % en XY (0,5 mm sur 100 mm pour une A1 en PETG), plus forte en relatif sur les petits
détails (4,83 mm au lieu de 5) [non vérifié : retours d'utilisateurs, forum Bambu]. Le gauchissement
d'une barre peut atteindre 5,5 mm sans compensation (GraphCompNet, arXiv 2502.09652). Pour un trou
d'ajustement de 3 mm, l'écart utile est 0,1 mm. Règle de métrologie : l'incertitude de mesure doit
rester sous le quart, idéalement le dixième, de la tolérance.

| Moyen | Précision publiée | Usage dans la boucle |
|---|---|---|
| LiDAR iPhone (ARKit) | ± 1 cm absolu, objets de plus de 10 cm (Luetzenburg et al., Sci. Rep. 2021) | Aucun pour le contrôle. Détection grossière seulement |
| TrueDepth (caméra avant) | maillage 1 à 3 mm (commentaire de `TrueDepthCapture.swift`, mesure interne) [non vérifié] | Aucun pour le contrôle |
| Object Capture sur iPhone | iOS limité au niveau `.reduced` (commentaire `ObjectCapture.swift`); 0,2 à 0,5 mm d'écart moyen sur des pièces de quelques cm quand l'échelle vient d'une longueur connue, photos reflex (PMC11637407) [non vérifié pour l'iPhone] | Aperçu sur l'iPhone, verdict indicatif |
| Photos iPhone, reconstruction complète, barres d'échelle étalonnées | écart type 0,04 mm (dalle plate), 0,10 mm (figurine de 140 mm), 0,8 mm (objet de 380 mm à cavités), contre un ATOS 5 (Kersten et al., ISPRS 2024) | Carte des écarts, retrait et gauchissement sur pièces de 50 à 200 mm |
| Pied à coulisse BLE (Sylvac S_Cal EVO, GATT SDS/SMS documenté) | résolution 0,01 mm, exactitude constructeur environ 0,02 à 0,03 mm [non vérifié] | Cotes critiques, trous, épaisseurs, pièces de moins de 50 mm |
| Scanner à lumière structurée de bureau | quelques centièmes annoncés [non vérifié] | Import de fichier, même chaîne derrière |

**Conclusions.**
- L'iPhone seul (LiDAR, TrueDepth) ne juge aucune tolérance mécanique. Le dire dans l'app.
- Les **photos** de l'iPhone, reconstruites au détail complet sur Mac (l'API Apple sur macOS dépasse
  le niveau `.reduced` d'iOS) et mises à l'échelle par des références connues, approchent 0,1 mm
  d'écart type sur 100 à 150 mm. Assez pour le retrait global et le gauchissement, insuffisant pour un
  ajustement de 3 mm.
- **L'échelle est le point faible.** Sans référence, la photogrammétrie n'a pas d'échelle et une
  erreur de 0,5 % se confond avec le retrait qu'on veut mesurer. D'où trois billes d'acier de
  roulement (classe G10 ou mieux, diamètre garanti au micron près, quelques euros) fixées sur le
  tapis : Rust ajuste des sphères dans le nuage, en tire l'échelle et un contrôle de qualité de la
  capture (diamètre et distance entre billes retrouvés ou capture rejetée). Les essais par sphères et
  plans suivent l'esprit de VDI/VDE 2634-3.
- PETG brillant, translucide ou noir : la photogrammétrie échoue sans texture. Spray matifiant
  (poudre volatile) ou mouchetis. Champ obligatoire dans l'enregistrement.
- Pièces de moins de 50 mm et tolérances sous 0,2 mm : pied à coulisse ou palpeur via le kit capteur.
  Le scan sert alors à la forme générale, le verdict vient des contacts.
- Le bruit du scan gonfle les défauts de forme (planéité mesurée = vraie + bruit). Une tolérance de
  forme sous 4 fois l'incertitude de la capture rend « indéterminé », jamais « conforme ».

**Matériel en plus, par ordre de valeur :** tapis de mesure (plaque rigide imprimée avec marqueurs
ArUco ou AprilTag et trois billes), pied à coulisse BLE, spray matifiant, plateau tournant (confort).
Option pro : import d'un scanner externe ou d'une MMT.

## 4. Composants

### 4.1 Cœur Rust : nouveau crate `inspect/` (licence MIT OR Apache-2.0 pour la base)

Toutes les actions sont des commandes du moteur avec schéma typé (`core/src/commands.rs`),
appelées par `bridge/src/inspect.rs` (`vf_inspect_call`, sur le modèle de `vf_drawing_call`). Les
calculs longs (recalage, carte, ajustement de profil) tournent sur `core::flow::Worker` avec
progression et annulation. Unités : mm, degrés, repère du design (Z haut). ScanKit écrit en mètres,
Y haut : la conversion est faite une fois, à l'import, dans Rust.

| Commande | Paramètres (schéma) | Réponse |
|---|---|---|
| `inspect.check.new` | `part` (corps, nom persistant), `revision`, `make_item` (id du manifeste Make), `profile_id` | `check_id` |
| `inspect.scan.import` | `check_id`, `path`, `format` (`ply`, `obj`, `usdz`, `stl`, `3mf`), `source` (`photo_full`, `photo_reduced`, `lidar`, `truedepth`, `external`), `units`, `up_axis` | sommets, triangles, boîte |
| `inspect.scale.solve` | `check_id`, `method` (`spheres`, `markers`, `known_length`), `sphere_diameter_mm`, `sphere_spacing_mm` | facteur, incertitude d'échelle, capture acceptée ou non |
| `inspect.align` | `check_id`, `method` (`datums`, `best_fit`, `markers`), `datums` (faces A, B, C par nom persistant), `allow_scale` (toujours `false`), `crop_mm` | transformation rigide, RMS, points retenus |
| `inspect.deviation` | `check_id`, `max_distance_mm`, `signed` (bool), `patch_mm` (moyenne locale anti-bruit) | carte par sommet, histogramme, moyenne, écart type, pire zone (`Spot`) |
| `inspect.feature.fit` | `check_id`, `face` (nom persistant), `kind` (`plane`, `cylinder`, `sphere`, `circle`), `criterion` (`least_squares`, `minimum_zone`) | dimension, forme, position, incertitude |
| `inspect.measure.add` | `check_id`, `characteristic` (id), `value_mm`, `instrument` (id, type), `uncertainty_mm` | caractéristique mise à jour |
| `inspect.judge` | `check_id`, `tolerances` (`drawing`, `profile_default`, `explicit`), `decision_rule` (`iso14253_guard`, `simple`) | verdict global et par caractéristique |
| `inspect.report` | `check_id`, `format` (`pdf`, `json`, `csv`) | chemin |
| `inspect.record` | `check_id`, `share` (bool, vrai par défaut selon la décision du modèle commun) | enregistrement écrit, mis en file d'envoi |
| `compensate.artifact.generate` | `profile_id`, `size` (`s`, `m`, `l`) | corps témoin + liste des caractéristiques attendues |
| `compensate.profile.fit` | `profile_id`, `model` (`scale`, `scale_holes`, `field`), `checks` (ids) | paramètres du profil, résidu croisé |
| `compensate.preview` | `part`, `profile_id` | maillage compensé, écart résiduel attendu par sommet |
| `compensate.apply` | `make_item`, `target` (`slicer_params`, `mesh`) | 3MF réécrit, version du profil citée dans le manifeste |

**Algorithmes.**
- Recalage : alignement initial par l'orientation d'impression et les marqueurs, puis ICP point à
  plan (Besl et McKay 1992; Chen et Medioni 1992) sur une grille uniforme de triangles (celle de
  `checks.rs`). **Jamais d'échelle libre** : un recalage avec échelle absorberait le retrait mesuré.
  Deux résultats affichés : alignement sur références (ce que dit le dessin) et meilleur ajustement
  (pour voir la forme seule). Le meilleur ajustement aux moindres carrés donne de faux rejets en
  planéité : critère de zone minimale pour les tolérances de forme (FARO; NISTIR 4509).
- Décision : règle ISO 14253-1 avec bande de garde. Conforme si mesure et incertitude restent dans la
  tolérance, non conforme si elles en sortent entièrement, indéterminé sinon.
- Tolérances : celles des mises en plan (piste A, lot A4, ajustements ISO 286 sur cotes associatives
  par nom persistant), sinon une tolérance par défaut du procédé tenue dans le profil (ex. ± 0,2 mm
  FDM), modifiable.
- Compensation, trois niveaux de modèle :
  1. `scale` : facteur par axe. Écrit dans les réglages du slicer (3MF) ou en mise à l'échelle.
  2. `scale_holes` : plus correction des contours et des trous (équivalents des réglages slicer de
     compensation de trous et de contours XY).
  3. `field` : champ de déplacement fonction de la position sur le plateau, de la hauteur, de
     l'épaisseur locale (`maps.rs` la calcule déjà), du porte-à-faux et de la distance au bord.
     Moyenne sur plusieurs pièces pour filtrer le bruit (Jadayel et al. 2020 : 5 pièces sacrifiées
     ramènent l'écart au tiers environ), puis champ inverse appliqué au maillage avant export 3MF.
     Un réseau appris réduit l'écart absolu moyen de 88,5 % sur une géométrie complexe (Jadayel et
     Khameneifar 2025) [non vérifié : une seule source].

### 4.2 Swift (`apple/Shared/Inspect/`, nouveau)

- Capture : réutilise ScanKit (`ObjectCapture.swift`, `PhotoSet.swift`, `CaptureCoach.swift`) comme
  dépendance Swift Package, sans copie. Détection des marqueurs pour l'alignement initial et la
  validation de la capture (Vision).
- Reconstruction : `PhotogrammetrySession` (RealityKit) en détail complet sur Mac, réduit sur iPhone
  et iPad. Le maillage produit est le seul objet passé au cœur (`inspect.scan.import`).
- Pied à coulisse BLE : client CoreBluetooth du service GATT SDS de Sylvac, ou flux du kit capteur
  (boucle 4). Swift ne fait que transporter la valeur vers `inspect.measure.add`.
- Affichage : carte des écarts peinte par sommet comme les cartes de Generate
  (`apple/Shared/Generate/GenerateMaps.swift`), échelle de couleur divergente centrée sur 0, sonde
  au clic ou au Pencil, tableau des caractéristiques, dialogue INSPECT (Mac) et carte de paramètres
  (iPad).

### 4.3 Cloud (Azure, payant)

- Réception des enregistrements (`inspect.record`) dans un stockage Blob, index Postgres.
- Entraînement du **modèle commun de déformation** : à partir de tous les contrôles, prédire le champ
  de déplacement pour un profil, y compris un profil jamais vu (a priori par machine, matériau,
  réglages proches). Servi par `compensate.prior` (lecture), utilisé quand un profil local a moins
  de 3 contrôles.
- Relais photos iPhone vers Mac quand ils ne sont pas sur le même réseau.

## 5. Données enregistrées pour le modèle commun

Un enregistrement par contrôle, écrit dans le `.viaform` (`inspect/checks/<id>.json` plus le
maillage du scan en binaire voisin) et envoyé au cloud. Les cartes sont échantillonnées sur le
maillage du modèle, pas sur le scan, pour être comparables d'une pièce à l'autre.

```json
{
  "schema": "viaform.inspect.record/1",
  "check_id": "uuid", "created": "2026-11-27T10:12:00Z",
  "part": { "name": "palm", "revision": 14, "fingerprint": "sha256:...",
            "bbox_mm": [92.0, 71.5, 38.0], "volume_mm3": 61234.0, "mesh_ref": "model.vfmesh" },
  "made": { "make_item": "palm.3mf", "manifest_fingerprint": "sha256:...",
            "machine": { "vendor": "Bambu Lab", "model": "A1", "nozzle_mm": 0.4, "serial_hash": "..." },
            "material": { "family": "PETG", "brand": "Bambu", "product": "PETG Basic", "lot": null,
                          "dry_hours": null },
            "settings": { "layer_mm": 0.2, "walls": 3, "infill": 0.15, "bed_c": 70, "nozzle_c": 255,
                          "plate": "textured_pei", "slicer": "Bambu Studio 2.x", "hash": "sha256:..." },
            "placement": { "build_dir": [0, 0, 1], "plate_xy_mm": [128.0, 96.0], "rotation_deg": 0 },
            "compensation": { "profile_id": "a1-petg-02", "profile_version": 3, "model": "scale_holes" },
            "environment": { "room_c": 21.5, "humidity": 0.48, "source": "kit_capteur" } },
  "capture": { "source": "photo_full", "device": "iPhone 17 Pro", "photos": 84, "matte_spray": true,
               "scale": { "method": "spheres", "factor": 1.00041, "u_mm": 0.03 },
               "align": { "method": "datums", "datums": ["F2:bottom", "F7:side:l1", "F9:side:l2"],
                          "rms_mm": 0.06, "points": 412000 } },
  "deviation": { "signed_mean_mm": -0.21, "std_mm": 0.14, "p95_abs_mm": 0.41,
                 "per_vertex_mm": "deviation.f32", "histogram": { "bin_mm": 0.05, "counts": [] } },
  "characteristics": [
    { "id": "D1", "kind": "diameter", "ref": "F12:hole", "nominal": 3.0, "tol": [0.0, 0.1],
      "measured": 2.86, "u": 0.02, "instrument": "caliper_ble", "verdict": "nonconforming" },
    { "id": "P1", "kind": "flatness", "ref": "F2:bottom", "tol": [0.0, 0.3], "measured": 0.27,
      "u": 0.12, "instrument": "scan", "verdict": "indeterminate" } ],
  "verdict": "nonconforming",
  "user": { "accepted_anyway": false, "note": "" },
  "consent": { "shared_model": true }
}
```

## 6. Interfaces

- **Boucle 1 (test physique).** Même notion de profil machine + matériau + réglages et même format
  d'incertitude. La boucle 3 fournit la géométrie telle que fabriquée (maillage recalé, épaisseurs
  réelles) pour que la simulation recalée parte de la vraie pièce. La boucle 1 rend à la boucle 3 les
  pièces témoins qui ont aussi servi à un essai.
- **Boucle 2 (scan vers CAO).** Capture, reconstruction, échelle par sphères, import et ICP sont
  communs. Proposition : un seul jeu de primitives (nuage, ICP, ajustement de sphères, plans,
  cylindres) dans un crate partagé, propriétaire à fixer dans la spec parent. La boucle 2 produit un
  CAO à partir du scan; la boucle 3 compare un scan à un CAO existant.
- **Boucle 4 (kit capteur).** Lui demande : un flux `measurement` (valeur, unité, instrument,
  incertitude, horodatage) pour pied à coulisse, comparateur ou palpeur, et les grandeurs
  d'ambiance (température, humidité de la bobine) pour le champ `environment`.
- **Boucle génératif.** Le juge reçoit deux choses. Avant fabrication : l'écart prédit par le profil
  pour la forme candidate, converti en probabilité de conformité aux tolérances, qui entre dans la
  note fabrication à côté de `checks.rs`. Après fabrication : le verdict réel, étiquette
  d'apprentissage de la candidate. L'esthétique (poids faible) ne repêche jamais une pièce que ce
  critère fait échouer.
- **Piste A.** Make (A5) fournit `manifest.json`, profil et 3MF; la compensation réécrit le 3MF et
  le manifeste cite la version du profil. Les mises en plan (A4) fournissent les tolérances.
  Piste B : les noms persistants rendent les références de faces stables entre révisions.

## 7. Existant et manques

**Existe et se réutilise.**
- `generative/src/solid/checks.rs` : grille uniforme de triangles, lancer de rayons (Amanatides et
  Woo, Möller et Trumbore), `Status`, `Check`, `Spot` réutilisables pour la carte et le verdict.
- `generative/src/solid/maps.rs` : cartes par sommet (épaisseur, porte-à-faux), entrées du modèle
  `field`.
- `generative/src/solid/export.rs` : écrivain 3MF (`three_mf`), un seul objet, sans métadonnées
  d'impression. `iso.rs` : `volume`, `is_closed`, `is_manifold` pour valider un scan importé.
- `core/src/flow/revision.rs` : révisions avec empreinte, base pour lier un contrôle à une révision.
  `core/src/flow/jobs.rs` : travaux longs. `core/src/commands.rs` : schémas typés.
- `engines/solidcraft/crates/doc/src/persistent_name.rs` : noms de faces (`F2:top`) pour citer
  références et caractéristiques.
- `apple/Shared/Model/DesignModel.swift:844` importe déjà `stl`, `obj`, `3mf`, `ply`, `glb` en corps
  maillé. `apple/Shared/Generate/GenerateMaps.swift` peint des cartes par sommet.
- SomaScan (`/Users/quentin/Desktop/Soma/SomaScan/Packages/ScanKit`) : capture photos et LiDAR,
  `PhotoSet` (poses et intrinsèques), `ObjectHD` (raffinement photométrique), `PointCloud`,
  `PrimitiveFitter` (RANSAC plans, cylindres, sphères), écrivain 3MF. Unités : mètres, Y haut.

**Manque.**
- Tout le crate `inspect/` : import de scan en mm, ajustement de sphères pour l'échelle, ICP point à
  plan, carte signée, ajustement de caractéristiques (moindres carrés et zone minimale), règle de
  décision, rapport, enregistrement.
- Profils machine + matériau + réglages : Make n'en a pas encore (`apple/Desk/StageDetail.swift:819`
  ne fait que des exports). Le 3MF n'a ni réglages slicer ni métadonnées d'impression (piste A5).
- Pièce témoin paramétrique et sa liste de caractéristiques.
- Écrivain 3MF avec réglages slicer (format projet Bambu Studio et PrusaSlicer) pour `slicer_params`.
- Client BLE pied à coulisse, tapis de mesure (dessin, impression, validation), UI INSPECT.
- Format `.viaform` : dossier `inspect/` (montée de version coordonnée avec les pistes A et B).
- Cloud : ingestion, entraînement, service `compensate.prior`.

## 8. Étapes livrables

| Étape | Contenu | Critère de fin vérifiable |
|---|---|---|
| E0 | Pièce témoin, profil, saisie manuelle au pied à coulisse, modèle `scale_holes`, écriture dans le 3MF | Sur A1 + PETG : erreur sur la longueur de 100 mm et sur les trous de 3 à 10 mm mesurée au pied à coulisse, avant et après compensation; après < 0,1 mm (avant attendu vers 0,5 mm) |
| E1 | `inspect.scan.import`, `scale.solve` (sphères), `align`, `deviation`, carte sur Mac | Test synthétique : maillage déplacé de 0,30 mm et bruité, écart retrouvé à 0,02 mm près, échelle à 0,05 % près. Cas réel : scan du socle MirrorCam v5.1 recalé, RMS affiché |
| E2 | `feature.fit`, tolérances des mises en plan, `judge` ISO 14253-1, rapport PDF | Test : caractéristique sous 4 fois l'incertitude rend « indéterminé »; jeu de cas conforme, non conforme, indéterminé vérifié; rapport ouvert sans erreur |
| E3 | Capture guidée iPhone avec tapis, reconstruction complète sur Mac, affichage iPad | Billes retrouvées à 0,05 mm près sur 3 captures de suite; carte identique (à 0,05 mm) entre Mac et iPad pour un même contrôle |
| E4 | Pied à coulisse BLE (direct Sylvac ou via kit capteur), fusion avec le scan dans le verdict | Valeur prise au pied à coulisse inscrite dans la bonne caractéristique sans saisie; contrôle d'une pièce HandKit de moins de 50 mm jugé sur contacts |
| E5 | `inspect.record` local, `compensate.profile.fit` modèle `field`, `preview`, `apply` maillage | Paume HandKit imprimée 3 fois, puis une 4e compensée : écart absolu moyen réduit d'au moins 50 %, mesuré par la même chaîne |
| E6 | Cloud : envoi, modèle commun, `compensate.prior`, note réelle au juge génératif | Nouveau profil sans contrôle : l'a priori réduit l'écart du 1er tirage par rapport à aucune compensation; le juge classe différemment deux candidates selon l'écart prédit |

Chaque étape garde `cargo test --workspace --exclude viaform-node` vert et livre Mac et iPad
ensemble (iPhone réduit à partir d'E3).

## 9. Risques et questions pour Quentin

Risques : précision téléphone surestimée par les utilisateurs (mitigé par « indéterminé » et le
contrôle par billes); PETG brillant sans spray qui ruine la capture; pré-compensation `mesh` qui
éloigne le 3MF du CAO (traçabilité assurée par la version du profil dans le manifeste); géométrie des
clients dans le modèle commun (risque grands comptes noté, non traité ici).

1. **Open core :** carte des écarts et verdict dans la base libre, compensation apprise, modèle commun
   et rapport signé dans l'offre payante. D'accord ?
2. **Tapis de mesure :** ViaForm le vend en kit (plaque, billes, pied à coulisse BLE) ou publie un
   fichier à imprimer plus une liste d'achats ?
3. **Compensation par défaut :** réglages slicer seulement (simple, réversible) ou déformation du
   maillage (plus précise, géométrie qui diffère du CAO) ?
4. **Spray matifiant :** l'imposer pour tout verdict sur pièce brillante, ou accepter un verdict
   dégradé marqué comme tel ?
5. **Scanners et MMT externes :** les importer dès E1 (ouvre aux pros tout de suite) ou après la
   chaîne iPhone ?

## Sources

- Luetzenburg, Kroon, Bjørk, « Evaluation of the Apple iPhone 12 Pro LiDAR for an application in
  geosciences », Sci. Rep. 11 (2021). https://pmc.ncbi.nlm.nih.gov/articles/PMC8593014
- Kersten, Sönksen, Przybilla, « Geometric accuracy investigations of mobile phone devices in the
  laboratory using high-precision reference bodies », ISPRS Archives XLVIII-2/W8 (2024), tables 3 et
  4. https://isprs-archives.copernicus.org/articles/XLVIII-2-W8-2024/211/2024/
- Évaluation de l'API Object Capture d'Apple pour le patrimoine. https://pmc.ncbi.nlm.nih.gov/articles/PMC11637407/
- Jadayel et al., compensation par moyenne de pièces sacrifiées (2020). https://publications.polymtl.ca/9400/1/2020_Jadayel_Improving_Geometric_Accuracy_3D_Printed.pdf
- Jadayel, Khameneifar, compensation par CNN (2025). https://publications.polymtl.ca/64960/
- GraphCompNet, prédiction et compensation de déformation. https://arxiv.org/pdf/2502.09652
- FARO, évaluation de la planéité, moindres carrés contre zone minimale. https://www.faro.com/en/Resource-Library/Article/how-to-evaluate-flatness-in-gd-t
- NIST IR 4509, algorithmes de zone minimale. https://nvlpubs.nist.gov/nistpubs/Legacy/IR/nistir4509.pdf
- Retours A1 + PETG, précision dimensionnelle [non vérifié]. https://forum.bambulab.com/t/problem-with-dimensional-accuracy-on-the-a1/96198
- Sylvac, profils GATT SDS et SMS. https://pypi.org/project/sylvac-measure/0.2.1/ et https://haller-erne.github.io/ogs/tools/misc/sylvac
- Besl et McKay, « A method for registration of 3-D shapes », IEEE PAMI 1992; Chen et Medioni,
  « Object modelling by registration of multiple range images », 1992; ISO 14253-1 (règles de
  décision); VDI/VDE 2634-3 (essais de systèmes optiques 3D).
