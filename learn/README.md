# viaform-learn

Magasin d'apprentissage du génératif de ViaForm (fondation F2 de la feuille de route pro,
décisions P-D7, P-D8 et P-D9). Licence MIT OR Apache-2.0.

Le cycle : générer, lisser, juger, stocker, apprendre.

## Modules

- `mirror` : copies sérialisables du cahier des charges (`Brief`), des réglages (`Settings` :
  fraction de volume, pénalisation SIMP, rayon de filtre, projection, MMA) et du résumé de
  résultat (`ResultSummary`). Le crate ne dépend pas de `viaform-generative` ; chaque type
  indique le type d'origine qu'il reflète.
- `judge` : trait `Judge` (nom, catégorie physique, fabrication ou esthétique, note 0..1,
  réussite ou échec, explications). Juges intégrés sans IA : marge de contrainte, masse ou
  volume cible, flèche, épaisseur mini, porte-à-faux. Le juge esthétique reçoit sa note de
  l'extérieur (un modèle plus tard).
- `record` : `GenerationRecord`, schéma `viaform.learn/1` : cahier des charges, réglages,
  empreinte de la géométrie (et chemin du maillage, local), lissage, notes, verdict, lien vers
  un test réel (identifiant `viaform.measure/1`), horodatage, version du moteur, consentement.
- `store` : dossier de fichiers JSONL mensuels, en ajout seul. Lecture tolérante (une ligne
  coupée ou d'un autre schéma est comptée et sautée), recherche par cahier des charges proche,
  meilleures générations.
- `tune` : réglages à essayer ensuite pour un cahier des charges. Petite optimisation
  bayésienne (processus gaussien, amélioration espérée), déterministe pour une graine.
- `export` : lot pour le modèle commun, dans l'enveloppe exacte que lit le service cloud F4
  (`POST /v1/learn/records`, voir `cloud/API.md`). `batches` découpe en lots acceptés
  (1 à 1000 enregistrements).

## Règle de composition (P-D8)

La note globale est la moyenne pondérée des juges applicables. L'esthétique pèse 0,1 contre 1
pour la physique et la fabrication. Le verdict global échoue dès qu'un juge de physique ou de
fabrication échoue, quelle que soit la note esthétique et quels que soient les poids :
l'esthétique ne repêche jamais une pièce, et ne fait jamais échouer une pièce à elle seule.

## Données partagées (P-D9)

Chaque enregistrement local porte un `Consent` : `Pooled { notice_id, notice_sha256 }`
(identifiant de la notice de collecte montrée à l'utilisateur et SHA-256 de son texte) ou
`LocalOnly`. C'est la forme du magasin local. Le texte des notices reste côté client, dans
`notice` (`notice::CURRENT`, `notice::NOTICES`) ; le cloud ne connaît que l'identifiant et
l'empreinte (`KnownNotices` dans `cloud/internal/learn`). Une nouvelle notice prend un nouvel
identifiant des deux côtés ; on ne modifie jamais le texte d'une notice publiée.

La forme canonique sur le réseau est l'enveloppe du cloud, une seule pour les deux côtés :

```json
{"schema": "viaform.learn/1", "learn_version": "0.1.0", "created_at_ms": 0,
 "records": [{"schema": "viaform.learn/1", "id": "<32 hex>",
              "consent": {"granted": true, "notice_id": "learn-notice-2026-11-27",
                          "notice_sha256": "<64 hex>"}, "...": "..."}]}
```

L'export ne prend que les enregistrements mis en commun sous une notice enregistrée dont
l'empreinte correspond (le cloud refuserait tout le lot sinon, en 400) et un identifiant
accepté par le cloud (`[A-Za-z0-9._:-]{1,128}`), chacun une seule fois, et n'en garde que :
cahier des charges, réglages, lissage, résumé de résultat, empreinte et taille de la géométrie,
notes des juges sans leurs explications, verdict, identifiant de mesure, identifiant et
empreinte de la notice. Jamais le libellé, le chemin du maillage, le texte de la notice ni les
textes libres. Les enregistrements écrits avant les identifiants de notice (`notice` sans
empreinte) se relisent mais restent locaux.

Un test écrit l'export de référence dans `cloud/testdata/learn-export.json`, que le validateur
Go du cloud doit accepter (`cloud/internal/learn`). Après un changement de format :
`VIAFORM_WRITE_TESTDATA=1 cargo test`, puis `go test ./...` dans `cloud/`.

## Tests

```sh
cd learn && cargo test
```

Le crate a sa propre table `[workspace]` vide : il sera branché au workspace racine dans
l'étape de raccordement des fondations.
