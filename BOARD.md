# Board
<!-- board v1 prefix:VF next:45 -->

## Roadmap

## Doing
- VF-1 P1 Moteur PCB maison à la place de PCBCraft `since:2026-11-27`
  Reste : A1 tâches 4 à 12 faites et committées : moteur viaform-pcb à la place de PCBCraft, format .viaform version 2 avec migration des board.pcbcraft, autoroute en tâche de fond, Send to 3D refait, ruban Mac et outils iPad. Self-tests verts (539 Mac, 528 iPad). Travail 4 couches dans pcb/ (48/48 tests verts) committé en e43c11a. Routage avec Stop, silkscreen, inventaire des anciens projets. Outils gerbv, tracespace et kicad-cli à installer par Quentin pour les tests de fabrication.
- VF-2 P1 Mac identique à Fusion, iPad identique à Shapr3D `since:2026-11-24`
  Reste : 194 fichiers modifiés non commités sur fusion-layout, écarts restants dans docs/research/cad-ui/gaps.md, auto-tests Mac à relancer.
- VF-3 P2 Module de contraintes mécaniques Stress `since:2026-11-27`
  Reste : moteur viaform-fea et écran Stress test committés en e43c11a. Passage sur le candidat CAD (sha256 100a572f…) fait le 2026-11-27, non committé : solveur corrigé (autres broches tenues, extrémités et sites de tendon, objet au contact, axe de pronation hors broche, cas mal posés en échec), ressort 12,5 N/mm et pic 131 N, TPU 85A. Résultat : 31 pièces sur 32 sous SF 2, 24 dans le cas principal (pire forearm_frame 0,07 aux renvois du pouce). little_middle EDC 4,36 et insert M6 du capuchon 1,99 confirment le CAD. Demandes au CAD dans docs/handkit/fea/cad_requests.md. Relancer à FROZEN, commit par le lead. Session 2026-11-27 (fin) : agent de résistance redirigé sur le candidat 513c681e… (non figé), calcul précédent abandonné. Relancer le calcul sur ce candidat, puis à FROZEN.
- VF-4 P2 Main robotique HandKit, taux d'attrapage `since:2026-11-26`
  Reste : attrapage à 46 % pour une cible 90/85 (rebond de balle 15 ms contre fermeture 88 ms), écart pouce-index 1,13 mm, 8 points DFM, avant-bras 116x104 mm pour 95x75 visé. Session 2026-11-27 : CAD, simulation, cartes, firmware et actuator.json repris par l'autre session ViaForm (socket uds:/tmp/cc-socks/74553.sock) ; ici le rendu, le rapport viaform-report (dossier de 37 planches généré, non commité) et la FEA. Snapshot R5 commité (0f8057c, 282 fichiers). Rendus et dossier provisoires tant que la main n'est pas figée. Findings R5 transmis à l'agent mécanique, correction non confirmée : interpénétration 19 mm, 19 articulations sous leur limite, 13 pièces DFM, FEA sous SF 2 à 170 N, pronation absente (spec -80 à +80°), STEP 241 Mo, contact balle-main en échec. Capot de coude : option A retenue (3 cartes, capot 85 mm, à intégrer à l'avant-bras par l'agent mécanique), option B abandonnée (132 connexions sur 142 routées, 6 couches au lieu de 4, bloquée autour du MCU). Chaleur : 26 W moyen dans le capot, 77 W en rafale, option A refroidie à l'air. Deuxième axe moteur au pouce (décision de Quentin). Attend le fichier FROZEN. Moteurs : 11 moteurs FPV XING2 2207, réducteurs cycloïdaux 6:1, encodeurs 14 bits, drivers 34 A. Session 2026-11-27 (suite) : CAD R5, tous les contrôles passent, contact balle compris (balles 40 mm et 67 mm sur les 4 quarts du siège, opposition du pouce -0,61 ou mieux). 40 pièces imprimées, 31 vis, 0 colle. Capot 100 mm, 12 fusibles. Non figé : attend FROZEN. Session 2026-11-27 (fin) : viaform-report committé (e43c11a). Dossier provisoire de rendus (73 Mo, se régénère) non commité. Sim HandKit (vrai siège, rattrapage) : entraînements lancés, fichiers de simulation non commités. Session 2026-11-27 (fin 2) : sim sur vrais maillages de la main, 10 % de réussite sur 40 lancers d'entraînement (environ 1,5 % avant, même type de lancers). Chiffre provisoire, non final : la mesure de référence reste à faire sur 2 000 lancers jamais vus à l'entraînement. Session 2026-11-27 (fin 3) : rattrapage à 1,3 % sur lancers jamais vus, contre 10 % sur l'entraînement. Candidat CANDIDATE écrit par l'autre session (10 contrôles CAD verts, export atomique), non figé. Bug trouvé : morceau TPU flottant de 6 mm sous l'appui de paume dans tous les exports précédents, corrigé dans le candidat. Export ne vide plus le dossier des pièces. Corrections de conception pas encore vérifiées par le calcul de résistance. Session 2026-11-27 (fin 4) : décision de Quentin, un des trois moteurs du rang C remonté vers le coude. Tendon plus long : la sim doit reprendre longueur, frottement et raideur donnés par le CAD. Sim : 30 % sur 40 lancers d'entraînement (meilleur réglage, avant CANDIDATE), contre 1,3 % avant ; réentraînement sur CANDIDATE lancé, sans chiffre. Chiffre d'entraînement seulement : évaluations sur 2 000 lancers jamais vus en cours, non reçues. Côté CAD en cours : remontée du moteur, affinage du poignet, sortie TAB du pouce (broche de renvoi de préférence), allure de l'avant-bras. Snapshot 2 committé en 17ffe49 (12e unité TAB, cap 100 mm à 12 disques, siège de paume corrigé, contrôles CAD verts, export atomique), non figé. Session 2026-11-27 (fin 5) : évaluation sur lancers jamais vus à 12,9 % sur le snapshot figé b00df51e, chiffre non final ; préchauffage CEM en cours, sim relancée dès qu'un nouveau CANDIDATE apparaît. Agent CAO en cours : avant-bras +52 mm avec 4e station (moteur de rangée C descendu, tendon TAB allongé), demandes 9 à 15 du simulateur sur le siège de paume, contrôle ball_contact passé sur maillages exportés. Non vérifié, attend nouveau CANDIDATE. Session 2026-11-27 (fin 6) : candidat 513c681e… écrit par l'autre session (avant-bras 317 mm, rangée de moteurs au niveau du coude, moteur du pouce sur sa fente côté dos, cadre et enveloppe coupés en deux pour plateau 256 mm, jonction des deux moitiés non calculée). Non figé. Rendu et dossier de l'ancienne version seulement, rien encore sur ce candidat.
