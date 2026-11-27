# Piste A : chaîne complète, de l'idée à la fabrication

Date : 2026-11-27. Statut : brouillon à relire par Quentin. Parent :
`docs/specs/2026-11-27-sota-redesign.md` (section 5, piste A). Branche de départ :
`fusion-layout`.

## 1. But

Un projet réel (pièces, assemblage, carte électronique) va de l'idée à un dossier de
fabrication sans quitter ViaForm, sur Mac et sur iPad. Aujourd'hui cinq maillons manquent :
Gerber (K1), assemblage de ses propres pièces (K2), rendu affiché (K3), dossier Make (K4),
mises en plan (K5 en partie). Cette piste les ferme.

## 2. Décisions (Quentin, 2026-11-27)

| # | Décision |
|---|---|
| A-D1 | Le crate propre `pcb/` (`viaform-pcb`) **remplace** PCBCraft dans le bridge. Un seul moteur PCB. |
| A-D2 | Les joints vivent **dans le design**, créés avec le dialogue Joint de Fusion (Mac) et de Shapr3D (iPad) sur les commandes SolidCraft `joint.*`. Le modèle physique `assembly.json` en est dérivé par `mate_cad`. |
| A-D3 | Mises en plan **complètes** : vues, coupes, détails, cotes associatives, nomenclature, cartouche, export PDF et DXF. |
| A-D4 | Pas de format en plus de Gerber, perçage, placement et KiCad dans la piste A. ODB++ abandonné (Siemens ne permet pas clairement une implémentation open source), IPC-2581 reporté (texte payant, permis en pratique). Détails dans `pcb/CLEANROOM.md`. |

Règles du parent reprises : Mac identique à Fusion, iPad identique à Shapr3D, Mac et iPad
livrés ensemble, toute action est une commande avec schéma, pas de worktree, pas de tiret
cadratin.

## 3. Lots

La piste se découpe en six lots. A1 à A4 sont indépendants entre eux. A5 dépend de A1, A2 et
A4 (il les emballe). A6 vient en dernier.

### A1. Moteur PCB : remplacement de PCBCraft par `viaform-pcb`

**État.** `pcb/` passe 33 tests (`pcb/PARITY.md`, 2026-11-22) : schéma, ERC, mise à jour de la
carte, placement, autorouteur, DRC, zones, Gerber, Excellon, BOM, placement CSV, fichier
`board.vfpcb`, annuler/rétablir, déterminisme. Le bridge appelle encore PCBCraft (`pcb_*` dans
`bridge/src`, `vf_link_*` et `vf_bom_call` dans `core`).

**Travail.**
1. `bridge/src` : les fonctions `pcb_*` appellent `viaform_pcb::call` au lieu de
   `Session::execute`. Mêmes noms de commandes : le test
   `commands_listing_covers_the_swift_surface` garantit que chaque id utilisé par Swift existe.
2. `core/src/link.rs` : `vf_link_push` lit `link.geometry` (contour, épaisseur, trous,
   polygones de cuivre, boîtes des pièces) au lieu d'une session PCBCraft. `vf_link_mount`
   inchangé dans son principe, recâblé sur le nouveau modèle.
3. `core` BOM : `vf_bom_call` lit le `Project` de `viaform-pcb`.
4. Fichier `.viaform` : la carte devient `board.vfpcb`. Montée de version du format. Un ancien
   projet avec `board.pcbcraft` s'ouvre par une migration en lecture (PCBCraft lu une dernière
   fois comme données, conversion, enregistrement en `.vfpcb`). La migration est le seul code
   qui garde PCBCraft ; elle sort du binaire quand Quentin confirme que ses projets sont migrés.
5. Swift : corriger `PCBFootprint.padPosition` (rotation dans le mauvais sens, numéros de
   pastilles inversés sur les pièces symétriques, `PARITY.md` "Known gaps").
6. UI des commandes déjà dans le moteur et sans écran : contour et découpes de la carte,
   règles et classes de nets, valeur des composants, zones de cuivre (dessin, remplissage,
   relief thermique), routage auto (`route.auto`) avec progression et annulation sur le
   `core::flow::Worker`.
