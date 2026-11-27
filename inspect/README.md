# viaform-inspect

Palier 1 de ViaForm pro, boucle réel-virtuel 3 : contrôle de la pièce fabriquée. Coeur Rust,
sans `unsafe`, licence MIT OR Apache-2.0. Chaque contrôle sort un `MeasureRecord`
`viaform.measure/1` validé (crate `../measure`).

## Étapes

- **E0, compensation.** Profils machine + matière + réglages. Pièce témoin (plaque, trous de 3 à
  10 mm, tour) en tailles s, m, l. Saisie au pied à coulisse (deux lectures moyennées, incertitude
  combinée). Modèle `scale_holes` : échelle par axe, correction de contour, correction de trou,
  ajusté par moindres carrés avec résidu croisé. Sortie en réglages trancheur (3MF Bambu et Prusa,
  échelle dans la transformation de l'objet) ou en maillage précompensé.
- **E1, scan.** Import PLY, OBJ, STL et XYZ (maillage ou nuage), unités m, cm, mm, in, Y vers le
  haut converti. Échelle par sphères de référence (`inspect.scale.solve`) avec contrôle de
  cohérence. ICP point-plan, en meilleur ajustement ou sur références 3-2-1, sans jamais libérer
  l'échelle. Carte d'écart signée par sommet (moyenne, RMS, p95, histogramme, pire zone), grille
  uniforme pour le point le plus proche.
- **E2, verdict.** Ajustements plan, cylindre, sphère et cercle (moindres carrés ou zone minimale).
  Verdict ISO 14253-1 à trois états (conforme, non conforme, indéterminé) avec bande de garde k=2 :
  une tolérance sous 4 u ne peut pas être conforme. Rapport JSON ou CSV.

## Commandes

`commands()` liste les 15 commandes et leur schéma JSON (`inspect.check.new`,
`inspect.scan.import`, `inspect.scale.solve`, `inspect.align`, `inspect.deviation`,
`inspect.feature.fit`, `inspect.measure.add`, `inspect.judge`, `inspect.report`,
`inspect.record`, `compensate.profile.new`, `compensate.artifact.generate`,
`compensate.profile.fit`, `compensate.preview`, `compensate.apply`). `Session::call` vérifie les
paramètres contre le schéma avant d'agir.

```
cargo run --bin viaform-inspect -- schemas
cargo run --bin viaform-inspect -- demo /tmp/inspect-demo
cargo run --bin viaform-inspect -- run script.json
```

## Tests

`cargo test` : données synthétiques. Face déplacée de 0,30 mm sur scan bruité retrouvée à 0,02 mm
près, échelle à 0,05 % près ; cas conforme, non conforme, indéterminé ; compensation qui ramène la
longueur de 100 mm et les trous sous 0,1 mm d'erreur.

## Pas encore

Rapport PDF, scans USDZ et 3MF, échelle par marqueurs, tolérances lues sur le plan, modèle de
compensation `field` (E5). Pas encore branché au workspace ni au bridge.
