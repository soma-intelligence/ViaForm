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
- **Paquet partagé avec le cloud** : ce format binaire est le seul que lit et écrit le service
  F4 (`application/x-viaform-pack`, `cloud/internal/pack`, décrit dans `cloud/API.md` et dans
  `src/sync.rs`). Le paquet ne porte pas d'identifiants : chaque côté calcule le SHA-256 des
  octets de l'objet (64 chiffres hexadécimaux). Le cloud n'applique pas les refs d'un paquet
  reçu (elles passent par son API de refs, en compare-and-swap) et renvoie des paquets sans
  refs. `tests/cloud_interop.rs` vérifie les deux sens avec les fichiers de `cloud/testdata` ;
  après un changement de format : `VIAFORM_WRITE_TESTDATA=1 cargo test` ici, puis
  `VIAFORM_WRITE_TESTDATA=1 go test ./internal/app/` dans `cloud/`.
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

## Branchement au format `.viaform`

Fait (VF-42). Chaque enregistrement d'un projet `.viaform` crée un commit de ce magasin, rangé
dans `<Nom>.viaform-data/history/` (le dossier de données du projet, à côté des rendus). Le
commit prend les entrées du zip enregistré telles quelles : `design.solidcraft`, `board.vfpcb`,
les fichiers annexes et les entrées de versions et de compatibilité (`items/`, `compat/`,
`firmware/`, `cables/`). Un enregistrement identique au dernier commit ne crée rien ;
« Enregistrer sous » copie l'historique dans le nouveau dossier de données.

Le code est dans `core/src/compat/record.rs` (`record`, `history_dir`, `data_folder`) ; les
versions d'un élément et le graphe de compatibilité sont lus par le crate `viaform-compat`
(`compat/README.md`). Les étiquettes de version sont `<élément>/<libellé>` (`refs/tags/`).

Reste à faire : les commandes `history.commit`, `history.checkout`, `history.branch.*` ne servent
pas encore à un projet (leur commit ne prend que du texte, il écraserait les entrées binaires) ;
l'écran Versions de la fenêtre Pro reste en lecture seule sur l'historique d'un projet. La
synchronisation (F4) lit les refs du cloud, appelle `missing_for` / `pack_for`, envoie le paquet
et déplace les refs en compare-and-swap ; dans l'autre sens, elle demande les objets manquants
et les reçoit avec `receive_pack`.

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
