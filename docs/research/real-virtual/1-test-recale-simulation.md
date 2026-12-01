# Boucle réel-virtuel 1 : le test physique recale la simulation

Date : 2026-11-27. Statut : document de conception pour la spec parent du pilier « du réel au
virtuel ». Rien n'est codé. Boucles sœurs : (2) scan vers CAO, (3) contrôle de la pièce
fabriquée, (4) kit capteur connecté. Marques : [non vérifié] = une seule source ou estimation de
ce document. Sources numérotées en section 10.

## 1. But

On imprime ou on usine une pièce, on la tape avec un petit marteau (ou on la charge avec un poids
connu), l'iPhone écoute ou filme. ViaForm en tire les fréquences propres, l'amortissement et la
flèche, recale le modèle FEA de la pièce (module effectif, anisotropie d'impression, raideur des
appuis, amortissement) et montre « avant / après » avec une incertitude. Le matériau recalé
devient un matériau du projet, et la mesure devient une vérité terrain pour le juge génératif et
pour le modèle commun.

## 2. Parcours utilisateur

**Mac ou iPad, préparer (30 s).**
1. Pièce ouverte (corps du projet ou STL). Menu Simulate > « Tester la pièce réelle ».
2. Dialogue `test.plan` : matériau déclaré, réglages d'impression (imprimante, buse, couche,
   remplissage, orientation), appui (« libre » : pièce posée sur mousse ou pendue à un
   élastique ; « encastrée » : choisir la face serrée), capteur (micro, vidéo, IMU, kit).
3. ViaForm calcule les 6 premiers modes et dessine sur la pièce : où taper (ventre des modes
   visés), où tenir ou suspendre (lignes nodales), où placer le téléphone, bande attendue
   (par exemple 300 à 2 400 Hz). Il dit aussi si le capteur choisi voit cette bande.
4. « Envoyer à l'iPhone » : le plan passe par le fichier `.viaform` ouvert (iCloud Drive ou
   AirDrop) ou par Handoff. L'iPad peut aussi faire la mesure lui-même (micro, caméra).

**iPhone, mesurer (1 à 2 min).**
5. Écran de mesure : vue de la pièce avec le point d'impact et le point d'appui en surimpression
   (image 3D du plan, pas de RA en v1). Peser la pièce sur une balance (saisie en grammes,
   obligatoire, voir 3.4). Mesurer à la règle une ou deux cotes suggérées.
6. Micro : « Tapez 5 fois ». L'app détecte chaque coup, rejette les doubles impacts et la
   saturation, affiche le spectre en direct et un voyant de qualité par coup.
7. Vidéo 240 i/s (pièces longues ou souples) : téléphone posé sur un support, pastille ou
   motif collé sur la pièce, cadrage guidé.
8. Flèche statique : photo à vide, poser le poids, photo chargée (téléphone fixe). Une cote
   connue ou une mire imprimée donne l'échelle.
9. « Terminer » : enregistrement brut + métadonnées écrits dans le fichier, identification
   lancée tout de suite dans le cœur Rust (marche aussi sur iPhone).

**Mac ou iPad, recaler (10 s à 2 min).**
10. Panneau « Essai » : modes mesurés et calculés appariés, écart en %, amortissement par mode.
11. « Recaler » : choix des paramètres libres (cochés par défaut : module dans le plan, rapport
    hors plan / dans le plan). Résultat : valeurs, intervalle à 95 %, résidu par mode, courbe
    avant / après.
12. « Appliquer » : crée le matériau « PETG, Prusa MK4, 0,2 mm, 2026-11-27 (recalé) » dans la
    bibliothèque du projet ; les études Stress et Generate le proposent. Annulable.
13. L'enregistrement part au modèle commun (cloud) à la prochaine synchronisation.

## 3. Faisabilité honnête

### 3.1 Ce que l'iPhone mesure

| Capteur | Bande utile | Limite | Verdict |
|---|---|---|---|
| Micro, 48 kHz | environ 50 Hz à 20 kHz en mode mesure | coupe-bas matériel de bas niveau, non documenté sur les iPhone récents [4] ; pas de force mesurée | capteur principal |
| Accéléromètre CoreMotion | 0 à 50 Hz | 100 Hz maximum pour une app tierce, confirmé par Apple DTS [1] ; le téléphone (200 g) pèse sur la pièce | grandes structures seulement |
| Vidéo 240 i/s, 1080p | 0 à 100 Hz environ (Nyquist 120 Hz) | obturateur déroulant, éclairage fort | pièces longues ou souples, formes modales |
| Photo 12 à 48 Mpx | statique | tremblement, chauffe, échelle | flèche sous charge |
| LiDAR | aucune | bruit millimétrique | inutile ici |