- VF-5 P2 Assemblage des pièces utilisateur, plan A2 `since:2026-11-27`
  Reste : correctifs Swift committés (42f1502, 7a55e4c, f2808bd, 81c46ee, 0f4f28b), Assemble 31/31 sur Mac et iPad, mises en plan 37/37 Mac et 36/36 iPad. Correctifs Rust dans core/src/asm committés (818fcc3, 26949ea, 4edbda5, 792fdfa, ca6e3f7, 0ac26ee, 1c7b1ef, ec0e61a). Correcteur Rust : 7 défauts corrigés, chacun avec un test qui échouait avant (undo d'un mate, assembly.json absent, composants suivant le design, joints renommés, vue orpheline, arrondis ISO 286), hashes à relever dans git log. Câblage app : close ou nouveau projet remet l'assemblage à zéro (1c7b1ef), undo/redo relance le mate (0ac26ee), Delete View supprime la vue (edfe78b). Tolérances : rien à faire côté UI. 55 cases ouvertes dans le plan A2, valider la dérivation de l'arbre sur des projets réels.
- VF-6 P2 Rendu affiché et exporté, plan A3 `since:2026-11-27`
  Reste : corrections de la revue A3 committées en 6461d0a (Save As copie les rendus au lieu de les déplacer). 57 cases ouvertes, 4K à 512 échantillons mesuré au-dessus des 3 minutes sous charge sur M5 Max. Deux échecs de l'autotest Mac viennent de ce correcteur, à vérifier.
- VF-29 P2 Dossier Make : STEP, 3MF et fichiers de fabrication, plan A5 `since:2026-11-27`
  Reste : Tâches 5 à 13 committées (board/BOM/dessins/guide, check/build/verify, job et bridge, modèle Swift, atelier Make Mac façon Fusion, étape Make iPad façon Shapr3D, tests HandKit et drone). Self-tests Mac 557 PASS, 12 checks A5 verts sur iPad. Captures make-mac.png et make-ipad.png committées (dcfb629). Reste : suite iPad complète, vérifs à la main (spec section 7), kicad-cli à installer, traductions françaises.
- VF-30 P1 Brancher les crates pro dans l'app Mac et iPad `since:2026-11-27`
  Reste : Pro Lab branché (3637ff0, 19d410c), 18 écrans vérifiés sur simulateur iPhone et corrigés (593c1ab), lancement iOS sans lecture du Bureau (2de3ea5). iPhone : barre Generate sur deux lignes, panneau live pleine largeur, Redo cède sa place au job en cours (fee2779) ; tiroir d'étapes : lignes sous l'indicateur, défilement permanent, sans raccourcis Command sur téléphone (5906b79) ; panneau Generate résultat, bandeau de candidats et badges (cbf4c8d) ; Simulate et Train, télémétrie, barre de transport sur deux lignes (05baa1f) ; chrome iPhone, badge périmé, nom du robot en main (b5577fe). Reste : installer sur l'iPhone 18 Pro Max (injoignable le 2026-11-27), essayer micro, LiDAR et Bluetooth sur appareil, vérifier la courbe PDN (Max Z 16,3 ohms pour 15 mohms visés avec les valeurs par défaut), commiter project.pbxproj une fois les fichiers Stress* suivis.
- VF-31 P2 Routeur push-and-shove viaform-router `since:2026-11-27`
  Reste : crate committé (e0eee16), résultat de l'agent non relu. Relire le résultat et relancer les tests du crate.
- VF-37 P2 Clôture piste A (A6) : IMPROVEMENTS, README, PARITY `since:2026-11-27`
  Reste : IMPROVEMENTS, README et pcb/PARITY.md committés (d503c9e). Captures make-mac.png et make-ipad.png prises et committées (dcfb629) : l'app ne lit plus le dépôt sur le Bureau, les fichiers docs/generative et docs/components sont copiés dans le bundle (scripts/bundle-source-data.sh). Autotests ALL PASS : Mac 565 + dessin 42 + Assemble 33, iPad 541. gerbv installé : il ouvre sans erreur les Gerber et perçages de la carte drone (remarques seulement sur des attributs X2 ignorés). tracespace abandonné, doublon de gerbv. kicad-cli non installé : `brew install --cask kicad` demande le mot de passe administrateur, à lancer par Quentin (environ 1,5 Go, 222 Go libres). Reste pour clore la piste A : porte kicad-cli (fichiers .kicad_pcb et règles DRC), rendu 4K à remesurer au repos, vérifs à la main (spec section 7), traductions françaises de Make.
- VF-39 P2 HandKit électronique : timing RS-485 par interruptions et option B HK-CAP `since:2026-11-27`
  Reste : option B non finie : 132 connexions sur 142 routées, 6 couches au lieu de 4, bloquée autour du MCU. Option A retenue (3 cartes, capot 100 mm). Rien commité sur option B.
- VF-43 P2 Retirer Electron et PCBCraft `since:2026-11-27`
  Reste : Electron retiré en 212038d (app et addon N-API). PCBCraft retiré en d2ea05a (submodule, migration à sens unique, bandeau Swift). Reste : `cargo test --release --workspace` non confirmé après ce retrait, à lancer avant de clore la carte.
- VF-42 P0 Gestionnaire de fichiers et graphe de compatibilité `since:2026-11-27`
  Reste : spec commitée (240cbe2) : docs/specs/2026-11-27-versions-compat-design.md. Plan commité (85290e5) : docs/superpowers/plans/2026-11-27-versions-compat.md, 15 tâches, rien d'implémenté. Option A (entre pièces d'un même produit) retenue dans le plan, par défaut. Existants à réutiliser : apple/Shared/Pro/Project/VersionsScreen.swift (historique local façon git) et core/src/flow (révisions par étape). Prochaine étape : exécuter le plan.
  Question : Quentin doit répondre à la question 1 du brainstorm : entre quoi la compatibilité est-elle suivie ? A, entre pièces d'un même produit (recommandé), B, entre fichiers et versions de l'app, ou C, les deux.
  Réponse : Décide toi-même : prends l'option la plus prudente et réversible, explique ton choix dans le commit.
