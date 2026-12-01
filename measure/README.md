# viaform-measure

Fondation F1 de ViaForm pro (`docs/specs/2026-11-27-viaform-pro-roadmap.md`, section 2).
Un seul format d'enregistrement de mesure, `viaform.measure/1`, pour les quatre boucles du
réel au virtuel. Licence MIT OR Apache-2.0.

## But

Un scan, un essai au marteau, un essai de flèche, un contrôle de pièce et un flux du kit
capteur écrivent tous le même fichier JSON. Une partie commune dit qui a mesuré quoi, avec quel
instrument, dans quelles conditions, sur quelle révision de quel modèle, et si la mesure peut
nourrir le modèle commun. Le reste est propre à chaque boucle, typé et vérifié.

## Le modèle

```
MeasureRecord
  schema        "viaform.measure/1"
  id, created_utc, producer, operator (jamais partagé)
  model         projet + révision + ancre (corps, face, arête, point, capteur virtuel)
  fabrication   procédé, machine, matière, réglages
  instruments[] iPhone (micro, IMU, caméra, LiDAR, TrueDepth), sonde du kit, hub,
                pied à coulisse BLE, import externe, saisie
                avec étalonnage (modèle, date, validité, incertitude, certificat)
  conditions    température, humidité, pression
  consent       partage au modèle commun, version de la notice, date d'accord, champs retenus
  related[]     liens vers d'autres enregistrements (scan, essai, contrôle, candidat génératif)
  kind + content
```

Briques communes :

- **Unités** (`units`) : chaque valeur porte son symbole (`mm`, `g`, `N`, `degC`, `Hz`,
  `m/m`...). Conversion vers le SI et entre unités d'une même grandeur ; une longueur ne se
  convertit jamais en fréquence, une déformation jamais en angle.
- **Incertitude** (`uncertainty`) : selon le GUM. Incertitude type `u` strictement positive,
  facteur d'élargissement `k`, évaluation A, B ou combinée, budget détaillé. `U = k u` donne
  l'intervalle de couverture.
- **Séries temporelles** (`series`) : cadence fixe ou temps explicites, horodatage de départ,
  source d'horloge, dérive, décalage de synchro estimé avec son incertitude (ping BLE, toc,
  flash, ligne commune). Échantillons dans le fichier ou dans un blob voisin référencé par
  SHA-256.
- **Rattachement** (`anchor`) : nom persistant SolidCraft (`F12:hole`) d'une face, d'une arête
  ou d'un point, ou capteur virtuel posé sur une face avec son repère local. La mesure suit la
  pièce quand le modèle change en amont.

## Comment chaque boucle l'utilise

| `kind` | Boucle | Contenu |
|---|---|---|
| `scan` | 2, scan vers CAO | maillage, cotes de référence pour l'échelle, alignement |
| `modal_test` | 1, essai qui recale la simulation | modes identifiés (fréquence, amortissement), signal brut |
| `deflection_test` | 1, essai statique | charge, point, direction, déplacement |
| `inspection` | 3, contrôle de la pièce fabriquée | caractéristiques, tolérances, verdict ISO 14253-1 |
| `sensor_stream` | 4, kit capteur connecté | voies, événements, prédictions de la simulation |

Un exemple complet par kind est dans `examples/`.

## Règles

- `MeasureRecord::validate` renvoie toutes les erreurs, chacune avec son chemin
  (`content.modes[0].frequency.unit: unit "mm" measures length, expected frequency`).
  Elle vérifie les unités, les incertitudes, les champs obligatoires, les références aux
  instruments, la validité des étalonnages à la date de mesure, le verdict recalculé d'un
  contrôle, et refuse un alignement avec échelle pour un contrôle.
- Une sonde du kit doit avoir un numéro de série et un étalonnage avec certificat.
- `from_json` lit d'abord la version : une version plus récente est refusée avec un message
  qui demande de mettre ViaForm à jour ; une version plus ancienne passe par `upgrade`.
  Un champ inconnu est refusé.
- `to_json` est stable : relire puis réécrire donne les mêmes octets.
- `fingerprint` hache le contenu canonique sans `id` ni `created_utc` : la même mesure
  importée deux fois donne la même empreinte.
- `shareable` construit le JSON exact envoyé au modèle commun (décision P-D9) : rien sans
  accord, `operator` et `notes` retirés, numéros de série remplacés par un hachage court,
  champs retenus par l'utilisateur supprimés. L'app montre ce même JSON à l'utilisateur.
- `share_batches` met ces JSON en lots `{"schema": "viaform.measure/1", "records": [...]}`
  (1 à 1000, chaque identifiant une fois), le format exact que reçoit le cloud
  (`POST /v1/measure/records`, voir `cloud/API.md`). Un test écrit le lot de référence dans
  `cloud/testdata/measure-share.json`, que le validateur Go du cloud doit accepter.
- `serde_json` est compilé avec `float_roundtrip` : sans lui, relire un enregistrement change
  le dernier chiffre de certains nombres, donc les octets et l'empreinte. Tout crate qui lit ou
  écrit ces enregistrements l'active aussi.

## Tests

```
cd measure && cargo test
```

`VIAFORM_MEASURE_REGEN=1 cargo test` réécrit les exemples dans la forme du rédacteur.
`VIAFORM_WRITE_TESTDATA=1 cargo test` réécrit `cloud/testdata/measure-share.json`.

Le crate est autonome (table `[workspace]` vide). Son entrée dans le workspace Cargo, le bridge
et le format `.viaform` se fera dans l'étape commune prévue par la feuille de route.
