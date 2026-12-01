# Boucle 4 : kit capteur connecté

Date : 2026-11-27. Statut : document de conception, entrée de la spec parent « du réel au
virtuel ». Rien n'est codé. Boucles sœurs : (1) test physique qui recale la simulation, (2) scan
vers CAO, (3) contrôle de la pièce fabriquée. Elles sont seulement citées ici.

Légende : [non vérifié] = une seule source ou chiffre fabricant non recoupé. [estimation] =
calcul fait pour ce document.

## 1. But

Un boîtier ESP32 de la taille d'un briquet, avec des sondes enfichables qui se présentent
seules, mesure ce que l'iPhone ne sait pas mesurer (force, déformation, température, image
thermique, courant, spectre, vibration, cotes). Chaque mesure est rattachée à un capteur
virtuel posé sur une face du modèle ViaForm : l'utilisateur voit tout de suite « mesuré contre
simulé » au même endroit, avec une incertitude, et l'enregistrement nourrit le recalage (boucle 1)
et le modèle commun.

## 2. Parcours utilisateur

**Avant la mesure (Mac ou iPad, dans le modèle).**
1. Onglet Simulate, panneau « Capteurs » (Mac : dans le navigateur à gauche, comme les études
   Fusion ; iPad : barre d'outils latérale, comme Shapr3D). Outil « Placer un capteur ».
2. Choisir le type (jauge, thermocouple, accéléromètre, caméra thermique...). Cliquer (Mac) ou
   toucher au Pencil (iPad) un point d'une face. La jauge demande une direction (flèche sur la
   face) ; l'accéléromètre un repère d'axes ; la caméra thermique une pose et un champ.
3. ViaForm affiche tout de suite la valeur prédite au point si une étude existe (`sensor.predict`)
   et le gradient local : « ici la déformation varie de 40 µε par mm, place la jauge à ±1 mm ».
   Option : ViaForm propose lui-même les points les plus utiles (forte sensibilité, faible gradient).

**Appairage (une fois par boîtier, sur n'importe quel appareil).**
4. Allumer le boîtier. L'app le voit en BLE (« ViaForm Hub 7F3A »). L'utilisateur tape le code à
   6 chiffres de l'étiquette (ou scanne son QR avec l'iPhone). La clé de l'appareil va dans le
   trousseau iCloud : iPhone, iPad et Mac le connaissent ensuite sans rien refaire.
5. Brancher les sondes. Chacune apparaît seule avec son modèle, son numéro de série, sa date
   d'étalonnage et son état (« étalonnée il y a 40 jours », « jamais étalonnée »).

**Placement sur la pièce réelle (iPhone de préférence).**
6. L'iPhone montre la pièce en réalité augmentée, recalée sur le modèle (pose fournie par la
   boucle 2). Un repère fantôme indique où coller la jauge et dans quel sens. L'utilisateur colle,
   puis touche « Posé ». Sans pose AR (pièce trop petite, brillante) : mode manuel, il confirme le
   point dans le modèle et saisit l'écart estimé (incertitude de placement).
7. Il relie chaque sonde physique à un capteur virtuel (glisser la sonde sur le capteur, ou
   appairage automatique si un seul candidat du même type).

**Mesure.**
8. « Tare » puis « Enregistrer ». Courbes en direct ; sur iPad et Mac, une bulle de valeur au point
   du capteur dans la vue 3D, colorée selon l'écart avec la prédiction. L'iPhone peut filmer en
   même temps (boucle 1) : un « toc » sur la pièce aligne vidéo et capteurs.
9. Marqueurs d'événement au doigt (« charge 2 kg posée »). Arrêt. La session s'enregistre dans
   le fichier `.viaform` (version locale), et part dans le cloud si l'abonnement est actif.

**Résultat.**
10. Fiche de session : mesuré, prédit, écart, incertitude à k = 2, verdict (« dans l'incertitude »,
    « écart significatif de 18 % »). Bouton « Recaler la simulation » : passe la session à la
    boucle 1. Export CSV ou Parquet.

Répartition : l'iPhone est le poste de terrain (appairage, AR, enregistrement, vidéo) ; l'iPad
fait tout sauf l'AR fine ; le Mac fait le placement précis, l'analyse, le recalage, la mise à jour
du micrologiciel par USB.

## 3. Faisabilité honnête

### 3.1 Ce qu'on mesure, à quel prix

