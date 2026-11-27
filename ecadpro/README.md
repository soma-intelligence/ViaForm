# viaform-ecadpro

Électronique pro de base pour ViaForm (palier 1 de la feuille de route) : empilement des
couches, impédance contrôlée, paires différentielles et accord de longueurs. Crate autonome,
que le moteur PCB (`pcb/`) appellera plus tard. Licence MIT OR Apache-2.0.

## Ce qu'il fait

| Module | Contenu |
|---|---|
| `stackup` | Empilement cuivre et diélectriques, Dk/Df en fréquence (modèle de Djordjevic-Sarkar), validation, quatre empilements types 2, 4 et 6 couches (JLCPCB, PCBWay), source et date dans chaque modèle |
| `impedance` | Microruban (Hammerstad-Jensen, dispersion Kirschning-Jansen, IPC-2141A), ruban centré et décentré (Cohn, Wheeler), coplanaire avec masse (Ghione-Naldi), paires couplées (Cohn, IPC-2141A) ; solveur 2D par éléments finis pour vérifier les formules et traiter le vernis, deux diélectriques ou toute section ; calcul inverse de largeur ou d'écart |
| `diffpair` | Règles (impédance, écart, longueur découplée, désalignement) et vérification d'un tracé de paire |
| `length` | Délai par couche, vias, groupes d'accord avec tolérance en mm ou en ps, rapport des écarts |
| `meander` | Méandres trombone et dent de scie dans une zone, sans auto-intersection ni violation d'espacement ou de dégagement |
| `commands` | `ecad.stackup.*`, `ecad.impedance.*`, `ecad.diffpair.check`, `ecad.length.report`, `ecad.length.tune`, chacune avec son schéma JSON d'entrée et de sortie |

Unités du moteur PCB : millimètres en JSON, couches `F.Cu`, `In1.Cu`.. `B.Cu`, points
`{"x", "y"}` ; les méandres sortent arrondis au nanomètre.

## Essayer

```sh
cargo run --release -- demo
cargo run --release -- schema ecad.impedance.solve
echo '{"template":"jlcpcb_4l_jlc04161h_7628","layer":"F.Cu","width":0.3,"target":50}' \
  | cargo run --release -- run ecad.impedance.solve -
cargo test && cargo clippy --all-targets
```

## Précision

- Solveur contre formules dans leur domaine : microruban et ruban à 2 %, coplanaire à 2,5 %,
  paire en ruban à 2 % de Cohn (exact), paire en microruban à 8 % d'IPC-2141A (formule
  approchée). Références publiées dans `tests/formulas.rs` (exemples 3.5 et 3.7 de Pozar,
  synthèse de Pozar, limites exactes).
- Les formules ignorent le vernis épargne et décrivent mal un ruban très décentré : un
  avertissement le dit, `method: "solver"` ou `"both"` tranche.

## Limites

- Quasi-statique : pas de pertes conducteur, pas de rugosité, pas d'effet de peau ; seul le Dk
  suit la fréquence (et la dispersion du microruban côté formule).
- Couches voisines supposées plans de référence pleins ; coplanaire seulement en couche externe.
- Df des modèles de fab : valeur FR-4 typique (0,02), les fabs ne la publient pas ; fréquence
  du Dk publié supposée à 1 GHz. Empilement 6 couches JLCPCB : 1,55 mm (build « no
  requirement » de leur page).
- Méandres sur segments droits uniquement, une amplitude commune, pas de couplage propre du
  méandre dans le délai ; dent de scie limitée à environ 57 % de longueur ajoutée par longueur
  de segment (règle d'espacement à la pointe).

## Clean-room

Écrit depuis les articles et ouvrages cités dans le code (Hammerstad-Jensen 1980,
Kirschning-Jansen 1982, Cohn 1954 et 1955, Wheeler 1978, Wadell 1991, Ghione-Naldi 1987,
IPC-2141A, Pozar, Djordjevic et al. 2001, Jin, Paul) et des pages publiques d'empilement de
JLCPCB et PCBWay. Aucun code de KiCad, PCBCraft ou autre outil GPL lu ; `pcb/src` lu
seulement pour les conventions.
