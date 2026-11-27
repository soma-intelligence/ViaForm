# ViaForm au niveau de l'état de l'art : document parent

Date : 2026-11-27. Statut : brouillon à relire par Quentin. Branche de départ : `fusion-layout`.

Ce document fixe le but, la matrice des écarts et le découpage en trois pistes parallèles.
Chaque piste aura ensuite sa propre spec puis son plan d'exécution. Rien n'est codé ici.

## 1. But et règles

**But.** ViaForm devient l'outil de travail réel de Quentin : concevoir ses pièces, ses
assemblages et ses cartes (HandKit, MirrorCam, drone) et les envoyer en fabrication sans
repasser par Fusion ou KiCad. "Au niveau de l'état de l'art" veut dire : chaque capacité
classée "table stakes" dans les revues 2026 est présente, et ViaForm a au moins trois
différenciateurs que les leaders n'ont pas.

**Règles reprises (décisions du propriétaire, non rediscutées ici) :**
- Mac identique à Autodesk Fusion, iPad identique à Shapr3D : positions, tailles, noms,
  dialogues, comportement. Seuls logos, dessins d'icônes (SF Symbols) et noms de marque
  restent à nous. Comportements SolidWorks derrière le réglage "SolidWorks extras", éteint par
  défaut.
- Mac et iPad à égalité : chaque fonction livrée sur les deux, avec l'iPhone en version
  réduite quand l'écran le permet.
- Electron hors champ (maintenance, décision D-1).
- Toute action passe par une commande du moteur avec schéma. Pas de logique métier en Swift
  quand elle peut vivre dans le cœur Rust.
- Pas de git worktree. Pas de tiret cadratin dans le code, les docs et les commits.

**Hors champ :** comptes, synchronisation cloud et collaboration temps réel (VIAFORM-SPEC 10),
Train au-delà du drone, lien robot réel (P7-2), App Store.

## 2. Sources

- Revues état de l'art du 2026-11-27 : `docs/research/sota-review/cad.md`,
  `electronics.md`, `generative-sim.md`, `ai-agents.md`.
- Références d'interface : `docs/research/cad-ui/` (Fusion, Shapr3D, SolidWorks, `gaps.md`).
- Spec produit : `docs/specs/VIAFORM-SPEC.md`. Audit UI/UX : `docs/specs/UI-UX-AUDIT.md`.
- Inventaire du code fait le 2026-11-27 sur `fusion-layout` (résumé en section 3).

## 3. Où en est le code (2026-11-27)

**Solide.** Esquisse au niveau Fusion/Shapr3D : sélection de courbes et de points, glyphes de
contraintes, état défini (DOF), contraintes selon la sélection, cote par clic, glisser de
points sur Mac et iPad. Dialogues typés avec aperçu en direct, Edit Feature dans le dialogue
de l'outil, timeline, paramètres, coupe réelle, gizmo, view cube. Les P0 de l'audit UI/UX et
les écarts prioritaires de `gaps.md` sont fermés dans le code (pas encore vérifiés à la main).
Generate complet (étude, exécution, résultats, cartes). BOM, bibliothèques fournisseurs,
fichier `.viaform`, garde des changements non enregistrés.

**Ce qui bloque un projet réel :**

| # | Manque | Preuve |
|---|---|---|
| K1 | Pas de Gerber depuis l'app : le crate `pcb/` (autorouteur, Gerber, Excellon, zones, ERC/DRC) n'est pas lié au bridge | `bridge/Cargo.toml` ne liste que `pcbcraft-engine` |
| K2 | Assemble n'ouvre que les modèles bras et main, et seulement sur Mac | `Shared/Assemble/AssembleModel.swift:170,197`; Touch n'a pas d'`AssembleModel` |
| K3 | Rendu lancé mais image jamais récupérée ni affichée | aucun appel à `render.status`, `render.result.*`, `render.export` |
| K4 | Make = exports seuls, pas de dossier de fabrication | `Desk/StageDetail.swift:819` |
| K5 | Mises en plan, tôlerie, surfaces : commandes moteur sans UI dédiée | `drawing.*` une commande, 13 tôlerie, 19 surfaces |
| K6 | Pas de calcul de résistance sur les pièces de l'utilisateur | Simulate = drone et bras seulement |
| K7 | Aucune IA dans l'app | `Desk/StartWindow.swift:112-132` "Coming soon" |