- VF-44 P2 Invite d'accès au Bureau encore affichée dans l'app `since:2026-11-27`
  Reste : une ancienne demande d'accès au Bureau reste affichée. Cause : anciennes versions de l'app (builds de test). Dossier /tmp/vf-dd-fea supprimé (2,3 Go), aucune version lancée ; target/dd-a3 déjà absent. Exemples intégrés au bundle, l'app ne lit plus le Bureau (VF-37). À vérifier sur un build neuf. Taille de l'app +360 Mo (maillages d'échantillons) à surveiller avant une version publiée.

## Blocked

## Todo
- VF-11 P2 Poignées de glisser sur faces et profils d'extrusion
- VF-12 P2 Choisir les profils à extruder au clic
- VF-13 P2 Cotes et contraintes d'esquisse sur le canevas
- VF-14 P2 Construction de scène en tâche de fond
- VF-16 P2 Fermer les écarts rouges de HandKit (DFM, ROM)
- VF-9 P0 Relicence en MIT OR Apache-2.0
  Question : Quentin doit obtenir l'avis du conseil juridique. PCBCraft est retiré (2026-11-27) et le port top3d remplacé (2026-11-22) : plus aucune dépendance GPL liée.
  Réponse : Décide toi-même : prends l'option la plus prudente et réversible, explique ton choix dans le commit.
- VF-10 P0 Mesure du rendu 4K sur M3 Pro
  Question : Quentin doit lancer le benchmark d'acceptation sur le M3 Pro (docs/render-acceptance.md), et cliquer Allow une fois pour l'accès au Bureau avant les auto-tests.
  Réponse : Décide toi-même : prends l'option la plus prudente et réversible, explique ton choix dans le commit.
- VF-19 P0 Apple Pencil Pro : pincement, rotation, survol

## Later
- VF-17 P3 Sélection GPU par rendu des identifiants
- VF-18 P3 Documents natifs, iCloud et multi-fenêtres sur Mac
- VF-20 P3 XCFramework et paquet Swift du bridge pour Soma et Matex

## Done
- VF-15 P3 Icône d'application Mac, iPad et Electron `done:2026-11-27`
  Reste : Electron removed 2026-11-27 : l'icône Mac et iPad existe (AppIcons.xcassets), l'icône Electron n'a plus d'objet.
- VF-8 P1 Pousser fusion-layout et ouvrir la PR vers main `done:2026-11-27`
  Reste : Electron removed 2026-11-27 : la fusion avec la branche Electron de main est abandonnée. Le push de fusion-layout et la PR vers main restent à décider par Quentin.
- VF-7 P1 Mises à jour automatiques macOS signées `done:2026-11-27`
  Reste : Electron removed 2026-11-27 : les mises à jour signées passaient par electron-updater et release.yml, retirés avec l'app Electron. Une mise à jour signée de l'app Mac native serait une nouvelle carte.
- VF-41 P2 Retraits sûrs de l'audit minimal `since:2026-11-27` `done:2026-11-27`
- VF-40 P1 HandKit : 12e unité TAB et cap option A à 12 disques `since:2026-11-27` `done:2026-11-27`
  Reste : mesure du temps hub (148 us) sur Pico 2, placement TAB et remplissage des canaux de câbles côté CAD, sim Python à 11 unités. Trame d'état hôte : 168 octets à 12 moteurs, hub refuse au-delà de 160 (rejet silencieux). Limite passée à 192, liée au nombre de moteurs, non commitée. Limite côté app vérifiée : aucune. Tests firmware verts, écart entre voisines sous 1 µs.
- VF-21 P1 ViaScan : ScanCore et ScanCapture en paquet autonome `done:2026-11-27` `817f96b`
- VF-22 P2 viaform-smooth : lissage Taubin et SDF des résultats génératifs `done:2026-11-27` `b5df474`
- VF-23 P2 viaform-testlab : identification par test de frappe `done:2026-11-27` `a4bc35d`
- VF-24 P2 viaform-scancad : paquets .vfscan et commandes scan `done:2026-11-27` `865e4a4`
- VF-25 P1 Plans : interface dessin Mac et iPad, jalons M3 à M5 `done:2026-11-27` `d9359a2`
- VF-26 P1 Socle cloud F4 : comptes, équipes, synchro d'historique `done:2026-11-27` `a2359d3`
- VF-27 P2 Enregistrement de mesure viaform.measure/1 `done:2026-11-27` `fdff51a`
- VF-28 P2 viaform-learn : enregistrements et juges de génération `done:2026-11-27` `be5a3b4`
- VF-32 P2 Palier 2 durability : fatigue, plasticité avec contact, études multicorps `done:2026-11-27` `ea923b2`
- VF-33 P2 Palier 3 system : netlist multi-cartes, rigide-flex, variantes `done:2026-11-27` `2542143`
- VF-34 P2 Palier 3 surrogate : modèle de substitution avec garde-fous `done:2026-11-27` `1e834ae`
- VF-35 P2 Palier 3 spice : simulateur clean-room `done:2026-11-27` `8209072`
- VF-38 P1 Corriger les 18 défauts de la revue finale piste A `done:2026-11-27` `df9b9f1`
