# viaform-router

Routeur interactif de ViaForm (palier 3) : on tire une piste et le routeur pousse les pistes
voisines (push and shove), contourne les obstacles ou change de couche par un via. Il accorde
aussi les longueurs d'une piste ou d'une paire différentielle avec des méandres.

Crate Rust indépendante, sans `unsafe`. Licence MIT OR Apache-2.0.

## Ce qu'il fait

- **Modèle** : couches, segments (largeur, angles à 45 degrés), arcs, vias, pastilles,
  zones interdites, contour de carte, règles de clearance par classe de net, index spatial
  par grille. Unités internes en nanomètres entiers, millimètres en JSON, noms de couches KiCad.
- **Modes** : `ignore` (aucune vérification), `walkaround` (plus court chemin à 45 degrés
  autour des obstacles, A* sur les enveloppes octogonales), `shove` (poussée en chaîne avec
  limite d'itérations et retour arrière complet en cas de refus).
- **Lissage** : raccourcis puis chanfreins des angles droits, seulement sur la partie modifiée.
- **Changement de couche** : `route.via` pose un via traversant au bout de la tête.
- **Paires différentielles** : les deux pistes sont tirées ensemble à partir d'une ligne
  médiane, au gap défini par la paire (vérifié avec `ecadpro::diffpair`).
- **Accord de longueur** : méandres `ecadpro::meander` sur une piste ou une paire, vers une
  longueur cible ou celle d'un autre net.
- **Annuler / refaire** par instantanés de la carte. Même entrée, même résultat (aucun
  hasard, conteneurs ordonnés, hachage fixe).

Un refus est propre : la tête s'arrête au dernier point légal, la carte ne change pas, et la
raison est donnée (`fixed`, `anchored`, `iteration_limit`, `wrap`, `unresolved`).

## Commandes

Chaque commande a un JSON Schema (`viaform-router schema`) :

`board.load`, `board.get`, `board.check`, `route.start`, `route.move`, `route.via`,
`route.commit`, `route.cancel`, `route.tune`, `history.undo`, `history.redo`.

## Démo

```sh
cargo run --release -- demo out/          # SVG avant / après pour chaque scénario
cargo run --release -- run script.json out/
cargo run --release -- schema
```

## Tests

```sh
cargo test
cargo clippy --all-targets
```

Les tests vérifient : DRC propre après chaque opération, poussée en chaîne dans un faisceau de
pistes parallèles, refus propre sur une pastille fixe ou une extrémité ancrée, plus court
chemin du walkaround sur des cas connus, gap constant d'une paire, déterminisme, et un pas de
shove sous 16 ms sur une carte de 3000 segments (mesure indicative, profil de test).

## Limites

- Les arcs ne sont pas poussés : ce sont des obstacles fixes.
- Vias traversants seulement. Pas de via au milieu d'une paire différentielle.
- Le walkaround d'une paire n'est pas géré (la paire passe en shove ou en ignore).
- Les détours suivent des enveloppes convexes : ils peuvent être plus larges que nécessaire.
- Le temps par pas dépend de la machine ; le test de performance est indicatif.

## Salle blanche

Écrit à partir de la littérature publique sur le routage interactif (contournement par
enveloppes, poussée en chaîne par rangs). Aucun code du routeur KiCad (PNS) ni de PCBCraft n'a
été lu. Seule dépendance interne : `viaform-ecadpro` (paires et méandres), utilisée sans
modification.
