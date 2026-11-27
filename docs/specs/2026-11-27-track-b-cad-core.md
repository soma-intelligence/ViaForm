# Piste B : cœur CAD au niveau 2026 et différenciateurs

Date : 2026-11-27. Statut : brouillon à relire par Quentin. Parent :
`docs/specs/2026-11-27-sota-redesign.md` (section 5, piste B ; section 6 ; matrice section 4).
Spec sœur : `docs/specs/2026-11-27-track-a-full-chain.md`. Branche de départ : `fusion-layout`.

## 1. But

Le cœur CAD de ViaForm passe au niveau des revues 2026 (`docs/research/sota-review/cad.md`,
classement 1, 2, 6, 10, 15) et gagne deux différenciateurs nets que les leaders n'ont pas en un
seul modèle : la co-conception carte et boîtier (`electronics.md`, rangs 1 et 2) et la FEA sur
les pièces de l'utilisateur avec aperçu interactif sur le GPU Apple (`generative-sim.md`,
rangs 1 et 3). Neuf sujets : sélection par noms persistants, contraintes automatiques et
recherche de géométrie sous-contrainte, tôlerie, configurations, analyse de surface, Apple
Pencil Pro, co-conception ECAD-MCAD, FEA statique, modale et thermique avec aperçu Metal,
optimisation thermique dans Generate.

Hors de cette piste (piste A) : Gerber, ODB++, assemblage de ses propres pièces, rendu, Make,
mises en plan, remplacement de PCBCraft par `viaform-pcb`. Hors de cette piste (piste C) :
agent, MCP du projet ouvert.

## 2. Règles et décisions

Règles du parent reprises, non rediscutées :
- Mac identique à Autodesk Fusion, iPad identique à Shapr3D (positions, tailles, noms,
  dialogues, comportement). Là où Shapr3D n'a pas la fonction, on suit sa grammaire (colonne
  d'outils, rangées d'options, cartes de paramètres), sans inventer un autre langage.
- Mac et iPad livrés ensemble, chaque lot sur les deux ; l'iPhone en version réduite quand
  l'écran le permet.
- Toute action est une commande du moteur avec schéma (entrée et sortie). Pas de logique
  métier en Swift quand elle peut vivre dans le cœur Rust.