7. Fabrication : Gerber (cuivre, masque, sérigraphie, contour), Excellon, placement CSV,
   KiCad. La sérigraphie demande un rendu de texte (manque connu) : police vectorielle simple
   intégrée au crate.
8. IPC-2581 (A-D4) : écrivain dans `pcb/src/ipc2581.rs` d'après la spécification publique IPC-2581 (révision C,
   diffusée gratuitement par le consortium IPC-2581). Clean-room : spécification seule, aucun code tiers lu.
9. Barrières de parité restantes : Gerber et perçage ouverts sans erreur dans gerbv et
   tracespace ; `.kicad_pcb` ouvert dans KiCad 10 ; fichier IPC-2581 ouvert dans un
   visualiseur public gratuit.

**Hors lot.** Routeur 4 couches, push and shove, paires différentielles, accord de longueur,
feuilles hiérarchiques : piste B ou plus tard.

### A2. Assembler ses propres pièces

**État.** Le moteur a tout le jeu Fusion : `joint.create`, `edit`, `delete`, `drive`,
`limits`, `origin`, `rigid_group`, `as_built`, `motion_link`, `gear`, `rack_pinion`, `screw`,
`cam`, `contact.*`, plus 32 commandes de composants. `core/src/asm` sait dériver
`assembly.json` (`mate_cad`), calculer masse, interférences et étude de mouvement, exporter
MJCF et URDF. Swift ne s'en sert que pour les modèles bras et main, et seulement sur Mac.

**Travail.**
1. **Mac, identique à Fusion.** Menu ASSEMBLE : New Component, Joint (J), As-built Joint
   (Shift+J), Joint Origin, Rigid Group, Drive Joints, Motion Link, Contact Sets. Dialogue
   Joint à deux onglets (Position, Motion) avec aperçu animé du mouvement, comme Fusion.
   Joints dans le navigateur ("Rev1", "Slider 2") et dans la timeline. Références dans
   `docs/research/cad-ui/fusion-desktop.md` sections 3 et 4.
2. **iPad, identique à Shapr3D.** Mêmes capacités avec la colonne d'outils et les rangées
   d'options de Shapr3D (`docs/research/cad-ui/shapr3d-ipad.md`). L'atelier Assemble de
   l'iPad cesse d'être le canevas Design plus `TouchAssembleInspector` : il reçoit son
   `AssembleModel`.
3. **Modèle physique dérivé.** À chaque changement de joint dans le design,
   `Asm::call_with_cad("mate_cad")` met à jour `assembly.json` : types, origines, axes,
   limites ; les moteurs, amortissements et poses déjà saisis restent. Un type sans
   équivalent physique donne un avertissement visible, pas une erreur.
4. **Analyses sur le projet ouvert** (plus seulement les modèles) : propriétés de masse,
   interférences (`interference`), étude de mouvement avec timeline et courbes d'angles,
   export MJCF et URDF. Le bras et la main deviennent des projets d'exemple ordinaires.
5. Carte montée : la carte envoyée en 3D (A1) est un composant comme un autre, avec ses
   joints.

### A3. Rendu affiché et exporté

**État.** 61 commandes `render.*`. Swift appelle `render.start` et `render.preflight`, puis
rien : `render.status`, `render.result.*` et `render.export` ne sont jamais appelés.

**Travail.**
1. File de rendus en bas de l'atelier Render (VIAFORM-SPEC 7.7) : vignette, taille, état,
   progression lue sur `render.status`, annulation `render.cancel`.
2. Résultat : `render.result.view` affiché dans l'atelier, comparer (`render.compare` avec
   séparateur), épingler, rejeter, exporter (`render.export`, PNG et EXR).
3. Rendus enregistrés dans `<Projet>.viaform-data/renders/` avec la révision du design.
4. Matériaux de la bibliothèque (`render.library.*`) appliqués depuis le navigateur.
5. Mac : panneau Render de Fusion. iPad : mode Visualization de Shapr3D.

**Critère.** 3840 x 2160 à 512 échantillons en moins de 3 min sur M3 Pro (critère existant de
VIAFORM-SPEC 7.7, mesuré, pas supposé).

### A4. Mises en plan complètes

