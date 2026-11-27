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
- `export` : lot `viaform.learn.export/1` pour le modèle commun (service cloud F4).

## Règle de composition (P-D8)

La note globale est la moyenne pondérée des juges applicables. L'esthétique pèse 0,1 contre 1
pour la physique et la fabrication. Le verdict global échoue dès qu'un juge de physique ou de
fabrication échoue, quelle que soit la note esthétique et quels que soient les poids :
l'esthétique ne repêche jamais une pièce, et ne fait jamais échouer une pièce à elle seule.

## Données partagées (P-D9)

Chaque enregistrement porte un `Consent` : `Pooled { notice }` (version de la notice de
collecte montrée à l'utilisateur) ou `LocalOnly`. L'export ne prend que les enregistrements
mis en commun avec une notice non vide, et n'en garde que : cahier des charges, réglages,
lissage, résumé de résultat, empreinte et taille de la géométrie, notes des juges sans leurs
explications, verdict, identifiant de mesure, version de la notice. Jamais le libellé, le
chemin du maillage ni les textes libres.

## Tests

```sh
cd learn && cargo test
```

Le crate a sa propre table `[workspace]` vide : il sera branché au workspace racine dans
l'étape de raccordement des fondations.