Prix = carte d'évaluation ou breakout du commerce au détail, hors capteur passif quand indiqué.
Une sonde ViaForm vendue coûtera environ 2 à 3 fois sa nomenclature [estimation].

| Grandeur | Composant | Précision réaliste | Prix composant | Source |
|---|---|---|---|---|
| Force | Cellule de charge + ADS1220 (24 bits, PGA 128) | Bruit sans scintillement 0,41 µVpp à 20 éch/s (fiche TI). Précision finale fixée par la cellule : ~0,1 à 0,5 % PE après étalonnage aux masses [estimation] | ADS1220 ~10 à 15 $ en breakout [non vérifié], cellule 10 à 60 $ | TI SBAS501D, TI TIDUBL0 |
| Force bas de gamme | HX711 | Bruyant, 10 ou 80 éch/s, suffisant pour une balance | ~2 à 5 $ [non vérifié] | forum Arduino (anecdotique) |
| Déformation | Jauges à trame 120/350 Ω, demi-pont, même ADS1220 | 1 µε donne 1,65 µV en quart de pont à 3,3 V [estimation] : résolution ~0,3 µε, mais dérive thermique de quelques µε sans compensation ; collage = savoir-faire | Jauges ~1 à 5 $ pièce [non vérifié] | idem |
| Température contact | Thermocouple K + MAX31856 | Résolution 0,0078 °C, précision ±2 à ±6 °C fixée par le thermocouple. Option PT1000 + MAX31865 pour ±0,5 °C [non vérifié] | 17,50 $ + sonde | Adafruit 3263 |
| Image thermique | MLX90640 32x24 | ±2 °C entre 0 et 100 °C, 16 Hz max en pratique | 74,95 $ | Adafruit 4469 |
| Image thermique fine | Lepton 3.5 160x120 radiométrique | ±5 °C ou 5 % (gain haut) | kit 199,95 $, carte seule 66 $ + module | SparkFun 13233, DigiKey, Groupgets |
| Courant, tension, puissance | INA228 (20 bits, 85 V) | Puissance 0,5 % PE, gain ±0,05 %, offset ±1 µV | 14,95 $ | TI INA228, SparkFun SEN-31438 |
| Spectre (bandes) | AS7343, 14 canaux | 380 à 1000 nm en ~12 bandes : couleur et comparaison relative, pas un spectromètre | 21,95 $ | SparkFun SEN-23220 |
| Spectre (vrai) | Hamamatsu C12880MA | 340 à 850 nm, résolution 15 nm max | 272 $ (boutique Hamamatsu), 385 £ chez Farnell | Hamamatsu, Farnell |
| Vibration basse fréquence | ADXL355 | 22,5 µg/√Hz, sortie jusqu'à 4 kHz | carte d'éval. ~41 £ | Analog Devices, DigiKey |
| Vibration haute fréquence | ADXL1005 (analogique) | DC à 23 kHz (3 dB), 75 µg/√Hz ; il faut un ADC rapide sur la sonde | puce 47,23 $ par 1000 | Analog Devices |
| Distance | VL53L4CX (temps de vol) | ~1 à 6000 mm, précision de l'ordre du mm à quelques mm [non vérifié] | 14,95 $ | Adafruit 5425, ST |
| Cotes précises | Pied à coulisse BLE (type SHAHE) ou Mitutoyo U-WAVE | Précision du pied, ~0,02 mm [non vérifié] | U-WAVE 240 à 250 $ l'émetteur | element14 (2026-03), Zoro, TEquipment |
| Angle | Codeur magnétique AS5600 12 bits | ~0,1° après étalonnage [non vérifié] | ~2 à 5 $ [non vérifié] | (à vérifier) |
| Ambiance | BME280 (T, HR, pression) dans le boîtier | ±1 °C, ±3 % HR [non vérifié] | ~5 $ [non vérifié] | (à vérifier) |

Comparables : Vernier Go Direct force 124 $, PASCO PS-3202 142,80 $ (une seule grandeur par
boîtier, écosystème fermé, éducation). Phyphox lit déjà des capteurs BLE décrits par un fichier XML
(bibliothèque Arduino) : bon modèle de description ouverte, mais sans étalonnage ni rattachement 3D.

### 3.2 Débit et horloge : les vraies limites