**État.** Le moteur n'a que `drawing.dxf` (contours plats). Pas de vues projetées, pas
d'arêtes cachées, pas de cotes.

**Où.** Nouveau crate `drawing/` dans ce dépôt (licence MIT OR Apache-2.0, comme `pcb/`,
`kin/`, `phys/`), appelé par le bridge (`bridge/src/drawing.rs`, `vf_drawing_call`).
Il ne va pas dans SolidCraft : le travail amont est réservé à la piste B, et un crate local
avance sans attendre de revue de PR.

**Entrées.** Les arêtes exactes du B-rep (courbes paramétriques, pas seulement le maillage)
et le maillage pour l'occultation, lus par commandes SolidCraft. Si une commande d'export des
courbes d'arêtes manque côté moteur, elle est ajoutée par une PR amont coordonnée avec la
piste B (seul point de contact).

**Contenu.**
1. Feuille : formats ISO A4 à A0 et ANSI A à E, cartouche modifiable, échelle, unités,
   projection premier ou troisième dièdre.
2. Vues : base, projetées, isométrique, coupe (plan et coupe brisée), détail, vue partielle.
   Lignes cachées en pointillé, arêtes tangentes optionnelles, filetages cosmétiques.
3. Calcul des lignes cachées : projection des arêtes exactes, découpage par occultation
   contre le maillage (lancers de rayons groupés par segment), précision fixée en mm papier.
4. Cotes : linéaire, alignée, angulaire, rayon, diamètre, ordonnée, chaîne ; tolérances et
   ajustements ISO 286 ; annotations de perçage. Cotes **associatives** : elles citent les
   arêtes par leur nom persistant du noyau et se mettent à jour quand le modèle change. Une
   cote dont l'arête a disparu passe en rouge, elle n'est jamais supprimée en silence.
5. Nomenclature et repères sur les mises en plan d'assemblage, depuis la BOM du projet.
6. Export PDF vectoriel et DXF (calques par type de ligne).
7. Mac : atelier Drawing de Fusion (ruban, navigateur de feuilles). iPad : Shapr3D n'a pas de
   mise en plan ; on suit sa grammaire (colonne d'outils, cartes de paramètres) pour placer
   vues et cotes au Pencil.

**Dépendance.** Les cotes associatives reposent sur les noms persistants. La piste B rend la
sélection Swift stable ; A4 lit les noms persistants directement dans le noyau et n'attend
pas B.

### A5. Dossier Make

**Contenu** (VIAFORM-SPEC 7.8, sans la politique `policy.mpk`, Train hors champ) :
- STEP par pièce, 3MF par pièce imprimée avec indications d'impression (orientation,
  matériau, buse) ;
- Gerber, Excellon, placement CSV, `.kicad_pcb`, fichier IPC-2581 (A1) ;
- mises en plan PDF et DXF (A4) ;
- `bom.csv` ;
- guide d'assemblage PDF : vues éclatées issues de Render (A3), ordre de montage tiré des
  joints (A2) ;
- `manifest.json` : révisions sources et empreintes de chaque fichier.

**Contrôles.** Imprimabilité (porte-à-faux, paroi minimale, taille du plateau, réutilise les
cartes de Generate), DRC, ERC, couverture des prix de la BOM, cohérence des révisions.
L'export est bloqué seulement par une erreur, jamais par un avertissement ; chaque
avertissement donne une piste de correction. La barre d'état affiche toujours "Rien n'est
commandé automatiquement" (R-1).

**Reproductibilité.** Rouvrir le projet du dossier aux révisions du manifeste redonne les
mêmes empreintes de fichiers.

### A6. Clôture

1. Réécrire `IMPROVEMENTS.md` : ce qui est fait sort, ce qui reste renvoie aux pistes B et C.
2. Mettre à jour `README.md` (fonctions, captures) et `pcb/PARITY.md` (barrières fermées).
3. Captures Mac et iPad de chaque atelier touché, dans `docs/`.

## 4. Architecture et données

```
Swift (Desk, Touch, Shared)
   |  C ABI
bridge/  pcb_* -> viaform_pcb::call     vf_asm_call -> core::asm (mate_cad)
         vf_drawing_call -> drawing/    sc_* -> SolidCraft (joint.*, render.*)
   |
core/    link (link.geometry), bom, flow::Worker (jobs longs), project (.viaform)
pcb/     moteur PCB + Gerber, Excellon, IPC-2581, KiCad
drawing/ vues, lignes cachées, cotes, PDF, DXF
```

