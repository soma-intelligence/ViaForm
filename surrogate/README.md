# viaform-surrogate

Substituts appris du génératif de ViaForm (pilier apprentissage de la feuille de route pro :
palier 2, forme de départ apprise ; palier 3, champs prédits en moins d'une seconde). Licence
MIT OR Apache-2.0. Pur Rust sur CPU, sans dépendance système : réseau écrit à la main (pas de
`burn` ni de `candle`, trop lourds pour quelques dizaines de milliers de poids).

## Règle P-D8

Un substitut ne remplace jamais le calcul physique final. Chaque prédiction porte
`physics_required: true` ; la forme de départ ne fait que lancer l'optimiseur, dont le solveur
tranche. Hors du domaine des données d'entraînement, le substitut refuse : aucun chiffre ne sort.

## Données

- Source : le magasin `viaform.learn/1` (`viaform-learn`). Un enregistrement donne le cahier
  des charges résumé, les réglages et les résultats (masse, compliance, contrainte max).
- Champs : un fichier `<magasin>/fields/<id d'enregistrement>.json`, schéma
  `viaform.surrogate.field/1`, porte le problème spatial (`Problem` : domaine, appuis, charges,
  volume cible, procédé, grille calculée comme `generative::solid::Grid::new`), la densité finale
  (`DensityGrid`, même forme que `viaform-smooth`) et la contrainte de von Mises par voxel. Un
  fichier sans enregistrement connu donne un exemple de champ seul.
- Encodage : 14 canaux sur la grille de travail (coordonnées, axes bloqués, direction des
  charges, volume cible, procédé). Découpage entraînement/validation par hachage de
  l'identifiant : déterministe et stable quand le magasin grossit.

## Modèles

1. Scalaire : tendance ridge plus processus gaussien sur le résidu, par cible, sur `ln(valeur)`
   des descripteurs normalisés ; médiane et bande à deux écarts-types.
2. Champ : U-Net 2D ou 3D à deux niveaux (8, 16, 32 canaux par défaut), densité (entropie
   croisée) et contrainte en `ln(1 + σ/σ_ref)` ; Adam, décroissance cosinus, gradients par
   exemple en parallèle sommés dans un ordre fixe (entraînement reproductible pour une graine).
3. Forme de départ : la densité prédite, décalée pour que sa moyenne vaille le volume cible,
   bornée à `rho_min..1`, sur la grille exacte de l'optimiseur.

Garde-fou (`domain`) : chaque descripteur dans la plage d'entraînement élargie de 10 % (un
descripteur constant, comme le procédé, doit être égal) et distance au 3e plus proche voisin sous
1,5 fois son 95e centile mesuré en validation croisée. Confiance de 1 (sur un exemple) à 0,5 (au
seuil), réduite par l'incertitude du processus gaussien.

## Commandes et fichier

`command::dispatch` : `surrogate.train`, `surrogate.predict`, `surrogate.seed`, plus
`surrogate.synth` (magasin synthétique) ; `command::schema()` donne les schémas JSON. Modèle
sérialisé en un fichier JSON versionné `viaform.surrogate.model/1` (rapport de validation inclus).

```sh
cargo run --bin surrogate -- synth '{"dir": "/tmp/st", "count": 160}'
cargo run --bin surrogate -- train '{"store": "/tmp/st", "out": "/tmp/m.json"}'
cargo run --bin surrogate -- seed @seed-params.json
cargo test && cargo clippy --all-targets
```

## Résultats sur le banc synthétique

Poutres cantilever 2D 32 × 16 résolues par un petit SIMP intégré (`synth`), 140 cas, environ
110 pour l'entraînement : erreur relative sur la compliance environ 6 % (plus proche voisin 59 %,
moyenne 174 %), IoU des densités environ 0,76 (plus proche voisin 0,70, moyenne 0,54). Inférence
de l'ordre de la milliseconde, chargement du fichier compris sous 0,2 s ; passe avant 3D sur
32 × 16 × 16 en 0,2 s environ.

## Limites, en toute honnêteté

- Quantité de données : il faut des centaines d'exemples d'une même famille de problèmes pour un
  champ utile (le banc en a 110 pour un seul type d'appui et une seule charge ponctuelle). Les
  modèles de la littérature qui généralisent vraiment s'entraînent sur des dizaines de milliers à
  des millions de structures, en 2D et en compliance seule. Sur les données d'un seul
  utilisateur, attendre un substitut local à une famille de pièces, et des refus ailleurs.
- Le magasin `viaform.learn/1` ne garde ni la grille ni la position des appuis et des charges :
  sans fichiers de champ, seul le substitut scalaire s'entraîne, et il refusera tout problème
  dont les descripteurs sortent du lot.
- Une seule résolution de travail par modèle (multiple de 4, plafonnée à 64 × 64 × 32 par
  défaut) ; pas de zones interdites ni de cas de charge multiples dans l'encodage.
- Processus gaussien isotrope, plafonné à 600 points (facteur de Cholesky refait au chargement).
- Le banc synthétique est un SIMP à filtre de densité sans projection : densités grises, singularités
  de contrainte aux coins ; ce n'est pas le moteur `generative`.
- Table `[workspace]` vide : branché au workspace racine à l'étape de raccordement.