- **Débit BLE sur iPhone** : les mesures de développeurs donnent 200 à 600 kbit/s en GATT, loin des
  1,3 Mbit/s théoriques en PHY 2M (forums Apple, Memfault, Nordic) [non vérifié, pas de chiffre
  Apple]. Calcul [estimation] : MLX90640 à 8 Hz = 768 px x 2 o x 8 = 98 ko/s, soit 790 kbit/s,
  trop. Donc caméra thermique ≤ 4 Hz en BLE (avec compression delta), 16 Hz en Wi-Fi. ADXL355 à
  4 kHz x 3 axes = ~290 kbit/s, possible. ADXL1005 à 50 kéch/s = 800 kbit/s : rafale stockée dans la
  PSRAM du hub (8 Mo = ~80 s) puis transférée, ou Wi-Fi.
- **Horloge** : entre sondes d'un même hub, une seule horloge et une ligne SYNC commune : quelques
  dizaines de µs. Entre hub et iPhone, iOS ne donne pas l'heure des événements radio. Un échange
  de pings applicatif (type NTP, filtre au RTT minimal, dérive linéaire) donne de l'ordre de la
  milliseconde au mieux ; Soma a mesuré un résidu de 9,3 ms contre une règle de 5 ms lors de la
  première capture appariée. Les méthodes à quelques dizaines de µs (Aerosense, BlueSync) exigent
  un horodatage bas niveau des deux côtés, impossible côté iOS. Pour aligner une vidéo iPhone : un
  événement physique vu par les deux (« toc » vu par l'IMU du hub et le micro ou l'IMU de l'iPhone ;
  Soma a obtenu 2 ms avec le « knock sync »), ou un flash de la LED du hub filmé.
- **Plusieurs hubs** : un hub maître diffuse une balise de temps en ESP-NOW, les autres se calent
  dessus (précision de quelques dizaines de µs attendue [non vérifié]).

### 3.3 « Tout mesurer, toutes les longueurs d'onde » : où est la frontière

| Domaine | Faisable dans le kit | Prix d'entrée | Verdict |
|---|---|---|---|
| Visible et proche IR 380 à 1000 nm | Oui (silicium : AS7343, C12880MA) | 22 à 300 $ | Kit |
| UV-A, UV-B | Partiel (photodiodes filtrées, puces multi-bandes) | ~20 à 50 $ [non vérifié] | Kit, en bandes |
| IR thermique 8 à 14 µm, basse résolution | Oui (MLX90640, Lepton) | 75 à 400 $ | Kit ; émissivité à connaître (métal brillant = faux, il faut un ruban ou une peinture d'émissivité connue) |
| Proche IR 1 à 2,5 µm (InGaAs) | Non | milliers de $ [non vérifié] | Option pro future, partenaire |
| Spectroscopie IR moyen (identifier un matériau) | Non | > 10 000 $ [non vérifié] | Hors portée |
| Rayons X, tomographie (défauts internes) | Non | > 100 000 $, réglementé [non vérifié] | Hors portée, prestataire |
| Térahertz, radar mm | Non | laboratoire | Hors portée |

Autres limites : pas de mesure de champ complet de déformation par le kit (corrélation d'images =
caméra iPhone, boucle 1 ou 3) ; pas d'oscilloscope (l'INA228 ne voit pas une ondulation PWM) ;
contrôle par ultrasons possible plus tard, pas en v1. Le magnétomètre, le micro, le LiDAR et l'IMU
de l'iPhone restent côté iPhone : le kit ne les duplique pas, sauf l'IMU du hub pour la synchro.

## 4. Composants

### 4.1 Matériel

- **Hub VF-HUB-1** : module ESP32-S3 précertifié (Wi-Fi + BLE 5, PSRAM 8 Mo), LiPo ~500 mAh,
  USB-C (charge, micrologiciel, liaison filaire Mac), IMU (synchro par toc, orientation), BME280,
  LED RGB, bouton, 4 ports sondes. Chaque port est isolé derrière un multiplexeur I2C (TCA9548A) :
  deux sondes identiques ont la même adresse sans conflit.