**Micro et test au marteau : c'est le cas qui marche.** La technique d'excitation impulsionnelle
(ASTM E1876-22) tire le module d'Young de la fréquence de flexion d'un barreau ; elle donne 1 %
quand les cotes sont bien mesurées [3]. Avec le micro d'un Samsung S10 contre un micro ICP de
laboratoire, Scislo 2023 trouve 0,04 à 0,61 % d'écart sur les fréquences et 0,28 à 1,19 % sur
E (aluminium, acier, cuivre) [2] [non vérifié : un seul téléphone, trois barreaux]. Le même
standard prévient qu'un matériau anisotrope peut faire sous-estimer E jusqu'à 20 % si on
applique la formule du barreau isotrope [3] : c'est exactement pourquoi on recale un modèle FEA
anisotrope au lieu d'appliquer la formule.

**Limites du micro.** Pas de mesure de force, donc pas de fonction de transfert normée : on a
fréquences et amortissements, pas d'amplitudes modales fiables. Un point de mesure unique ne donne
pas de forme modale : l'appariement mesure / calcul repose sur l'ordre des fréquences et sur le
choix des points d'impact (taper au ventre d'un mode, tenir sur sa ligne nodale l'isole). Les
modes rapprochés (moins de 3 % d'écart) restent ambigus.

**Résolution en fréquence.** Une pièce imprimée amortit vite : à 500 Hz et 2 % d'amortissement,
la constante de temps est 1/(ζω) ≈ 16 ms [estimation]. Une FFT sur 16 ms donne des cases de
60 Hz : trop grossier. Il faut un ajustement paramétrique de sinusoïdes amorties (matrix pencil
ou ESPRIT) sur chaque coup, puis la moyenne sur 5 coups. Cible réaliste : 0,5 % en fréquence,
20 à 30 % en amortissement [estimation, à valider en étape E1].

**Vidéo.** L'extraction de mouvement par phase sur vidéo rapide identifie fréquences et formes
modales d'une poutre, validée contre vibromètre laser et accéléromètre [6]. Avec 240 i/s, seuls
les modes sous 100 Hz passent : bras de drone, longues poutres, plaques fines. La plupart des
petites pièces imprimées ont leur premier mode au-dessus de 300 Hz : la vidéo ne les voit pas.

**Flèche par corrélation d'images (DIC).** Un téléphone fait de la DIC exacte si on corrige
l'optique ; en stéréo avec un adaptateur, il égale une jauge de déformation sur une éprouvette
composite, mais la chauffe du téléphone crée des erreurs [5]. Ordre de grandeur pour nous : champ
de 100 mm sur 4 000 px = 25 µm/px ; précision sous-pixel réaliste 0,05 px, soit environ 1 à 5 µm
téléphone sur pied [estimation, non vérifié]. Une flèche de console imprimée sous 1 kg est de
0,1 à 1 mm : mesurable à 5 % près. Le mouvement du téléphone entre les deux photos est l'erreur
dominante [12] : un fond fixe dans l'image sert de référence et on soustrait son déplacement.

**IMU.** À 100 Hz et avec 200 g posés sur la pièce, l'IMU ne sert qu'aux structures lourdes
(châssis, bâti, bras robot entier). Si on l'utilise, la masse du téléphone entre dans le modèle
comme masse ponctuelle (le moteur sait le faire : `fem::add_point_masses`).

### 3.2 Ce qui exige le capteur externe (boucle 4)

- **Force** : marteau instrumenté (capteur piézo + ADC sur l'ESP32). Donne la fonction de
  transfert, donc des amplitudes et des formes modales par impact itinérant, et le critère MAC.
- **Accéléromètre collé** de quelques grammes (classe ADXL355, bande utile vers 1 kHz, résonance
  propre vers 2,5 kHz) : modes sous 50 Hz que le micro rate, mesure sans bruit ambiant.
  En usage relatif (décalages de fréquence) il se passe d'étalonnage ; en absolu, il faut un pot
  vibrant [7].
- **Plusieurs voies synchronisées** pour les formes modales d'une plaque ou d'un boîtier.
- **Force statique et déplacement** : cellule de charge et comparateur numérique, pour une flèche
  à 1 % au lieu de 5 %.
- Débit : 4 kHz × 3 axes × 20 bits ≈ 240 kbit/s, à la limite du BLE réel ; enregistrer en RAM
  sur l'ESP32 puis envoyer en rafale, comme `pod-cam` le fait déjà (mémoire SomaCam : MTU 247,
  intervalle 30 ms obtenus).

### 3.3 Ce que le recalage peut identifier

| Paramètre | Observable par | Remarque |
|---|---|---|
| E dans le plan (facteur d'échelle) | 1 fréquence + la masse | f ∝ √(E/ρ) pour un facteur uniforme : forme fermée, pas d'itération |
| Rapport E_z / E_xy (impression) | 2 modes de flexion dans deux plans | il faut deux modes qui sollicitent les couches différemment |
| G_z (cisaillement intercouche) | mode de torsion | |
| Raideur d'appui (encastrement réel) | fréquences en appui encastré vs libre | nouveau : appui élastique, absent du moteur |
| Amortissement de Rayleigh α, β | amortissement de 2 modes ou plus | le moteur n'a qu'un taux au premier mode |
| Frottement, jeu | non | non linéaire : hors v1 |

### 3.4 Pièges à dire à l'utilisateur

- **Masse obligatoire.** Les fréquences seules ne voient que E/ρ. Une balance à 0,1 g suffit.
- **Module dynamique contre module statique.** Un polymère est plus raide à 1 kHz qu'en charge
  lente (viscoélasticité). Le module tiré du tap test ne doit pas servir tel quel au calcul
  statique : on le marque `dynamic`, et le passage au statique se fait par un essai de flèche
  ou par un facteur appris dans le modèle commun. Ampleur à mesurer [non vérifié].
- **Module effectif dépend du maillage.** Le recalage absorbe l'erreur de discrétisation voxel
  et l'écart de géométrie (pièce imprimée plus grosse ou plus fine que la CAO). On enregistre la
  taille de voxel, et on recale sur la géométrie scannée quand la boucle 2 la fournit.
- Linéaire seulement : petites amplitudes, pas de contact ni de grand déplacement.

## 4. Composants

### 4.1 Cœur Rust

**Nouveau crate `testlab/` (`viaform-testlab`, MIT OR Apache-2.0, base open core).** Il dépend
de `viaform-generative` pour le modèle. Modules :

- `signal` : détection des coups, rejet (saturation, double impact), ajustement de sinusoïdes
  amorties (matrix pencil), demi-puissance et décrément logarithmique en contrôle, moyenne et
  dispersion sur les coups. Fonctions pures, déterministes au bit comme le reste du moteur.
- `vision` : suivi de points sous-pixel (corrélation normalisée + ajustement quadratique) sur
  images ou trames ; mise à l'échelle par cote connue ou mire ; soustraction du mouvement du fond.
- `plan` : modes calculés → points d'impact, points d'appui, bande, capteur conseillé.
- `pair` : appariement mesure / calcul (ordre, bande, points d'impact ; MAC si formes mesurées).
- `update` : recalage. Moindres carrés pondérés par Levenberg-Marquardt sur
  r = (f_mes − f_calc)/σ (+ flèches), sensibilités exactes des valeurs propres
  dλ/dθ = φᵀ(∂K/∂θ − λ ∂M/∂θ)φ (formes déjà normées à la masse dans `dynamics::Eigen`, donc
  presque gratuites), puis approximation de Laplace : covariance (JᵀΣ⁻¹J)⁻¹ autour de l'optimum,
  avec un a priori gaussien tiré du modèle commun quand il existe. Références : Friswell et
  Mottershead pour le recalage par sensibilités [8], Beck et Katafygiotis pour le cadre bayésien
  [9]. MCMC complet (TMCMC) seulement dans le cloud.
- `record` : construction et validation de l'enregistrement (section 5).

**Ajouts dans `generative/src/solid/` (piste B, propriétaire du crate).**
- `stress.rs` : un cas « modal » sur la pièce utilisateur, en réutilisant l'opérateur
  anisotrope et la hiérarchie déjà construits (ligne 891) et `dynamics::eigen`.
- Modes libre-libre : `eigen` résout K Y = M X, singulier sans appui. Ajouter un décalage
  (K + σM) et retirer les 6 modes rigides.
- Appui élastique (ressort par nœud sur une cible) pour recaler la raideur d'encastrement.
- Amortissement de Rayleigh à deux paramètres (α, β) au lieu d'un taux unique.
- Matériau orthotrope complet (`PrintMaterial` est isotrope transverse : suffit en v1).

**Commandes moteur (toutes avec schéma, dans `core/src/commands.rs`, travail long via
`core/src/flow/jobs.rs`).**

| Commande | Entrée (résumé) | Sortie |
|---|---|---|
| `test.plan` | `{body, material, print?, support: {kind: free\|clamp\|spring, target?}, sensor: mic\|video\|imu\|kit, modes: 6}` | `{plan_id, modes[], tap_points[], hold_points[], sensor_spot, band_hz, sensor_ok, warnings[]}` |
| `test.ingest` | `{plan_id, kind: audio\|imu\|video\|photos\|kit, rate_hz, channels[], blob, t0, device, mass_g, dims_mm?, temp_c?}` | `{session_id, hits, rejected[], quality}` |
| `test.identify` | `{session_id, method: pencil\|half_power, band_hz?}` | `{modes: [{f_hz, sigma_hz, zeta, sigma_zeta, hits}]}` |
| `test.track` | `{session_id, frames, roi[], scale: {kind: dim\|target, value}}` | `{points: [{id, dx_mm, dy_mm, sigma_mm}]}` |
| `test.calibrate` | `{sessions[], params: [e_xy, e_ratio, g_z, support_k, rayleigh], prior: none\|shared, method: lm\|laplace}` | job ; `{theta, cov, residuals[], before[], after[], identifiable[]}` |
| `test.apply` | `{calibration_id, scope: body\|project_material, name}` | `{material_id}` (annulable) |
| `test.record` | `{session_id, calibration_id?}` | `{record}` (JSON, schéma section 5) |

Schéma du bloc `print` réutilisé partout : `{printer, process: fdm\|sls\|resin\|cnc, nozzle_mm,
layer_mm, infill_pct, pattern, walls, build_dir: [x,y,z], filament, lot?, nozzle_temp_c,
bed_temp_c}`.

**Fichier `.viaform`.** Nouveau dossier `tests/<session_id>/` : `session.json`, brut
(`audio.flac`, `imu.csv`, trames ou photos), `calibration.json`. Monte `FORMAT_VERSION`
(`core/src/project.rs:12`) : un rédacteur à la fois, comme le veut la spec parent.

### 4.2 Swift (apps Mac, iPad, iPhone)

- `Shared/Test/` : capture micro (`AVAudioSession` mode `.measurement`, 48 kHz, sans gain
  automatique [4], [11]), vidéo 240 i/s (`AVCaptureDevice`, exposition et mise au point
  verrouillées), photos, CoreMotion 100 Hz, saisie masse et cotes.
- Client BLE du kit (CoreBluetooth) : seulement le transport, le format vient de la boucle 4.
- Vues : plan sur la pièce (points d'impact et d'appui, réutilise le rendu des cartes de
  `Shared/Generate`), spectre en direct, tableau des modes, avant / après, panneau « Essai »
  dans Simulate (Mac identique au placement Fusion des résultats, iPad à la manière Shapr3D).
- Aucune logique de traitement en Swift : tout passe par `test.*`.

### 4.3 Cloud (payant, Azure)

- Réception des enregistrements (Blob pour le brut, Postgres pour les métadonnées et résultats).
- Priors partagés : pour un triplet (matériau, procédé, réglages proches), loi a priori de
  (E_xy, E_z/E_xy, ζ) servie à `test.calibrate` avec `prior: shared`.
- Facteur dynamique / statique appris par matériau.
- MCMC complet et recalages multi-pièces (un matériau, vingt pièces) en tâche de fond.
- Entraînement du modèle commun (écart simulation / réel par procédé) pour le juge génératif.

## 5. Enregistrement pour le modèle commun

Un fichier JSON par session, `schema: "viaform.test-record/1"`.

```json
{
  "schema": "viaform.test-record/1",
  "record_id": "uuid", "created": "2026-11-27T18:02:11Z",
  "engine": {"viaform": "0.x", "testlab": "0.1", "generative": "git sha"},
  "part": {
    "geometry_hash": "sha256 du maillage", "mesh_ref": "blob://...",
    "source": "cad|scan", "scan_record_id": null,
    "bbox_mm": [40, 16, 6], "volume_mm3": 3360,
    "mass_g_measured": 4.31, "dims_measured_mm": [{"name": "epaisseur", "cad": 6.0, "measured": 6.08}]
  },
  "material_declared": {"name": "PETG", "vendor": "Prusament", "lot": null},
  "print": {"printer": "Prusa MK4", "process": "fdm", "nozzle_mm": 0.4, "layer_mm": 0.2,
            "infill_pct": 100, "pattern": "rectilinear", "walls": 3, "build_dir": [0, 0, 1],
            "nozzle_temp_c": 240, "bed_temp_c": 85},
  "test": {
    "kind": "tap|static|video", "support": {"kind": "free", "target": null},
    "sensor": {"kind": "mic", "device": "iPhone18,2", "rate_hz": 48000, "mode": "measurement"},
    "tap_points": [[12, 8, 6]], "sensor_spot": [20, 8, 40],
    "env": {"temp_c": 21.5, "humidity_pct": null},
    "raw_ref": "blob://.../audio.flac", "hits": 5, "rejected": 1
  },
  "measured": {
    "modes": [{"f_hz": 1184.2, "sigma_hz": 3.1, "zeta": 0.018, "sigma_zeta": 0.004}],
    "static": [{"load_n": 9.81, "at": [38, 8, 6], "disp_mm": 0.412, "sigma_mm": 0.01, "method": "dic"}]
  },
  "model": {
    "voxel_mm": 0.4, "elements": 52000, "solver_tol": 1e-8,
    "before": {"modes_hz": [1290.5], "disp_mm": [0.371]},
    "after": {"modes_hz": [1185.0], "disp_mm": [0.405]}
  },
  "calibration": {
    "params": {"e_xy_mpa": 1712, "e_ratio": 0.81, "rayleigh": [0.0, 2.4e-6]},
    "cov": [[...]], "method": "laplace", "prior": "shared:v3",
    "modulus_kind": "dynamic", "residual_rms_pct": 0.3, "identifiable": ["e_xy", "e_ratio"]
  },
  "labels": {"passed_check": null, "linked_generative_candidate": null}
}
```

Le brut est gardé : un recalage futur (meilleur modèle, scan) doit pouvoir repartir de la mesure,
pas seulement du résultat.

## 6. Interfaces

- **Boucle 2, scan vers CAO** : fournit le maillage tel que fabriqué et sa pose dans le repère
  CAO (`part.source = "scan"`, `scan_record_id`). Le recalage sépare alors l'erreur de géométrie
  de l'erreur de matériau. Contrat attendu : maillage fermé en mm, transformation 4×4, écart RMS.
- **Boucle 3, contrôle de la pièce fabriquée** : la signature fréquentielle devient un critère
  d'acceptation non destructif (inspection par résonance) : bande de tolérance sur les 3 premiers
  modes calculée avec le matériau recalé ; une pièce hors bande signale fissure, porosité ou
  couche mal collée. Elle lui fournit `test.identify` ; elle nous renvoie les cotes mesurées.
- **Boucle 4, kit capteur** : nous consommons un format `Recording` : `{device_id, firmware,
  channels: [{name, unit, sensitivity, rate_hz}], clock: {t0, drift_ppm}, samples}` et un
  canal force pour le marteau. La boucle 4 possède le matériel, le BLE, la synchro et
  l'étalonnage du capteur.
- **Boucle génératif** : (a) le juge physique prend le matériau recalé et son incertitude ; le
  facteur de sécurité se calcule au quantile bas (par exemple 5 %) de E et de la résistance, pas
  à la moyenne ; (b) chaque enregistrement relié à un candidat (`labels.linked_generative_candidate`)
  est une étiquette réelle pour apprendre l'écart simulation / réel ; (c) apprentissage actif :
  le génératif propose quelle pièce imprimer et taper là où l'incertitude du modèle commun est
  la plus forte.

## 7. Ce qui existe déjà et ce qui manque

**Existe.**
- Élasticité voxel déterministe au bit : `generative/src/solid/fem.rs` (`Operator::with_elasticity`,
  `lumped_mass`, `add_point_masses`).
- Modes propres par itération de sous-espace, formes normées à la masse, participation :
  `generative/src/solid/dynamics.rs` (`eigen`, `describe`, `Eigen::frequency`).
- Choc en temps (Newmark) avec amortissement de Rayleigh fixé au premier mode :
  `dynamics.rs::impact`, `mod.rs::Impact.damping`.
- Test de résistance sur maillage utilisateur, matériau imprimé isotrope transverse orienté par
  la direction de construction, cas et appuis sur faces, alésages : `generative/src/solid/stress.rs`
  (`PrintMaterial`, `Setup`, `stress_test_with`), appuis automatiques `stress_auto.rs`.
- Statique, thermique et contrainte thermique : `fem.rs`, `thermal.rs`.
- Pont et travail long : `core/src/stress.rs`, `bridge/src/stress.rs` (`vf_stress_*`),
  `core/src/flow/jobs.rs` ; Swift `apple/Shared/Generate/StressEngine.swift`.
- Schémas de commandes : `core/src/commands.rs` ; format du fichier : `core/src/project.rs`.
- Cible iOS iPhone + iPad : `apple/project.yml` (`TARGETED_DEVICE_FAMILY: "1,2"`).
- Côté Soma : liaison BLE ESP32 vers iPhone éprouvée (pod-cam), capture caméra et profondeur
  dans SomaScan (`Packages/ScanKit/Sources/ScanCapture/`), mais aucune capture audio ni vibratoire.

**Manque.**
- Modal sur la pièce utilisateur (le chemin `stress` ne calcule que la statique).
- Modes libre-libre (décalage spectral), appui élastique, Rayleigh à deux paramètres.
- Tout `testlab/` : traitement du signal, suivi d'images, appariement, recalage, enregistrement.
- Commandes `test.*` et leurs schémas ; dossier `tests/` dans `.viaform`.
- Capture Swift (micro mode mesure, 240 i/s, photo fixe), vues Essai.
- Service cloud de priors et de réception.

## 8. Étapes livrables

| Étape | Contenu | Critère de fin vérifiable |
|---|---|---|
| E0 | Modal sur maillage utilisateur, libre-libre, appui élastique, Rayleigh α β (dans `generative/`) | Poutre libre-libre acier 200 × 20 × 10 mm : 3 premiers modes de flexion à moins de 2 % d'Euler-Bernoulli (Timoshenko pour le 3e) au voxel fin ; 6 modes rigides sous 1 Hz ; test en CI |
| E1 | `testlab::signal` + `test.ingest` / `test.identify` sur fichier WAV | Signaux synthétiques (3 modes, bruit 30 dB) : fréquences à 0,2 %, ζ à 20 % ; vraie mesure d'une règle acier enregistrée au Mac : stable à 0,5 % sur 10 coups |
| E2 | `testlab::update` (LM + Laplace) + `test.calibrate` / `test.apply` | Vérité synthétique (E et rapport connus) retrouvée à 0,5 % ; barreau aluminium tapé : E à 2 % de 69 GPa et cohérent avec la formule ASTM E1876 |
| E3 | `test.plan` + capture iPhone micro + panneau Essai Mac et iPad | Barreau PETG imprimé à plat et debout : écart des 3 modes < 1,5 % après recalage, rapport E_z/E_xy identifié avec intervalle à 95 % ; parcours fait sur iPhone, revu sur Mac et sur iPad |
| E4 | `testlab::vision` + flèche statique par photo + recalage conjoint modal et statique | Console imprimée chargée à 1 kg : flèche DIC à 10 % d'un comparateur ; facteur module dynamique / statique sorti pour PETG |
| E5 | Kit BLE (dépend de la boucle 4) : marteau instrumenté, accéléromètre, formes modales | Plaque 150 × 100 × 3 mm, impact itinérant sur 12 points : MAC > 0,9 sur les 3 premiers modes |
| E6 | `test.record` + envoi cloud + priors `shared` | 20 enregistrements valides au schéma ; un recalage avec prior réduit l'intervalle de E d'au moins 30 % sur une pièce à un seul mode mesuré |
| E7 | Juge génératif sur matériau recalé et quantile bas | Une étude Generate relancée avec le matériau recalé : marge de sécurité affichée avec intervalle, test de non-régression des résultats déterministes |

E0 à E3 forment le premier produit vendable : « tape ta pièce, ton simulateur dit vrai ».

## 9. Risques et questions pour Quentin

1. **Module effectif lié au maillage.** Le recalage absorbe l'erreur voxel et géométrique. Accepte-t-on
   un « E effectif à taille de voxel donnée » en v1, ou impose-t-on une convergence (deux
   tailles de voxel) avant d'enregistrer dans le modèle commun ?
2. **Module dynamique ou statique.** Le tap test donne un module à quelques kHz, plus raide qu'en
   statique pour les polymères. Faut-il exiger un essai de flèche (E4) avant qu'un matériau
   recalé serve au calcul de résistance, ou accepter un facteur appris dans le cloud ?
3. **Kit : quoi d'abord ?** Marteau instrumenté (formes modales, fonction de transfert) ou
   accéléromètre collé (basses fréquences, sans bruit ambiant) ? Les deux ne tiennent pas dans la
   première version du kit de la boucle 4.
4. **Audio brut et vie privée.** Le micro capte aussi les voix de l'atelier. Envoyer au modèle
   commun l'audio brut coupé autour des coups (fenêtres de 200 ms) suffit au recalage futur.
   D'accord pour ne jamais envoyer plus ?
5. **Masse obligatoire.** Sans pesée, le recalage ne donne que E/ρ. Bloque-t-on « Recaler » sans
   masse saisie, ou propose-t-on la densité nominale avec un intervalle élargi ?

## 10. Sources (consultées le 2026-11-27)

1. Apple, CMMotionManager (fréquence « hardware dependent, usually at least 100 Hz »).
   https://developer.apple.com/documentation/coremotion/cmmotionmanager ; forum Apple, plafond
   à 100 Hz pour les apps tierces, réponse DTS : https://developer.apple.com/forums/thread/813136
2. Scislo L., Sensors 23(12):5639, 2023, IET avec micro de téléphone.
   https://pmc.ncbi.nlm.nih.gov/articles/PMC10302485 [non vérifié : un seul téléphone]
3. ASTM E1876-22, module dynamique par excitation impulsionnelle. https://store.astm.org/e1876-22.html ;
   synthèse et précision 1 % : https://en.wikipedia.org/wiki/Impulse_excitation_technique
4. Acoustics Today, été 2017, mode mesure iOS et filtre coupe-bas.
   https://acousticstoday.org/issues/2017AT/2017Summer/files/basic-html/page14.html ; Faber Acoustical,
   réponse des micros iPhone (anciens modèles) : https://www.faberacoustical.com/blog/?p=178
5. Yu L., Tao R., Lubineau G., Sensors 19(3):719, 2019, stéréo-DIC sur smartphone.
   https://www.ncbi.nlm.nih.gov/pmc/articles/PMC6387444/ ; Yu L., Pan B., 2014 (DIC avec téléphone,
   correction requise), cité dans le même article.
6. Chen J. G. et al., J. Sound Vib. 345:58-71, 2015, identification modale par vidéo rapide.
   https://people.csail.mit.edu/ju21743/docs/chen_JSV_2015.pdf
7. Analog Devices, « Measuring AC Accelerations: To Calibrate or Not to Calibrate? » (ADXL354/355).
   https://www.analog.com/en/resources/technical-articles/measuring-ac-accelerations-to-calibrate-or-not-to-calibrate.html
8. Friswell M. I., Mottershead J. E., Finite Element Model Updating in Structural Dynamics,
   Kluwer, 1995 (référence classique, citée de mémoire).
9. Beck J. L., Katafygiotis L. S., « Updating models and their uncertainties », J. Eng. Mech.
   124(4), 1998 ; Ching J., Chen Y.-C., TMCMC, J. Eng. Mech. 133(7), 2007 (cités de mémoire).
10. Apple, fiche technique iPhone : ralenti 1080p à 240 i/s (spécification constructeur).
11. Apple, AVAudioSession.Mode.measurement. https://developer.apple.com/documentation/avfaudio/avaudiosession/mode-swift.struct/measurement
12. Influence du bruit des mesures par vision sur l'identification de paramètres en dynamique,
    Sensors 2023. https://www.ncbi.nlm.nih.gov/pmc/articles/PMC9824230/