- Le travail dans SolidCraft part en PR amont, dans le respect de `engines/solidcraft/AGENTS.md` :
  clean-room (aucun code GPL, LGPL ou AGPL lu, aucun code ni donnée d'un produit commercial),
  pas de `unwrap`/`panic` hors tests, schémas d'entrée et sortie, test de régression dans le
  fichier de test existant de la zone, chaînes dans `assets/locales/pending/`, changement de
  format en un seul fichier dans `crates/doc/src/format/pending/`, `cargo xtask ci` avant
  chaque commit, PR en brouillon pour réserver le sujet. Le sous-module n'avance que par
  `scripts/engine-sync.sh`. Aucun code GPL de ViaForm n'est recopié dans une PR SolidCraft
  (MIT OR Apache-2.0) : le code amont est écrit pour l'amont.
- Pas de git worktree. Pas de tiret cadratin dans le code, les docs et les commits.

### Décisions à confirmer

Chaque ligne a un défaut recommandé ; la piste avance sur ce défaut tant que Quentin ne dit
pas autre chose.

| # | Question | Défaut recommandé | Pourquoi |
|---|---|---|---|
| B-D1 | Q3 du parent : où vit la FEA ? | **Nouveau crate `fea/`** (`viaform-fea`), extrait de `generative/src/solid` (grille, `fem`, `mg`, `dynamics`, `thermal`, `voxelize`, `stress*`, `sim_loads`, `maps`) sans réécriture ; `generative/` en dépend pour l'optimisation. Pas dans `phys/`. | `phys/` est de la dynamique multicorps rigide (Featherstone, contact convexe, `phys/src/lib.rs:1-9`) sur nalgebra et parry : aucun élément fini, aucune grille. Tout le solveur FEA existe déjà dans `generative/` et sert deux usages (optimisation, essai de résistance) ; l'analyse sur pièce utilisateur en devient un troisième, et le binaire `viaform-fea` (`generative/src/bin/fea.rs`) dit déjà que c'est un produit à part. Un crate dédié porte aussi le code GPU sans alourdir `generative/`. |
| B-D2 | Licence de `fea/` | **MIT OR Apache-2.0**, comme `phys/`, `kin/`, `pcb/` (règle E-20 des moteurs propres de ViaForm). Le code déplacé depuis `generative/` (GPL-3.0-or-later par l'espace de travail) est relicencié par son auteur. | Aligne les moteurs ; laisse la porte ouverte à une PR amont. Alternative : garder GPL-3.0-or-later, sans conséquence technique. |
| B-D3 | Chemin GPU de l'aperçu | **wgpu dans `fea/`, backend Metal sur Mac et iPad**, f32 sur GPU ; le résultat de référence reste le solveur CPU f64 reproductible au bit près. Pas de shader de calcul écrit en Swift. | Règle "pas de logique en Swift" ; même code Mac et iPad ; plan déjà fixé dans `docs/research/sota-simulation.md` (GMG-PCG sans matrice, f32 sur GPU, raffinement f64 sur CPU, gather sans atomiques) ; les GPU Apple n'ont pas de f64. |
| B-D4 | Discrétisation FEA v1 | **Voxels hexaédriques existants**, avec contrôle de convergence (deux tailles de voxel, écart affiché) ; maillage tétraédrique conforme plus tard. | Déterministe, rapide, multigrille déjà validée, se prête au GPU. Limite connue : parois minces et congés fins ; le contrôle de convergence le dit au lieu de le cacher. |
| B-D5 | Sens 3D vers carte | **Lot de changements proposé, accepté ou refusé ligne par ligne** (à la manière d'IDX), jamais appliqué en silence. Même règle dans le sens carte vers 3D quand un changement touche une pièce déjà liée. | Les deux côtés restent maîtres de leurs données ; une modification de boîtier ne déplace jamais une empreinte sans accord. |
| B-D6 | Hauteur des composants pour le DRC 3D | **Modèle STEP de la bibliothèque** (KiCad `.3dshapes`, `library/src/kicad.rs:124-127`) quand il existe, sinon hauteur saisie sur la pièce, sinon 3 mm nominal signalé en avertissement "hauteur supposée". | Aujourd'hui toute pièce fait 3 mm (`pcb/src/engine.rs:948-989`), ce qui rend une collision 3D trompeuse. |
| B-D7 | Gestes Apple Pencil Pro par défaut | **Squeeze** : palette contextuelle sous la pointe (outils de l'atelier, derniers utilisés), sauf si le réglage système `preferredSqueezeAction` dit autre chose. **Barrel roll** : fait tourner la valeur d'angle de l'outil actif (angle d'une ligne en cours, rotation du gizmo, angle d'un motif circulaire, direction de dépouille). **Survol** : aperçu du point, de l'accroche et de la ligne d'inférence avant le contact. Double tap : réglage système. | Shapr3D n'a ni squeeze ni barrel roll (`cad.md` ligne 57, forum Shapr3D) : c'est l'écart que ViaForm prend, dans la grammaire Shapr3D. |
| B-D8 | Tôlerie et configurations sur iPad (Shapr3D n'a pas d'atelier documenté pour l'une ni l'autre dans `shapr3d-ipad.md`) | **Livrées sur iPad** dans la grammaire Shapr3D : outils dans la colonne, options en rangées, table des configurations en feuille plein écran. | Règle "Mac et iPad à égalité". |
| B-D9 | PR amont non fusionnée au moment où l'app en a besoin | **Développement local contre la branche de la PR, sous-module avancé seulement après fusion** ; côté Swift, chaque fonction qui dépend d'une PR garde un repli (sélection par point, formulaire générique) tant que la PR n'est pas dans le sous-module. | Respecte `AGENTS.md` (sous-module par `engine-sync.sh`) sans bloquer la piste. |

## 3. Lots

Dix lots. B1 vient en premier : B7 et B8 en dépendent (références par nom), et la piste C le
consomme. B2 à B6 sont indépendants entre eux et de B1. B7 dépend de B1 et de A1.2 (lien sur
`link.geometry`). B9 dépend de l'extraction faite au début de B8. B10 vient en dernier.

### Travail amont SolidCraft (PR)

Liste unique, pour réserver les sujets tôt (une PR par sujet, brouillon d'abord) :

| PR | Contenu | Lot |
|---|---|---|
| U1 | `select.set` accepte `name` pour une face ou une arête (résolu par `name_lookup::locate_one`) et renvoie le nom et son exactitude pour chaque élément ; schémas typés de `select.set` et `select.clear` | B1 |
| U2 | `sketch.auto_constrain` et `sketch.auto_constrain_from_datum` : schémas typés et option `preview: true` qui renvoie les contraintes et cotes proposées sans les appliquer ; `apply` d'un sous-ensemble choisi | B2 |
| U3 | `sketch.inspect` : par point et par courbe, degrés de liberté restants et directions libres (noyau de la jacobienne du solveur) | B2 |
| U4 | Schémas typés de `sheet.path_flange`, `sheet.flat_pattern`, `sheet.export_dxf`, `sheet.export_bend_table` | B3 |
| U5 | Schémas typés de `config.configure`, `config.column`, `config.row`, `config.rule` ; choix de la configuration d'un composant inséré depuis un autre design (absent à ce jour, à confirmer à la lecture de `component_*`) | B4 |
| U6 | Schéma typé de `inspect.interference`, sortie avec corps, volume et boîte de chaque recouvrement | B7 |

Toutes ces commandes figurent aujourd'hui dans `crates/engine/src/schema/unconverted.txt`.
En attendant U2, U4, U5, `core/src/commands.rs` leur donne un schéma de formulaire côté
ViaForm (le mécanisme existe déjà pour `solid.*`), pour qu'aucun dialogue ne tombe sur le
formulaire JSON.

### B1. Sélection Swift par noms persistants

**État.** Le moteur a des noms de faces et d'arêtes stables, mais ils vivent dans
`crates/doc`, pas dans `crates/kernel` comme le dit le parent :
- grammaire et valeurs : `crates/doc/src/persistent_name.rs:1-24` (`F2:top`, `F5:blend:<arête>`,
  `F3:inner:<face>`, suffixes `@F7.2`, `#[...]`, arête = faces séparées, `~k`) ;
- calcul : `crates/doc/src/naming.rs:280` (`face_names`), `:286` (`face_name_exact`, faux quand
  le nom vient de la géométrie et non de l'historique), `:1002` (`edge_names`) ;
- résolution : `crates/doc/src/name_lookup.rs:1-10` (un nom introuvable ou ambigu fait échouer
  la fonction avec `DocError::Reselect`, jamais de devinette), `:325` (`locate_face`), `:440`
  (`locate_one`) ;
- socle noyau : `crates/kernel/src/history.rs:1-16` (historique exact face par face, sur lequel
  les noms reposent).

Les fonctions enregistrent déjà les noms à leur création : `crates/engine/src/cmd/features.rs:730-800`
calcule `face_names` et `edge_names` à partir des points envoyés, et la reconstruction passe par
les noms. Le moteur est donc robuste ; c'est la couche Swift qui ne l'est pas :
- `apple/Shared/Engine/Picking.swift:6-8` : `Pick` = index de maillage, index de face ou d'arête,
  point ;
- `Picking.swift:36-41` et `apple/Shared/Model/DesignModel.swift:384-397` : après une
  reconstruction, la sélection et le survol sont retrouvés par le point cliqué (commit `3a6dff5`).
  Une modification amont qui déplace la face (une extrusion plus haute) perd la sélection ;
- `apple/Shared/Engine/Engine.swift:25-38` et `core/src/scene.rs:9-21` : le maillage de scène ne
  porte aucun nom ;
- `crates/engine/src/cmd/edit.rs:1276-1331` : `select.set` ne prend qu'un index ou un point ;
  appels Swift par point (`apple/Touch/TouchZones.swift:182`, `apple/Desk/NavigationModes.swift:42`).

**Travail.**
1. `core/src/scene.rs` : chaque `FlatMesh` reçoit `face_names` (par indice de face B-rep, via
   `solidcraft_engine::doc::naming::face_names`), `face_exact` et `edge_names`. Les arêtes de la
   scène omettent les coutures (`scene.rs:17-19`) : la correspondance avec l'ordre d'arêtes du
   maillage moteur passe par la clé de polyligne existante (`line_key`, `scene.rs:41-46`). Aucun
   besoin de PR pour lire les noms : `solidcraft_engine` réexporte `doc`.
2. Bridge : `sc_scene_face_names(scene, mesh)` et `sc_scene_edge_names(scene, mesh)` (JSON,
   libérés par `sc_string_free`), ajoutés dans `bridge/src/lib.rs` et l'en-tête.
3. Swift : `Pick` gagne `name: String?` et `exact: Bool`. `resolved(in:)` cherche d'abord le nom
   dans la nouvelle scène, puis le point en repli. Un nom non exact résolu par la géométrie est
   marqué ; un nom qui ne trouve rien vide l'élément de la sélection avec un message, comme le
   moteur le fait (`Reselect`).
4. Dialogues (`apple/Shared/Model/FeatureSession.swift`, `Shared/UI/FeatureDialogFields.swift`) :
   les listes de références affichent le nom lisible ("Face 3 de Extrusion 2"), et en mode Edit
   Feature lisent les `face_names` et `edge_names` enregistrés dans la fonction. Une référence
   que le moteur ne retrouve plus apparaît en rouge "À resélectionner", jamais supprimée.
5. U1 : `select.set` par nom ; jusqu'à sa fusion, Swift envoie le point recalculé depuis le nom
   (`naming::named_face_point` côté core).
6. Contrat pour la piste C et pour les cotes associatives de la piste A (A4) : un nom affiché,
   saisi ou enregistré est toujours le texte de `persistent_name` tel quel, sans format maison.

**Critère.** Sur HandKit et les samples : changer une cote amont (hauteur d'extrusion, rayon de
la paume) garde la sélection courante, le survol, les références des dialogues ouverts et toutes
les fonctions aval. Test automatique dans `SolidCraft --selftest`.

### B2. Contraintes automatiques et recherche de géométrie sous-contrainte

**État.**
- Au dessin (gap B-6) : fait pour la ligne seulement, en Swift
  (`apple/Shared/Model/SketchDrawing.swift:40-43`, `:313-330`) : milieu, point sur courbe,
  horizontal ou vertical par `infer`. Rien pour cercle, arc, rectangle, tangence ; ligne
  d'inférence dessinée (`SketchDrawing.swift:226-227`).
- AutoConstrain sur toute l'esquisse : `sketch.auto_constrain` existe
  (`crates/engine/src/cmd/sketch_constraints.rs:30-34` : infère puis cote jusqu'à contrainte
  complète) mais applique tout d'un coup, sans aperçu ; Swift n'a qu'une icône
  (`apple/Shared/Model/Tools.swift:256`).
- Recherche : le moteur dit, par point et par courbe, s'il est déterminé
  (`crates/engine/src/cmd/inspect.rs:270`, `point_determined`) et donne le DOF global
  (`inspect.rs:304-305`) ; Swift colore les entités (`Shared/Render/SketchCanvasLayers.swift:92`,
  `:148`). Pas de liste, pas de directions libres.

**Travail.**
1. Inférence au dessin pour toutes les formes, déplacée dans le moteur : la commande de dessin
   reçoit les accroches de chaque clic (`snaps`, déjà rendues par `sketch.snap`) et ajoute les
   contraintes correspondantes elle-même (PR amont, extension de U2). Le code Swift de
   `drawLine` se réduit à transmettre les accroches.
2. AutoConstrain (Mac : SKETCH > CONSTRAINTS > AutoConstrain de Fusion ; iPad : bouton dans la
   colonne Contraintes, grammaire Shapr3D) : aperçu en fantôme des contraintes et cotes
   proposées (U2, `preview: true`), liste à cocher, Tout accepter, Appliquer ; une seule étape
   d'annulation.
3. Recherche de géométrie sous-contrainte (Fusion "Find Under Constrained", octobre 2026) :
   palette qui liste les entités libres avec leur DOF restant, clic pour sélectionner et
   cadrer, flèches des directions libres sur le canevas (U3), bouton "AutoConstrain sur la
   sélection". Mac : entrée du menu de l'esquisse et de la Sketch Palette. iPad : ligne de
   l'état "Sous-contrainte" sous le titre, qui ouvre la même liste.

### B3. Tôlerie sur les commandes existantes

**État.** 13 commandes `sheet.*` (`crates/engine/src/cmd/sheet.rs:36-146`) : `flange`,
`path_flange`, `hem`, `fold`, `convert`, `perforate`, `unfold`, `refold`, `flat_pattern`,
`manage_rules`, `rules`, `export_dxf`, `export_bend_table`. Le ruban Mac les range déjà
(`apple/Desk/FusionChrome.swift:229-230`) mais elles ouvrent le formulaire générique
(`apple/Shared/UI/CommonViews.swift:86-88`) ; quatre n'ont pas de schéma typé (U4).

**Travail.**
1. Mac, identique à Fusion (`docs/research/cad-ui/fusion-desktop.md` section 2.7) : onglet
   SHEET METAL, règle active dans le navigateur ("Rule: Steel (mm)") et dialogue Sheet Metal
   Rules ; dialogue Flange avec Type, arêtes (Full Edge), Height, Angle, Height Datum, Bend
   Position (Inside, Outside, Adjacent, Tangent), Flip, Miter Corners, Override Rules, aperçu
   en direct ; Contour Flange sur `sheet.path_flange` (correspondance à confirmer d'après son
   schéma), Hem, Bend sur `sheet.fold`, Convert to Sheet Metal ; Unfold, Refold.
2. Flat Pattern : environnement contextuel avec sa barre, export DXF et table des plis, Finish
   Flat Pattern.
3. iPad (B-D8) : mêmes outils dans la colonne de Shapr3D, cartes de paramètres, choix d'arête
   au Pencil, mise à plat dans une vue dédiée.
4. Les DXF et tables de plis rejoignent le dossier Make de la piste A par le manifeste (contact
   avec A5, sans toucher à Make).

### B4. Configurations

**État.** Le moteur a la table complète : lignes de variantes, colonnes paramètre, suppression
de fonction, matière, apparence (`crates/doc/src/config.rs:1-3`), règles ordonnées
(`crates/doc/src/config_rules.rs`), commandes `config.configure`, `table`, `activate`,
`preview`, `row`, `column`, `rule`, `rules` (`crates/engine/src/cmd/config.rs:18-43`). Le ruban
Mac montre Configure et la table (`FusionChrome.swift:222`), sans écran dédié.

**Travail.**
1. Mac, identique à Fusion (panneau CONFIGURE, juillet et septembre 2026) : table des
   configurations en panneau bas, colonnes ajoutées par clic droit sur un paramètre, une
   fonction ou un corps, ligne active cochée, aperçu au survol d'une ligne (`config.preview`),
   règles dans un onglet de la table.
2. iPad (B-D8) : table en feuille plein écran, sélecteur de configuration dans la barre du
   titre.
3. Assemblage : un composant inséré depuis un autre design choisit sa configuration (U5).
4. Familles de pièces : export d'une ligne ou de toutes (STEP par ligne) par une commande core
   qui active, exporte et restaure en une transaction ; le dossier Make (piste A) peut l'appeler.

### B5. Analyse de surface

**État.** Le moteur sait tout : `inspect.zebra`, `inspect.draft`, `inspect.curvature_map`,
`inspect.analysis`, `inspect.continuity`, `inspect.curvature_comb`, `inspect.isocurve`
(`crates/engine/src/cmd/surface_analysis.rs:1-30`), état `SurfaceAnalysis` (Zebra, Draft,
Curvature, Environment, Access, `crates/engine/src/lib.rs:659-671`) porté par la scène
(`crates/engine/src/view.rs:789`). Le rendu de SolidCraft l'ombre dans
`assets/shaders/viewport.wgsl` (uniformes `ana`, `pull`, `ana_f` lignes 8-17 ; courbure par la
vitesse de rotation de la normale à travers le pixel, ligne 581). Côté ViaForm, la scène aplatie
n'a pas de champ d'analyse (`core/src/scene.rs:31-38`) et `apple/Shared/Render/Shaders.metal`
n'en a pas : la commande réussit et rien ne change à l'écran.

**Travail.**
1. `FlatScene` reçoit `analysis: [f32; 8]` et `analysis_colors: [f32; 36]`, empaquetés comme
   dans `crates/gpu/src/view.rs:1034-1036` et `:1162` ; bridge `sc_scene_analysis`.
2. `Shaders.metal` : zébra, dépouille (bandes positive, neutre, négative, hachures en mode
   vision des couleurs), carte de courbure, environnement, accessibilité. Méthode reprise du
   shader SolidCraft (MIT OR Apache-2.0, portage autorisé), écrite en Metal.
3. Continuité : les coutures de `inspect.continuity` (`ContinuitySeam`, `lib.rs:676-684`)
   dessinées sur les arêtes, couleur par verdict G0 à G3.
4. Mac : INSPECT > Zebra Analysis, Draft Analysis, Curvature Map Analysis, Curvature Comb,
   Isocurve, avec le dialogue de Fusion (direction, nombre de bandes, plage de courbure) et
   l'entrée dans le navigateur "Analysis". iPad : menu Display Modes de Shapr3D, section
   Surface Analysis (Zebra, Curvature Map, `shapr3d-ipad.md` ligne 216), plus Draft dans la
   même section.

**Hors lot.** Création de raccords G3 et surfaçage avancé (matrice 4.1, "moteur partiel") :
après cette piste.

### B6. Apple Pencil Pro : squeeze, barrel roll, survol

**État.** `apple/Shared/Render/Viewport.swift:635-643` pose un `UIHoverGestureRecognizer`
générique (survol = surbrillance, `:705`) et un geste de glisser réservé au Pencil ; aucun
`UIPencilInteraction`, aucune lecture de `rollAngle`, `zOffset`, `altitudeAngle`.

**Travail** (défauts B-D7) :
1. Squeeze : `UIPencilInteraction` (délégué squeeze, iOS 17.5 et plus) ouvre sous la pointe une
   palette ronde des outils de l'atelier, de l'outil précédent et de Répéter ; même contenu que
   la boussole du menu contextuel Mac (`apple/Desk/MarkingCompass.swift`), lu depuis une liste
   partagée dans `Shared/`. Respecte `UIPencilInteraction.preferredSqueezeAction`.
2. Barrel roll : pendant un dessin, une poignée de valeur ou un gizmo, `rollAngle` du toucher et
   de la pose de survol fait tourner l'angle de l'outil actif, avec crans de 15° par défaut et
   retour haptique (`UICanvasFeedbackGenerator`) à chaque cran et à chaque accroche.
3. Survol : `zOffset` sous le seuil système montre l'accroche, la ligne d'inférence et le
   fantôme du prochain point avant le contact ; survol d'une puce de valeur = infobulle.
4. Tout passe par les mêmes commandes que le doigt et la souris ; aucun geste n'a de commande
   à lui. Mac : sans Pencil, les équivalents existent déjà (menu contextuel, molette sur les
   champs de valeur) ; rien de neuf côté Mac dans ce lot.
5. Appareil sans Pencil Pro : rien ne change, aucun réglage visible.

### B7. Co-conception carte et boîtier (ECAD-MCAD)

**État.** Sens unique : `core/src/link.rs:1-4` envoie la carte en 3D (contour, cuivre, trous,
boîtes de pièces) en gardant placement et joints (`push`, `:130`), et pose la carte sur une face
(`mount`, `:352`). Le côté carte est le crate `pcb/` (décision A-D1) : `link.geometry` donne des
boîtes de pièces de 3 mm nominaux (`pcb/src/engine.rs:948-989`), le moteur a des zones
interdites (`keepout.add`, `:758`) et un DRC 2D (`pcb/src/checks.rs:228`). Le moteur 3D a
`inspect.interference` et `inspect.clearance`. La piste A recâble `link.rs` sur `link.geometry`
(A1.2) ; B7 part de ce recâblage.

**Travail.**
1. **Liens nommés.** `core/src/link` garde une table de liens enregistrée dans le projet : trou
   de fixation de la carte lié à une face de bossage du boîtier, contour lié à une face ou une
   esquisse du boîtier (avec décalage), connecteur lié à une découpe. Le côté 3D est cité par
   nom persistant (B1), le côté carte par identifiant `pcb`.
2. **Deux sens, par lots de changements** (B-D5) : `link.diff` calcule les écarts dans les deux
   sens depuis la dernière synchro (révisions déjà suivies par `linked_revision`), `link.apply`
   applique les lignes acceptées en une transaction de chaque côté. Panneau "Synchro carte et
   boîtier" : liste des changements (contour, trou déplacé, connecteur tourné, pièce ajoutée),
   aperçu fantôme dans la vue concernée, accepter ou refuser par ligne.
3. **Vrais corps 3D** (B-D6) : `push` insère le STEP de chaque empreinte quand la bibliothèque en
   a un (`file.insert_step`), sinon une boîte à la hauteur saisie, sinon la boîte nominale
   signalée.
4. **Limites du boîtier en règles DRC.** `core` calcule, par lancer de rayons sur les faces
   intérieures du boîtier au-dessus et au-dessous de la carte, des zones de hauteur maximale ;
   elles entrent dans `pcb/` comme règles (`HeightZone`, ajout coordonné avec la piste A,
   propriétaire du crate) avec les zones interdites issues des nervures et bossages. Le DRC de
   la carte contrôle la hauteur de chaque empreinte contre sa zone.
5. **Collision 3D dans le DRC.** Après chaque synchro, `core::link::drc_3d` lance
   `inspect.interference` et `inspect.clearance` entre les corps de la carte et ceux du boîtier
   (U6) et rend des constats au format DRC de `pcb/` ("Collision 3D : U3 et Boîtier, 0,8 mm"),
   affichés dans la même liste que le DRC 2D, cliquables dans les deux vues.
6. Mac : panneau à la manière de la synchro carte et 3D de Fusion Electronics (barre d'état
   "Push to 3D PCB", "Pull from 3D") ; iPad : même panneau dans la grammaire Shapr3D, carte et
   3D côte à côte sur grand écran.

**Critère.** Une carte dont un condensateur touche le couvercle sort en erreur DRC, avec la
pièce et la distance ; déplacer un bossage propose le déplacement du trou de fixation, qui
s'applique après accord.

### B8. FEA sur les pièces de l'utilisateur, avec aperçu GPU Metal

**État.** Le solveur existe et n'est pas branché sur la CAO :
- éléments hexaédriques sans matrice, gradient conjugué, multigrille
  (`generative/src/solid/fem.rs:1-3`, `mg.rs:1-8`) ; modes propres par itération de sous-espace
  (`dynamics.rs:1-5`, `eigen` ligne 119) ; conduction stationnaire, contrainte thermique
  (`thermal.rs:1-8`, `analyse` ligne 1408, `thermal_stress` ligne 1474) ;
- essai de résistance d'une pièce réelle voxélisée, cas automatiques par les alésages
  (`stress.rs:1-7`, `stress_test` ligne 578 ; `stress_auto.rs`) ;
- `core/src/stress.rs` le fait tourner sur un fil avec progression, annulation et champs sur les
  sommets ; le bridge l'expose (`bridge/src/stress.rs:25`, `vf_stress_start`), mais **aucun
  appel Swift** ;
- Simulate côté Mac ne sert que le bras articulé (`apple/Desk/ProjectWindow.swift:825`) ;
- aucun calcul GPU dans le dépôt (pas de `kernel` dans `Shaders.metal`, pas de wgpu dans les
  crates ViaForm).

**Travail.**
1. **Extraction** (B-D1, B-D2) : crate `fea/` avec le solveur et le binaire `viaform-fea` ;
   `generative/` en dépend ; `core/src/stress.rs` devient `core/src/fea.rs`. Aucune ligne de
   calcul ne change : les tests de `generative/` passent avant et après au bit près.
2. **Études** : statique (plusieurs cas de charge), modale (fréquences et formes, modes rigides
   signalés), thermique stationnaire et contrainte thermique. Une étude est un fichier
   `studies/<nom>.json` du projet : matière (bibliothèque physique du design), fixations,
   charges (force, pression, moment, gravité, palier), contacts liés entre pièces d'un
   assemblage, sources de chaleur, convection, températures imposées. Faces et arêtes citées
   **par nom persistant** (B1) : l'étude survit aux modifications amont ; une face perdue met
   l'étude en "À revoir", jamais en silence.
3. **Commandes** `fea.study.*`, `fea.load.*`, `fea.solve`, `fea.result.*` avec schéma, dans
   `core` (un module `bridge/src/fea.rs`, `vf_fea_call`), jobs sur `core::flow::Worker` avec
   progression et annulation.
4. **Aperçu interactif GPU** (B-D3) : grille grossière résolue en f32 sur Metal via wgpu pendant
   qu'on glisse une cote, une charge ou une fixation ; résolution fine f64 sur CPU au relâcher,
   seule valeur enregistrée et exportée. L'aperçu est étiqueté "Aperçu" avec l'écart à la
   dernière solution fine. Objectif mesuré, pas supposé : moins de 200 ms par mise à jour pour
   100 000 voxels sur M3 Pro et sur iPad Pro M4.
5. **Résultats** : von Mises, déplacement (déformée à l'échelle réglable), coefficient de
   sécurité, température, flux ; formes modales animées. Tracé sur la pièce par le renderer
   Metal (palette scalaire, même chemin que B5), sondes, min et max repérés, rapport HTML.
   Contrôle de convergence (B-D4) affiché à côté du résultat.
6. Mac, identique à Fusion (`fusion-desktop.md` section 2.11) : atelier SIMULATION, onglet
   SETUP (STUDY, MATERIALS, CONSTRAINTS, LOADS, CONTACTS, DISPLAY, SOLVE, RESULTS, INSPECT),
   navigateur "Simulation Model 1 > Study 1 - Static Stress > Study Materials, Load Case,
   Contacts, Mesh, Results". Le Simulate articulé du bras reste à côté, sous son nom.
7. iPad : Shapr3D n'a pas de simulation ; grammaire Shapr3D (colonne d'outils Étude, Fixation,
   Charge, Résoudre ; cartes de paramètres ; faces choisies au Pencil).

**Critère.** FEA statique de la paume HandKit : contraintes et déplacements, aperçu interactif
en glissant l'épaisseur, résultat fin identique au bit près entre deux exécutions, sur Mac et
sur iPad.

### B9. Optimisation thermique dans Generate

**État.** `generative/src/solid/thermal.rs` optimise la répartition de matière pour la conduction
(objectif compliance thermique ou masse sous température maximale, sources, convection,
températures imposées, `ThermalObjective` ligne 87, `optimize_with` ligne 1325, `generate`
ligne 1520) et le champ `Study::thermal` existe (`generative/src/solid/mod.rs:240-241`). Personne
ne l'appelle : `core/src/generative.rs:48` et `:470` passent toujours par `solid::generate`.

**Travail.**
1. `core/src/generative.rs` aiguille une étude avec bloc `thermal` vers le solveur thermique,
   avec progression (`thermal::generate_with` à ajouter, sur le modèle d'`optimize_with`) et
   annulation.
2. Generate (`apple/Shared/Generate/`) : objectif "Thermique" dans l'étude, sources de chaleur,
   convection (presets air calme, air forcé), base froide ; cartes de résultats avec température
   maximale, masse, compliance thermique ; carte de température sur la forme ; contrainte
   thermique en option.
3. Sources de chaleur issues de la carte liée (B7) : position des composants depuis le lien,
   puissance saisie par pièce. Optionnel dans ce lot, à faire si B7 est fusionné.

### B10. Clôture

1. `README.md` (fonctions, captures) et notes de B dans `IMPROVEMENTS.md` (la réécriture du
   fichier reste à la piste A, A6).
2. Captures Mac et iPad de chaque écran touché, dans `docs/`.
3. Mémo des PR amont fusionnées et en attente.

## 4. Architecture et données

```
Swift (Desk, Touch, Shared)
   |  C ABI
bridge/  sc_scene_* (+ noms, + analyse)   vf_fea_call -> core::fea
         vf_link_* (diff, apply, drc_3d)  sc_* -> SolidCraft (select.set par nom, sheet.*, config.*)
   |
core/    scene (noms, analyse), link (liens nommés, lots de changements, DRC 3D),
         fea (études, jobs), generative (aiguillage thermique), flow::Worker
fea/     solveur voxels (statique, modal, thermique), wgpu f32 pour l'aperçu
generative/  optimisation, dépend de fea/
pcb/     règles HeightZone (ajout coordonné avec la piste A)
```

Fichier `.viaform` après la piste B : `link.json` (table des liens nommés et dernière synchro),
`studies/*.json` (études FEA, références par nom). Un changement de format monte
`FORMAT_VERSION` (`core/src/project.rs:12`), un rédacteur à la fois, coordonné avec la piste A ;
un fichier plus récent reste refusé avec un message.

Jobs longs (AutoConstrain sur grosse esquisse, `link.diff` avec lancers de rayons, FEA fine,
optimisation thermique) : tous sur `core::flow::Worker`, avec progression, annulation par Cmd-.
et jamais sur le fil principal. L'aperçu GPU tourne sur sa propre file et abandonne une
résolution dépassée par un nouveau glisser.

## 5. Erreurs

- Commande en échec : document inchangé (erreurs atomiques du moteur), message dans
  l'`InlineError` du dialogue.
- Nom persistant introuvable : la sélection perd l'élément avec un message ; la fonction ou
  l'étude qui le cite passe en "À resélectionner", visible dans le panneau "À revoir".
- Nom non exact (géométrie seule) : accepté, signalé en ambre dans le dialogue.
- PR amont absente : repli documenté (B-D9), jamais une fonction à moitié branchée.
- Synchro carte et boîtier : un changement refusé reste dans la liste jusqu'à la synchro
  suivante ; un conflit (les deux côtés ont bougé) est montré avec les deux valeurs.
- FEA : maillage voxel vide ou pièce non fermée, étude sans fixation, mécanisme (modes rigides) :
  erreur claire avant le calcul. Aperçu GPU indisponible : calcul CPU seul, sans message
  bloquant.

## 6. Tests

- Rust : `cargo test --workspace --exclude viaform-node` vert à chaque commit. Nouveaux tests :
  `core` (noms dans la scène et correspondance des arêtes sans coutures, `link.diff` et
  `link.apply` dans les deux sens, `drc_3d` sur une carte qui touche, aiguillage thermique),
  `fea/` (tests de `generative/` déplacés, identiques au bit près ; poutre console et plaque
  trouée contre la solution analytique ; fréquences d'une poutre ; conduction 1D ; aperçu GPU
  dans une tolérance f32 de la solution CPU).
- SolidCraft : chaque PR passe `cargo xtask ci` ; tests dans les fichiers de test existants de
  la zone (`select.set` par nom, aperçu d'AutoConstrain, directions libres, schémas).
- Swift : `SolidCraft --selftest` étendu (sélection gardée après une modification amont, analyse
  zébra visible à l'écran, AutoConstrain accepté, bride créée et mise à plat, configuration
  activée, étude statique résolue) sur Mac et simulateur iPad. Gestes Pencil Pro vérifiés à la
  main sur un iPad réel (le simulateur ne les rend pas).
- Bout en bout : HandKit (modification amont, FEA de la paume, configuration de deux tailles)
  et le contrôleur de vol du drone dans son boîtier (synchro dans les deux sens, DRC 3D).

## 7. Critère de fin de piste

1. Une modification amont garde toutes les sélections, références de dialogues et fonctions
   aval sur les samples.
2. Une carte qui touche le boîtier sort en erreur DRC ; un bossage déplacé propose le
   déplacement du trou lié.
3. Une FEA statique d'une pièce HandKit donne contraintes et déplacements avec aperçu
   interactif ; modale et thermique tournent sur la même pièce.
4. Tôlerie, configurations, analyse de surface, AutoConstrain et recherche sous-contrainte
   utilisables sans formulaire JSON ; optimisation thermique lancée depuis Generate.
5. Le tout sur Mac et sur iPad, vérifié à la main par Quentin ; Pencil Pro sur iPad réel.

## 8. Risques

- **Délai des PR amont.** Six PR dans un projet tiers avec revue et règle "la plus petite PR
  gagne". Les réserver dès le début (brouillons), garder les replis (B-D9).
- **Correspondance des arêtes.** Les arêtes de la scène omettent les coutures : une erreur de
  correspondance éclaire la mauvaise arête. Test dédié sur des pièces à coutures (cylindres,
  congés).
- **Précision voxel.** Les parois minces de HandKit (2 mm) demandent un voxel fin ; la
  convergence peut coûter cher sur iPad. Contrôle affiché, voxel réglable, calcul fin long en
  tâche de fond.
- **wgpu sur iPad.** Mémoire et limites de tampons plus basses que sur Mac : taille de grille
  d'aperçu adaptée à l'appareil, mesurée au démarrage.
- **Couplage avec la piste A.** B7 dépend de A1.2 (`link.geometry`) et ajoute une règle dans
  `pcb/` : ordre fixé, ajout d'un seul type et d'un contrôle, revue par la session A.
- **Points de contact.** Fichiers partagés avec A et C : `bridge/src/lib.rs`, en-tête du bridge,
  `bridge/Cargo.toml`, `Cargo.toml` racine (membre `fea`), `apple/project.yml`,
  `Desk/ProjectWindow.swift`, `core/src/project.rs` (format). Ajouts d'une ligne, un rédacteur à
  la fois, commit immédiat. `core/src/link` et `core/src/scene.rs` appartiennent à B pendant la
  piste ; la piste A y fait A1.2 d'abord, B enchaîne.