- **Port sonde** : connecteur verrouillable 6 broches (JST-GH) : 3V3, GND, SDA, SCL, SYNC (impulsion
  d'horloge du hub), INT (donnée prête). Un adaptateur passif accepte les cartes Qwiic / STEMMA QT
  du commerce.
- **Identification automatique** : chaque sonde porte une EEPROM I2C de 2 à 8 ko à adresse fixe
  avec sa « fiche sonde », sur le modèle des TEDS IEEE 1451.4 : modèle, série, révision,
  grandeur, unité SI, coefficients d'étalonnage, date, méthode, incertitude, en CBOR. Fiche
  virtuelle (comme la TEDS virtuelle 1451.4) pour les cartes Qwiic sans EEPROM : l'adresse I2C
  détectée propose un modèle du registre public, l'utilisateur confirme.
- **Sondes analogiques** : le conditionnement vit sur la sonde (ADS1220, MAX31856, ADC rapide pour
  l'ADXL1005). Seul du numérique traverse le câble : pas de bruit ramassé par le câble.
- **Conçu dans ViaForm** : carte du hub et des sondes dans le crate `pcb/` (Gerber, Excellon,
  DRC), boîtier dans le CAD, lien carte et boîtier (piste B). C'est la démonstration produit.
- **Open hardware** : schémas, cartes, boîtier sous CERN-OHL-P v2 (permissive, cohérente avec
  MIT/Apache) ; micrologiciel MIT OR Apache-2.0 ; protocole et registre des fiches publics. Payant :
  kits montés et étalonnés avec certificat, recalage automatique, multi-hub, rapports, cloud.
- **Prix visés** [estimation] : hub vendu 79 à 99 $ (nomenclature 20 à 30 $), sondes 29 à 149 $,
  caméra Lepton et spectromètre Hamamatsu 400 à 600 $.

### 4.2 Micrologiciel (ESP32-S3, ESP-IDF, C ou Rust esp-hal à trancher)

- Boucle d'échantillonnage sur minuterie matérielle, horloge µs 64 bits, horodatage au moment de la
  conversion (interruption INT), pas à l'envoi.
- Envoie les **valeurs brutes** (comptes ADC) ; l'étalonnage s'applique dans le cœur Rust. Un
  réétalonnage corrige donc les sessions passées.
- Tampon circulaire en PSRAM : aucune perte sur une coupure radio de quelques secondes ; reprise
  depuis le dernier numéro de séquence acquitté.
- Reprend les leçons du pod-cam Soma : demander les paramètres de connexion après l'échange MTU, et
  redemander en cas d'échec (statut 42 vu le 2026-09-28) ; MTU 247 ; intervalle 15 à 30 ms ;
  délai de supervision 4 s.
- Mise à jour par USB (Mac) et par BLE (signée).

### 4.3 Protocole

Base commune avec `docs/specs/robot-protocol.md` (mode B) : même trame `VF`, même appairage par
code à 6 chiffres, même HMAC-SHA256 tronqué à 16 octets pour les commandes. Les trames de flux
n'ont qu'un CRC16 (débit), elles sont dans un lien BLE chiffré (LE Secure Connections).

Service GATT `ViaForm Probe` (UUID 128 bits à réserver) :

| Caractéristique | Accès | Contenu |
|---|---|---|
| `hub_info` | lecture | modèle, série, micrologiciel, batterie, capacités (Wi-Fi, PSRAM) |
| `ports` | lecture, notif. | état des 4 ports : vide, sonde (modèle, série), erreur |
| `descriptor` | lecture (port en paramètre) | fiche sonde CBOR complète |
| `control` | écriture authentifiée | start, stop, cadence par voie, tare, zéro, écrire étalonnage, LED |
| `stream` | notification | trames de données (ci-dessous) |
| `clock` | écriture, notif. | ping horodaté (t_hôte_envoi, t_hub), balises de synchro |

```
Trame stream : MAGIC 'VF' | VER u8 | TYPE=0x50 | SEQ u16 | PORT u8 | VOIE u8
               | T0_HUB_US u64 | DT_US u32 | N u8 | N x brut i32 | CRC16
```

Wi-Fi en option : le hub rejoint le réseau ou ouvre son point d'accès (iOS n'a pas de Wi-Fi Direct,
comme vu avec SomaHub) ; mêmes trames en UDP, découverte mDNS `viaform-<série>.local`.

### 4.4 Cœur Rust : nouveau crate `probe/` (`viaform-probe`)

Lecture des fiches CBOR, application de l'étalonnage, unités SI, incertitudes (GUM), alignement
d'horloges, stockage des sessions, prédiction aux capteurs virtuels. Commandes enregistrées avec
schéma typé dans `core/src/commands.rs` (même mécanisme que les autres). Le chemin chaud
(`probe.ingest`) passe par un appel FFI binaire, pas par du JSON.

| Commande | Paramètres (schéma) | Retour |
|---|---|---|
| `probe.describe` | `descriptor`: octets CBOR | modèle, grandeur, unité, étalonnage, validité |
| `probe.session.start` | `hub`: série ; `channels`: [{port, voie, cadence_hz, sensor_id?}] ; `note`: texte | `session_id` |
| `probe.ingest` | `session_id`, `frames`: octets | trames acceptées, trous de séquence |
| `probe.clock.sample` | `session_id`, `t_host_send_ns`, `t_hub_us`, `t_host_recv_ns` | décalage, dérive, résidu |
| `probe.clock.event` | `session_id`, `kind`: knock, flash ; `t_host_ns` | résidu après recalage |
| `probe.session.stop` | `session_id` | résumé, chemin de l'enregistrement |
| `probe.calibrate` | `probe`: série ; `points`: [{appliqué, unité, brut}] ; `model`: poly1, poly2 | coefficients, incertitude, fiche à réécrire |
| `sensor.place` | `kind`: Enum ; `body`: Body ; `face`: point choisi ; `point`: [x,y,z] mm ; `direction`: [x,y,z] ; `gauge_length`: Length ; `u_place`: Length | `sensor_id` (nom persistant de face + coordonnées locales) |
| `sensor.update`, `sensor.delete`, `sensor.list` | `sensor_id`, champs modifiés | capteurs du document |
| `sensor.predict` | `sensor_id`, `study`: id d'étude stress ou thermique | valeur, gradient local, incertitude due au placement |
| `measure.compare` | `session_id`, `sensor_id`, `study`, `window`: [t0, t1] | mesuré, prédit, écart, verdict à k = 2 |
| `measure.export` | `session_id`, `format`: csv, parquet | fichier |

Rattachement au modèle : un capteur virtuel est un objet du document, ancré sur le **nom persistant**
de la face (`crates/doc/persistent_name.rs`) plus un point local et une direction dans le plan
tangent. Il survit ainsi à une modification amont (dépend de la piste B). La prédiction échantillonne
le champ simulé : moyenne de la déformation sur la longueur de grille dans la direction de la jauge,
température au point, réponse fréquentielle au point pour l'accéléromètre ; pour la caméra
thermique, projection des pixels sur les faces vues depuis la pose. `core/src/stress.rs` a déjà
`pick_face` et des champs par cas de charge.

### 4.5 Swift (Shared/Probe, Mac, iPad, iPhone)

- `ProbeCentral` sur CoreBluetooth (même API sur iOS, iPadOS, macOS) : scan, connexion, reprise
  d'état, mode arrière-plan `bluetooth-central` sur iPhone. Aucune logique : les octets vont au cœur.
- Clés d'appareil dans le trousseau synchronisé. Liste des hubs connus partagée entre appareils.
- Vues : panneau Capteurs, courbes en direct, bulles 3D, outil de placement (Mac : clic ; iPad :
  Pencil ; iPhone : ARKit avec la pose de la boucle 2), fiche de session.
- Note : macOS accorderait moins de temps radio par événement de connexion qu'iOS pour un même
  accessoire (forum Apple) [non vérifié] : tester le débit sur Mac tôt.

### 4.6 Cloud (payant, Azure)

- Sauvegarde et partage des sessions (Blob), registre des étalonnages par numéro de série (un kit
  réétalonné en usine met à jour ses fiches), historique de dérive des sondes.
- Ingestion dans le modèle commun (décision de Quentin : tout mis en commun).
- Registre public des fiches sondes (Git, ouvert), utilisable sans abonnement.

## 5. Données enregistrées

Une session = un dossier `<Projet>.viaform-data/measures/<session_id>/` : `session.json` +
une table Parquet par voie (colonnes `t_hub_ns i64`, `raw i32`, `value f64`, `flags u8`). Unités SI
en interne (N, m/m, K, A, V, W, m/s², W·m⁻²·nm⁻¹, m), unités d'affichage dans l'app.

```json
{
  "format": "viaform-measure", "version": 1,
  "session_id": "uuid", "design_version": "id de version dans le .viaform", "project_hash": "sha256",
  "started_utc": "2026-12-03T14:02:11Z", "operator": "id pseudonyme",
  "environment": {"temp_k": 294.6, "rh": 0.41, "pressure_pa": 101100, "source": "hub BME280"},
  "hub": {"model": "VF-HUB-1", "serial": "7F3A", "firmware": "0.3.1",
          "clock": {"offset_ns": 0, "drift_ppm": 12.4, "residual_ms": 4.1, "method": "ble_ping+knock"}},
  "channels": [{
    "id": "ch1", "quantity": "strain", "unit": "m/m", "rate_hz": 80,
    "probe": {"model": "VF-STRAIN-2", "serial": "S00412", "hw_rev": "B"},
    "calibration": {"id": "cal-…", "date": "2026-11-20", "method": "shunt|reference_mass|factory",
                    "model": "poly1", "coeffs": [0.0, 1.21e-9], "traceability": "certificat ou none"},
    "uncertainty": {"k": 2, "u_abs": 6.0e-6, "u_rel": 0.01,
                    "budget": [{"source": "calibration", "u": 3.1e-6}, {"source": "dérive thermique", "u": 2.0e-6},
                               {"source": "bruit (type A)", "u": 0.4e-6}, {"source": "placement", "u": 1.2e-6}]},
    "sensor": {"sensor_id": "vs-7", "body": "Bracket", "face": "nom persistant", "point_mm": [12.0, 3.5, 0.0],
               "direction": [1, 0, 0], "gauge_length_mm": 3.0, "placement": "ar|manual", "u_place_mm": 1.0},
    "data": "ch1.parquet"
  }],
  "events": [{"t_hub_ns": 1834000000, "label": "charge 2 kg posée"}],
  "test": {"loop1_test_id": "optionnel", "load_case": "texte ou référence"},
  "prediction": {"study_id": "…", "solver": "stress 0.9", "value": 4.1e-4, "u_model": null},
  "sharing": {"shared_model": true}
}
```

Règles : brut toujours conservé ; l'incertitude suit le GUM (type A sur les échantillons en tenant
compte de l'autocorrélation, type B étalonnage, résolution, dérive) ; l'incertitude de placement
est convertie en grandeur par le gradient simulé au point (`u = |∇q| · u_place`), ce qui dit
honnêtement qu'une jauge mal placée dans une zone à fort gradient ne prouve rien.

## 6. Interfaces

- **Boucle 1 (test physique)** : le kit fournit des sessions `viaform-measure` et des capteurs
  virtuels ; la boucle 1 possède la définition de l'essai, les cas de charge et l'algorithme de
  recalage (module d'un PETG imprimé selon l'orientation, coefficient de convection...). Contrat :
  `measure.compare` et `sensor.predict`. Synchro vidéo par toc ou flash (section 3.2).
- **Boucle 2 (scan vers CAO)** : donne la pose de la pièce réelle pour le placement AR et pour
  projeter l'image thermique ; reçoit en retour des cotes au pied BLE comme références d'échelle.
- **Boucle 3 (contrôle de la pièce)** : le kit fournit les pilotes pied à coulisse, comparateur et
  distance, avec incertitude ; la boucle 3 possède les tolérances, la comparaison et le rapport.
- **Boucle génératif** : les écarts mesurés deviennent des facteurs de correction du « juge
  physique » et des a priori dans le modèle commun ; le génératif peut aussi proposer le
  placement optimal des capteurs (sensibilité maximale, gradient faible).
- **Robot** : trame, appairage et base de micrologiciel ESP32-S3 partagés avec `robot-protocol.md`.

## 7. Existant et manques

**Existe dans ViaForm.** Façade de commandes avec schémas typés (`core/src/commands.rs`) ; calcul
de contraintes avec choix de face et champs par cas (`core/src/stress.rs`) ; conduction thermique
dans `generative/` ; noms persistants dans le noyau (`engines/solidcraft/crates/doc`) ; crate `pcb/`
complet (autorouteur, Gerber, ERC/DRC, carte exemple tracée par commandes dans `pcb/src/sample.rs`)
pour dessiner le hub ; protocole robot mode B (ESP32-S3, trames, HMAC), écrit mais pas codé (pas de
crate `robot/` dans le dépôt au 2026-11-27).

**Existe chez Soma.** Micrologiciel BLE sur XIAO ESP32-S3 (pod-cam : MTU 247, relance des
paramètres de connexion) ; ingestion de carte SD avec sha256 ; synchro par toc à 2 ms et synchro par
pings BLE trop lâche (9,3 ms) ; SomaHub : point d'accès Wi-Fi + BLE parce qu'iOS n'a pas de Wi-Fi
Direct ; capacités ARKit mesurées sur iPhone 17 Pro Max ; impression PETG sur Bambu A1 (boîtiers).

**Manque.** Tout ce qui est propre au kit : aucun code CoreBluetooth dans `apple/`, pas de crate
`probe/`, pas d'objet capteur virtuel dans le document, pas de stockage de mesures dans le format
`.viaform`, pas de carte hub ni sonde, pas de registre de fiches, liaison `pcb/` au bridge pas encore
faite (piste A, K1).

## 8. Étapes livrables

| # | Livrable | Critère de fin vérifiable |
|---|---|---|
| E0 | Spec protocole + schéma CBOR des fiches + hub simulé en Rust | `cargo test -p viaform-probe` vert sur trames enregistrées ; l'app Mac reçoit le hub simulé |
| E1 | Hub prototype : XIAO ESP32-S3 + breakouts du commerce (ADS1220, MAX31856, INA228, BME280) avec EEPROM sur adaptateur | 30 min à 80 Hz x 4 voies sur iPhone, iPad et Mac, 0 trou de séquence ; reconnexion seule après sortie de portée, sans perte grâce au tampon |
| E2 | Capteurs virtuels + placement Mac/iPad + `sensor.predict` sur étude stress et thermique | Équerre de test : jauge collée, mesuré et prédit affichés côte à côte ; la session rouvre à l'identique ; le capteur reste sur sa face après une modification amont |
| E3 | Étalonnage + incertitude | Cellule de charge, 5 masses pour étalonner, 3 autres pour contrôler : erreur < 0,5 % PE ; l'intervalle k = 2 contient la vraie valeur sur au moins 19 essais sur 20 |
| E4 | Synchro | 20 tocs filmés à l'iPhone avec 2 hubs : résidu ≤ 5 ms ; entre voies d'un hub ≤ 50 µs sur un signal commun |
| E5 | Kit minimal K1 conçu dans ViaForm (carte hub, 3 sondes, boîtier) | 5 hubs fabriqués, ERC/DRC sans erreur, boîtier monté sans retouche, E1 et E3 repassés sur ces cartes |
| E6 | Placement AR iPhone (avec boucle 2) | Erreur de placement ≤ 3 mm sur 10 cibles connues |
| E7 | Caméra thermique, Wi-Fi, vibration | MLX90640 à 4 Hz en BLE et 16 Hz en Wi-Fi sans perte ; ADXL355 : premier mode propre d'une plaque à ±5 % du calcul modal |
| E8 | Cloud | Session envoyée, validée par schéma côté serveur, relue identique ; fiche réétalonnée propagée au kit |

**Kit minimal K1** (cible 149 à 199 $ [estimation]) : hub (avec IMU et ambiance) + sonde pont
2 voies ADS1220 (une cellule de charge, une jauge) + sonde 2 thermocouples MAX31856 + sonde INA228.
Pourquoi : couvre les deux essais les plus courants d'une équipe carte + boîtier. Essai mécanique :
flèche et déformation d'une pièce contre la FEA. Essai thermique : l'INA228 mesure la puissance
dissipée par la carte (l'entrée de chaleur), les thermocouples la température du boîtier, et la
boucle 1 recale la convection de la simulation thermique. La caméra MLX90640 (+75 $) arrive en K1.5.

## 9. Risques et questions pour Quentin

Risques principaux : débit BLE iOS bas (caméra et vibration limitées, Wi-Fi nécessaire) ; synchro
iPhone à la milliseconde, pas mieux, sans événement physique ; collage des jauges et émissivité
(les deux premières causes de mesures fausses, à guider dans l'app) ; certification radio et
expédition des LiPo si on vend des kits (module précertifié pour réduire le coût, détail [non vérifié]) ;
mesures d'essais clients versées au modèle commun (noté, pas traité ici).

1. **Connecteur** : port ViaForm 6 broches avec EEPROM d'identification + adaptateur Qwiic
   (recommandé), ou Qwiic pur (écosystème immédiat, identification faible) ?
2. **Licence matérielle** : CERN-OHL-P (permissive, comme MIT/Apache, recommandé) ou CERN-OHL-S
   (oblige les clones à publier leurs modifications) ?
3. **Vendre des kits** montés et étalonnés (stock, certification, support) ou publier seulement les
   fichiers et laisser des fabricants vendre ?
4. **Ouverture hors ViaForm** : le hub parle-t-il aussi phyphox et une API Python publique
   (adoption, laboratoires), au risque de servir des concurrents ?
5. **Contenu de K1** : force + déformation + température + courant (recommandé), ou caméra
   thermique dès le premier kit ?

## Sources

- Adafruit MLX90640 110° (prix, ±2 °C) : https://www.adafruit.com/products/4469 ; fréquence max : https://learn.adafruit.com/adafruit-mlx90640-ir-thermal-camera/overview
- SparkFun AS7343 : https://www.sparkfun.com/sparkfun-spectral-sensor-as7343-qwiic.html
- Hamamatsu C12880MA : https://www.hamamatsu.com/us/en/product/type/C12880MA/index.html ; boutique : https://shop.hamamatsu.com/collections/micro-spectrometer ; Farnell : https://uk.farnell.com/hamamatsu/c12880ma/image-sensor-module-10-pins/dp/3134750
- ADXL355 : https://www.analog.com/en/products/adxl355.html ; carte : https://www.digikey.co.uk/en/products/detail/analog-devices-inc/EVAL-ADXL355Z/6557295
- ADXL1005 : https://www.analog.com/en/products/adxl1005.html
- INA228 : https://www.ti.com/product/INA228 ; SparkFun : https://www.sparkfun.com/sparkfun-current-sensor-ina228-qwiic.html
- MAX31856 Adafruit : https://www.adafruit.com/products/3263
- ADS1220 : https://www.ti.com/document-viewer/lit/html/SBAS501D/GUID-C2DAC692-A00D-45D5-B4F4-9F41E04B09F6 ; conception de pesage TI : https://www.ti.com/lit/pdf/tidubl0 ; HX711 : https://forum.arduino.cc/t/hx711-noise-free-resolution-tests/351959
- Lepton 3.5 : https://groupgets.com/products/flir-lepton-3-5 ; https://www.digikey.co.uk/en/product-highlight/f/flir/lepton-3-radiometry ; kit : https://www.sparkfun.com/products/13233
- VL53L4CX : https://www.adafruit.com/product/5425 ; https://st.com/en/imaging-and-photonics-solutions/vl53l4cx.html
- Mitutoyo U-WAVE : https://www.zoro.com/mitutoyo-wireless-transmitter-mitutoyo-32ft-264-624/i/G002015474/ ; https://www.tequipment.net/Mitutoyo/264-624/Wireless-Measurement-Data-Communication/ ; pied BLE SHAHE : https://community.element14.com/technologies/test-and-measurement/b/blog/posts/shahe-wireless-bluetooth-digital-calipers-a-quick-review ; ESP32 et pied à coulisse : https://github.com/mirdej/calipers
- Débit BLE : https://interrupt.memfault.com/blog/ble-throughput-primer ; https://developer.apple.com/forums/thread/774300 ; https://developer.apple.com/forums/thread/773555 ; https://developer.apple.com/forums/thread/845711 ; https://devzone.nordicsemi.com/blogs/1176/the-ultimate-guide-to-maximizing-your-ble-and-blue
- Synchro BLE : https://arxiv.org/html/2604.07199 ; https://pdf.arxiv.org/pdf/2309.14867 ; https://cris.unibo.it/retrieve/63b3911d-7537-4278-9464-0a567be7297c/Aerosense_BLE_Synch_IEEE_Sensor-1.pdf ; https://iris.polito.it/retrieve/handle/11583/3002564/927673
- IEEE 1451.4 TEDS : https://www.ni.com/r/rdteds ; https://en.wikipedia.org/wiki/IEEE_1451
- Phyphox BLE : https://phyphox.org/docs/file-format/bluetooth-low-energy/
- Vernier GDX-FOR : https://turbo.vernier.com/GDX-FOR/ ; PASCO PS-3202 : https://www.flinnsci.com/pasco-wireless-force-acceleration-sensor/tc1664
- Expérience Soma : mémoire projet `pod-cam-ble-bringup.md`, `somahub-pi.md`, `soma-first-paired-capture.md`, `iphone17-capture-capabilities.md`, `mirrorcam-base.md`.