**Dans le moteur, pas dans l'app :** `sketch.auto_constrain` (B-6), optimisation thermique
(`generative/src/solid/thermal*`), solveur fluide (`fluid/` non lié), verbes d'assemblage de
`core/src/asm`, 21 outils MCP de SolidCraft au commit épinglé (`engines/solidcraft/crates/mcp`), 369 commandes encore sans schéma typé. Le moteur a des
noms persistants (`crates/doc`: `persistent_name.rs`, `naming.rs`, `name_lookup.rs`), mais les apps
Swift sélectionnent par index de face (le commit `3a6dff5` retrouve une sélection par le point
cliqué) : à vérifier dans la spec de la piste B.

`IMPROVEMENTS.md` est périmé (dit "rien n'est fait" alors que les points 1 à 4, 7 et 9 sont
dans le code) : à réécrire ou supprimer en fin de piste A.

## 4. Matrice des écarts

Niveau : **T** = table stakes, **D** = différenciateur, **F** = frontière. État : **ok**,
**moteur** (le moteur l'a, pas l'UI), **non** (absent). Piste : A, B ou C (section 5).

### 4.1 Design 3D

| Capacité | Niveau | État | Piste |
|---|---|---|---|
| Références de faces et arêtes stables après une modification amont | T | moteur (à vérifier) | B |
| Esquisse entièrement contrainte, recherche de la géométrie sous-contrainte | T | partiel (DOF ok, recherche non) | B |
| Contraintes automatiques à l'esquisse | T | moteur | B |
| Même panneau pour créer et rééditer une fonction | T | ok | |
| Assemblage de ses propres pièces : composants, joints, interférences, mouvement | T | non (modèles seulement) | A |
| Mises en plan associatives, mises à jour automatiques | T | moteur | A |
| Tôlerie (bride, dépliage, mise à plat) | T | moteur | B |
| Configurations et familles de pièces | D | non | B |
| Analyse de surface : zébra, courbure, dépouille | T | moteur (champ `analysis` de la scène) | B |
| Continuité G2/G3 et surfaçage | D | moteur partiel | B |
| Apple Pencil Pro : squeeze, rotation, survol | D (Shapr3D ne l'a pas) | non | B |
| Import STEP vers historique modifiable | F | non | hors champ v1 |

### 4.2 Électronique

| Capacité | Niveau | État | Piste |
|---|---|---|---|
| Gerber, Excellon, fichier de placement depuis l'app | T | non (crate `pcb/` non lié) | A |
| Zones de cuivre, ERC/DRC complets, autorouteur | T | non (même cause) | A |
| ODB++ ou IPC-2581 | D | non | A |
| Pièces au-delà des 4 types intégrés, via bibliothèques et KiCad | T | partiel | A |
| Carte et boîtier dans un seul modèle, lien dans les deux sens | D (personne ne l'a en un seul modèle) | sens unique | B |
| Limites du boîtier comme règles DRC, collision 3D dans le DRC | F | non | B |
| Routage IA (Quilter, DeepPCB) via fichiers KiCad | D | non | C |

### 4.3 Génératif et simulation

| Capacité | Niveau | État | Piste |
|---|---|---|---|
| FEA statique, modale, thermique dans la fenêtre CAO | T | non sur pièces utilisateur | B |
| Optimisation topologique avec procédés de fabrication | T | ok | |
| Aperçu de simulation interactif sur GPU (Metal) | D (aucun concurrent sur GPU Apple trouvé, non vérifié) | non | B |
| Optimisation thermique | D | moteur | B |
| Fluide (LBM) | D | crate non lié | hors champ v1 |
| Résultats reproductibles au bit près | D | ok (à mettre en avant) | |
| Agent qui prépare l'étude et explique les résultats | D | non | C |

### 4.4 IA et agents

| Capacité | Niveau | État | Piste |
|---|---|---|---|
| Modifier le modèle existant par intention | D | non | C |
| Boucle d'auto-vérification après chaque étape (mesures, rendu) | D | non | C |
| Plan, aperçu fantôme, accord jusqu'à l'étape N, annulation groupée | T pour tout agent | non (prévu VIAFORM-SPEC 9.4) | C |
| Sélection des 20 à 40 commandes utiles par étape | requis par 568 commandes | non | C |
| Couche de code fine qui compile en commandes | D | non | C |
| Outil "rendu de la vue en image" pour l'agent | requis | non | C |
| Serveur MCP de l'app (projet ouvert, pas seulement le moteur) | D | moteur seulement | C |

## 5. Les trois pistes

Les trois pistes avancent en parallèle. Chacune a sa spec, son plan, sa session et ses
commits. Chaque piste livre sur Mac et iPad ensemble.

### Piste A : chaîne complète

But : un projet entier (pièce, assemblage, carte) va de l'idée à la fabrication sans quitter
ViaForm. Contenu : K1 (lier `pcb/`, Gerber, Excellon, placement, zones, ERC/DRC, autorouteur,
ODB++ ou IPC-2581), K2 (Assemble sur ses propres pièces, Mac et iPad, via `core/src/asm`), K3
(rendu suivi, affiché, exporté), K4 (dossier Make : manifeste, Gerber, 3MF avec indications
d'impression, vérifications), mises en plan. Fin : réécrire `IMPROVEMENTS.md`.

Propriétaire de : `pcb/` côté bridge (`bridge/src/pcb*.rs`), `Shared/Assemble`,
`Desk/AssembleRibbon.swift`, Touch Assemble, Render, Make, Drawing.

Critère de fin : le sample HandKit et une carte simple refaits dans l'app, Gerber ouverts sans
erreur dans un visualiseur public, sur Mac et sur iPad.

### Piste B : cœur CAD et différenciateurs

But : le cœur CAD au niveau 2026 et deux différenciateurs nets. Contenu : sélection par noms
persistants, contraintes automatiques, recherche de géométrie sous-contrainte, tôlerie,
configurations, analyse zébra et courbure, Pencil Pro ; co-conception carte et boîtier (lien
dans les deux sens, limites du boîtier en règles DRC, collision 3D) ; FEA sur pièces
utilisateur avec aperçu GPU Metal ; optimisation thermique affichée.

Propriétaire de : PR upstream vers `engines/solidcraft`, `core/src/link`, `Shared/Sketch*`,
`Shared/Render` (picking, analyse), Simulate FEA, `generative/` thermique.

Critère de fin : une modification amont garde toutes les sélections et fonctions aval sur les
samples ; une carte qui touche le boîtier sort en erreur DRC ; une FEA statique d'une pièce
HandKit donne contraintes et déplacements avec aperçu interactif.

### Piste C : agent

But : un agent qui modifie le projet ouvert par intention, en sûreté. Contenu : nouveau crate
`agent/` (sélection des commandes par étape, couche de code fine vers commandes, boucle
d'auto-vérification avec mesures et rendu de la vue), UX dans `Shared/Agent/` (plan, aperçu
fantôme via `applyPreview`, accord jusqu'à l'étape N, annulation groupée, journal des
mesures et captures utilisées), serveur MCP du projet ouvert, champ de la fenêtre de départ.
Modèles : Azure, conformément au reste de Soma (fournisseur et modèle fixés dans la spec C).

Propriétaire de : `agent/`, `bridge/src/agent.rs`, `Shared/Agent/`, `Desk/StartWindow.swift`.

Critère de fin : sur HandKit, "épaissis la paume de 2 mm et ajoute un congé de 1 mm sur ses
arêtes" produit un plan, un aperçu, s'applique après accord et s'annule en un geste.

## 6. Points de rencontre entre pistes

- **Identifiants stables** : la piste B les livre, la piste C les consomme. Tant qu'ils ne
  sont pas là, la piste C cite les faces par les noms persistants du noyau tels quels.
- **Bridge** : chaque piste ajoute son propre module (`bridge/src/<piste>*.rs`). Les fichiers
  partagés (`bridge/src/lib.rs`, `bridge/Cargo.toml`, `Desk/ProjectWindow.swift`,
  `project.yml`) ne reçoivent que des ajouts d'une ligne d'enregistrement, un rédacteur à la
  fois, commit immédiat.
- **Lien carte et 3D** : la piste A rend la carte fabricable, la piste B change le lien. Le
  format `.viaform` change en piste A (carte `board.vfpcb`, mises en plan) et en piste B ;
  chaque changement monte la version du format, un rédacteur à la fois.
- **Tests** : `cargo test --workspace --exclude viaform-node`, `SolidCraft --selftest` et les
  tests Swift restent verts à chaque commit, quelle que soit la piste.

## 7. Exécution

1. Quentin relit ce document.
2. Une spec par piste (A, B, C), relue une par une.
3. Un plan par spec (skill writing-plans).
4. Une session par piste dans le checkout principal : chaque session ne touche que ses
   fichiers, ne change pas de branche, ne fait pas `git add -A`.
5. Vérification à la main par Quentin à la fin de chaque piste (lancement d'app depuis le
   shell : autorisation macOS du dossier Bureau à accepter une fois).

## 8. Questions ouvertes

- Q1 : modèle et fournisseur de l'agent (Azure gpt-6.1-sol comme Hermes, ou Claude) : à
  trancher dans la spec C.
- Q2 : tranchée le 2026-11-27, ODB++ (spec piste A, A-D4).
- Q3 : la FEA tourne-t-elle dans `phys/` ou dans un nouveau crate `fea/` (piste B).
