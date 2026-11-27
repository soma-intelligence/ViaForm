# viaform-history

Historique local des projets ViaForm (fondation F3, décision P-D5 : local d'abord, comme Git,
hors ligne). Le service cloud F4 synchronisera plus tard les mêmes objets.

Licence : MIT OR Apache-2.0. Dépendances : `serde`, `serde_json`, `sha2`.

## Ce que fait le crate

- **Objets adressés par contenu** (SHA-256 de `<type> <taille>\0<contenu>`) :
  - *blob* : le contenu d'un fichier du projet (conception, carte, mise en plan, mesures...) ;
  - *arbre* : la liste triée des fichiers (chemin vers blob), un instantané du projet ;
  - *commit* : arbre, parents, auteur, date, message, révision du moteur.
- **Refs** : branches (`refs/heads/`), étiquettes de version (`refs/tags/`, jamais déplacées),
  HEAD (sur une branche, ou détaché sur un commit).
- **Opérations** : `init`, `commit` (le projet entier), `log`, `checkout` (renvoie les contenus),
  branches (créer, lister, supprimer, renommer), étiquettes, `diff` par fichier (ajouté,
  supprimé, modifié, avec empreintes), `merge_base`, `merge` à trois voies par fichier.
- **Fusion** : un fichier changé d'un seul côté passe tout seul. Changé des deux côtés,
  différemment, il revient en `MergeOutcome::Conflicts` sans rien écrire ; on rappelle `merge`
  avec `Resolution::KeepMine` ou `KeepTheirs` pour chaque fichier.
- **Synchronisation** : `missing_for(refs de l'autre)` calcule ce que l'autre côté n'a pas,
  `pack_for` construit le paquet, `Pack::encode/decode` le sérialise (somme de contrôle),
  `receive_pack` vérifie chaque objet, crée les refs absentes, avance les branches en retard
  et signale les branches divergentes (à fusionner puis renvoyer).
- **Intégrité** : chaque lecture revérifie l'empreinte ; `verify()` parcourt tout le magasin
  (objets, liens entre objets, refs, HEAD). Écritures atomiques (fichier temporaire, flush,
  renommage).
- **Format** `viaform.history/1` (manifeste `viaform-history.json`, en-tête des paquets). Un
  format plus récent est refusé : « this history was written by a newer ViaForm
  (viaform.history/2); update ViaForm to read it ».

## Disposition sur disque

```text
<dossier>/viaform-history.json
<dossier>/HEAD
<dossier>/objects/ab/cdef...
<dossier>/refs/heads/<branche>
<dossier>/refs/tags/<étiquette>
```

## Branchement prévu au format `.viaform` (plus tard, pas dans ce lot)

À faire lors de l'étape de câblage commune (feuille de route, section 2), un seul rédacteur :

1. Ajouter `history` aux membres du workspace racine et retirer la table `[workspace]` vide
   de ce `Cargo.toml`.
2. Ranger l'historique à côté du projet : `Bracket.viaform` et `Bracket.viaform-history/`.
   Un dossier plutôt que des entrées du zip, pour ne pas réécrire tout le zip à chaque commit.
   Option plus tard : exporter l'historique dans le zip sous forme de `Pack` pour l'envoyer.
3. Dans `core/src/project.rs`, une fonction `snapshot(ws)` produit le `Snapshot` à partir des
   fichiers que `save` écrit déjà (`design.solidcraft`, `board.pcbcraft`, plus les mises en
   plan et mesures quand elles existent), et `restore(ws, files)` fait l'inverse de `open`.
   La révision du moteur vient de `env!("CARGO_PKG_VERSION")` et du format SolidCraft
   (`solidcraft-container/1`).
4. Commandes du moteur avec schéma : `history.commit`, `history.log`, `history.checkout`,
   `history.branch.*`, `history.tag`, `history.diff`, `history.merge`, exposées par le bridge.
5. F4 : le service échange les refs, appelle `missing_for` / `pack_for` / `receive_pack`.

## Limites connues

- Fusion au niveau du fichier seulement : `design.solidcraft` est lui-même un zip, deux
  modifications du même fichier sont toujours un conflit. La fusion par objet (fonction,
  esquisse, composant) viendra avec les noms persistants (F7).
- Pas de verrou entre processus : un seul écrivain à la fois par historique.
- Objets stockés non compressés, pas de ramasse-miettes des objets orphelins.
- Ancêtre commun : en cas de fusions croisées, le plus récent des meilleurs candidats est
  retenu (pas de fusion récursive comme Git).

## Tests

```sh
cd history && cargo test
```
