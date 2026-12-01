# viaform-sipi

Intégrité du signal et de l'alimentation pour ViaForm (palier 3 de la feuille de route,
`docs/specs/2026-11-27-viaform-pro-roadmap.md`, section 5). Crate Rust autonome, sans
`unsafe`, écrit en salle blanche à partir des formules des manuels et des descriptions
publiées des formats (aucun code GPL lu ni copié).

## Ce qu'il fait

- **Lignes** (`tline`) : ligne avec pertes, RLGC fonction de la fréquence (effet de peau,
  rugosité de Hammerstad, diélectrique causal de Djordjevic-Sarkar ajusté sur Df) ; paire
  couplée par modes pair et impair, NEXT et FEXT, impédance différentielle, Sdd21.
- **Paramètres S** (`sparams`, `touchstone`) : conversions S, Z, Y, ABCD, T, mode mixte,
  renormalisation, cascade, passivité et réciprocité ; lecture et écriture Touchstone
  `.s1p` à `.sNp` (RI, MA, DB). En RI et en Hz, le fichier relu est identique au bit près.
- **Domaine temporel** (`transient`, `channel`, `eye`) : méthode des caractéristiques pour
  un driver résistif ou IBIS simplifié, des tronçons sans pertes et une terminaison (R vers
  Vtt, C) ; chaîne avec pertes et blocs Touchstone par FFT inverse avec mesure de causalité ;
  TDR, réflexions, dépassement, temps d'établissement ; œil sur PRBS (ouvertures verticale
  et horizontale, gigue déterministe) ; convolution à partir d'un terme S.
- **Alimentation** (`pdn`) : impédance du PDN (régulateur, plans, condensateurs avec ESR,
  ESL et inductance de montage), impédance cible, choix glouton des découplages sous la
  cible, chute DC d'un plan maillé (résistance de feuille, vides, gradient conjugué).
- **Règles haute vitesse** (`rules`) : longueur max sans terminaison selon le temps de
  montée, stubs de vias contre Nyquist, désalignement de paire en ps ; sorties prêtes pour
  un DRC (règle, gravité, objet, mesure, limite, message).

## Commandes

`commands::commands()` liste les commandes `si.*` et `pi.*`, chacune avec son schéma JSON
(généré depuis le type des paramètres) et un exemple qui tourne ; `commands::run(id, json)`
les exécute. Les paramètres de ligne (Z0, délai par mètre, pertes) viennent de l'extérieur :
`ecadpro` les fournira à partir de l'empilement.

## Démo

```sh
cargo run --bin sipi-demo -- eye --out eye.svg --rate 10e9 --length 0.2
cargo run --bin sipi-demo -- tdr --out tdr.png --z 75
cargo run --bin sipi-demo -- list
```

Le SVG porte axes et légendes ; le PNG trace la même figure sans texte.

## Limites

- Paires couplées symétriques seulement (deux conducteurs identiques).
- La simulation temporelle non linéaire (IBIS) ne prend que des tronçons sans pertes ; les
  pertes passent par la voie fréquentielle, linéaire.
- Le PDN est un modèle localisé : pas de résonances de plans ni de position des condensateurs.
- L'IBIS simplifié prend des tables V-I en tension absolue et une rampe linéaire, pas de
  formes d'onde V-t.

## Vérification

```sh
cargo test
cargo clippy --all-targets
```