Fichier `.viaform` après la piste A : `viaform.json` (version montée), `design.solidcraft`,
`board.vfpcb`, `assembly.json`, `drawings/*.json` (feuilles, vues, cotes avec noms
persistants), renders dans le dossier `.viaform-data` voisin. Un fichier d'une version plus
récente reste refusé avec un message.

Jobs longs (routage auto, rendu, calcul des lignes cachées sur grosse pièce, dossier Make) :
tous sur `core::flow::Worker`, avec progression, annulation par Cmd-. et jamais sur le fil
principal.

## 5. Erreurs

- Toute commande qui échoue laisse le document inchangé (erreurs atomiques, déjà vrai dans
  `pcb/` et SolidCraft) et affiche le message du moteur dans l'`InlineError` du dialogue.
- Migration `board.pcbcraft` en échec : le projet s'ouvre sans carte, avec un bandeau qui dit
  pourquoi et propose de réessayer ; l'ancien fichier n'est jamais écrasé.
- Joint sans équivalent physique : avertissement dans Assemble, le joint reste dans le design.
- Cote orpheline : rouge, listée dans un panneau "À revoir".
- Dossier Make : erreurs bloquantes et avertissements listés avec leur correction.

## 6. Tests

- Rust : `cargo test --workspace --exclude viaform-node` vert à chaque commit ; nouveaux tests
  dans `pcb/` (sérigraphie, IPC-2581), `drawing/` (projection, lignes cachées sur cas connus,
  cotes qui suivent une modification amont, PDF et DXF relus), `core` (link sur
  `link.geometry`, migration `.pcbcraft`, `mate_cad` sur un design utilisateur).
- Swift : `SolidCraft --selftest` étendu (joint créé et piloté, rendu récupéré, vue de mise en
  plan placée, dossier Make écrit) sur Mac et simulateur iPad.
- Externes : gerbv et tracespace ouvrent les Gerber ; KiCad 10 ouvre le `.kicad_pcb` ;
  visualiseur IPC-2581 ouvre l'archive. Ces outils sont installés pour le test, rien n'est
  envoyé en ligne.
- Bout en bout : le sample HandKit et le contrôleur de vol du drone refaits dans l'app
  (assemblage avec joints, carte routée, mise en plan d'une pièce, dossier Make complet) sur
  Mac puis sur iPad.

## 7. Critère de fin de piste

1. HandKit : assemblage piloté par ses joints, interférences vérifiées, mise en plan cotée
   de la paume, dossier Make complet et reproductible.
2. Une carte simple (contrôleur de vol du drone) : routée, DRC propre, Gerber ouverts sans
   erreur dans gerbv, fichier IPC-2581 lisible, montée dans le boîtier.
3. Les deux sur Mac et sur iPad, vérifiés à la main par Quentin.
4. PCBCraft ne reste que dans le code de migration.

## 8. Risques

- **Taille d'A4.** Les mises en plan complètes sont le plus gros lot (plusieurs semaines).
  Ordre interne : feuille et vues, puis lignes cachées, puis coupes et détails, puis cotes,
  puis nomenclature. Chaque étape est utilisable seule.
- **ODB++.** La spécification est gratuite mais diffusée par Siemens sous ses conditions : les
  relire avant d'écrire le code, et confirmer qu'une implémentation open source est permise.
  Si non, repli sur IPC-2581 (norme ouverte), à trancher par Quentin à ce moment-là.
- **Migration PCBCraft.** Les projets existants de Quentin avec carte doivent être migrés
  avant de retirer PCBCraft du binaire ; liste à faire au début d'A1.
- **Points de contact.** Seuls fichiers partagés avec les pistes B et C : `bridge/src/lib.rs`,
  `bridge/Cargo.toml`, `Cargo.toml` racine, `apple/project.yml`, `Desk/ProjectWindow.swift`,
  format `.viaform` (montée de version coordonnée avec la piste B). Ajouts d'une ligne,
  commit immédiat.
