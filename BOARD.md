# Board
<!-- board v1 prefix:VF next:52 -->

## Roadmap

## Doing
- VF-1 P1 Moteur PCB maison à la place de PCBCraft `since:2026-11-27`
  Reste : A1 tâches 4 à 12 faites et committées : moteur viaform-pcb à la place de PCBCraft, format .viaform version 2 avec migration des board.pcbcraft, autoroute en tâche de fond, Send to 3D refait, ruban Mac et outils iPad. Self-tests verts (539 Mac, 528 iPad). Travail 4 couches dans pcb/ (48/48 tests verts) committé en e43c11a. Routage avec Stop, silkscreen, inventaire des anciens projets. Outils gerbv, tracespace et kicad-cli à installer par Quentin pour les tests de fabrication.
- VF-2 P1 Mac identique à Fusion, iPad identique à Shapr3D `since:2026-11-24`
  Reste : 194 fichiers modifiés non commités sur fusion-layout, écarts restants dans docs/research/cad-ui/gaps.md, auto-tests Mac à relancer.
- VF-3 P2 Module de contraintes mécaniques Stress `since:2026-11-27`
  Reste : moteur viaform-fea et écran Stress test committés en e43c11a. Passage sur le candidat CAD 513c681e… fait le 2026-11-28, committé en d8b4a89 (l'ancien calcul sur 100a572f est abandonné) : solveur corrigé de façon générique (autres broches tenues, trous de vis, extrémités et sites de tendon, objet au contact, broches qui ne traversent pas la pièce ignorées, coussinets sans broche, cas mal posés en échec), ressort 12,5 N/mm et pic 131 N, TPU 85A, jonction du cadre coupé calculée comme pièce à part (joint_forearm_frame_on_forearm_frame_elbow). Résultat : 43 pièces sur 44 sous SF 2, 27 dans le cas principal (pire forearm_frame et jonction 0,09 au renvoi fdp_middle, vis sans tête de la jonction 0,43 et 0,61). little_middle EDC 4,37 confirme le CAD, insert M6 du capuchon 1,43 et vis M6 1,85 (attendu 2,0). Demandes au CAD dans docs/handkit/fea/cad_requests.md. Relancer à FROZEN, commit par le lead. Session 2026-11-28 (passe CAD séparée) : sur le candidat e689dfa2, le calcul applique l'effort des tendons sur un seul nœud, dans le vide. Essai à part au vrai point de contact : métacarpe du pouce 0,26 à 1,58, carpe 0,50 à 1,24. Corriger ce calcul avant de trancher les pièces.
- VF-4 P2 Main robotique HandKit, taux d'attrapage `since:2026-11-26`
  Bloqué : restaurer ou committer les suppressions docs/handkit/fea/r5/* ?
  Bloqué : coude motorisé ? Il remplacerait l'option A (12 moteurs), décision de Quentin.
  Bloqué : 9e114b75 devient-il le candidat CAD ? Décision de Quentin, le plus récent export n'est pas désigné.
  Reste : étude coude (sessions 2026-11-28 et 2026-11-29) : coude motorisé sans gain (5 à 40 N·m, 180 à 720 °/s), 33,40 % au mieux contre 33,65 % pour le témoin réentraîné sans coude, non recommandé. Référence 32,05 % (2000 lancers, d420e8f4). Les 63 % de rebonds attribués au coude fixe étaient une mauvaise lecture : ils viennent de l'erreur de prédiction de trajectoire. Avec une perception parfaite, coude fixe : 43,75 % contre 29,75 % (400 lancers, résultat bruité). Snapshot CAD 8b44301f committé en 715ceda (avant-bras, jonctions, peaux plus fines). Rendus de docs/handkit/render/ visent encore d420e8f4 : à refaire sur 8b44301f. Rendu 8b44301f : défauts visibles à relever avant gel. Étude perception (bruit caméra, latence, gel du plan à 60 ms) lancée, résultat non relu. Levier suivant : la perception, bruit caméra d'abord. Étude dans docs/handkit/review/elbow-study.md. Avant-bras refait : CANDIDATE dc53ed5a committé en 57254c1 (13 stations, ventre 100 x 85 à s170-200, coude lèvre 84, fils dans la peau). Restent : capot de coude conique non tenté, marche au bout du manchon, goupilles du bâti visibles. Perception relancée sur dc53ed5a. Perception finie : estimateur BallFit (ajustement balistique traînée + Magnus) 41,30 % contre 32,40 % EKF sur dc53ed5a, committé, BallFit et rolling freeze par défaut depuis 6bfe091 (HK5_EST=ekf garde l'ancien EKF). Recalage sim sur dc53ed5a : longueurs de tendon tirées de la CAD, 52 paires à moins de 1,5 mm, référence 32,40 %. Stéréo 2 x OV9281 250 Hz : 47,85 % mais demande de resserrer la latence 20 à 60 ms du SPEC 4T. Étude docs/handkit/review/perception-study.md. FEA : modèle de charge corrigé (câble sur la vraie surface, goupilles sur alésages, plus de repli sur un nœud, 29982f2, f69defe). Sur dc53ed5a : 41 entrées sur 44 sous SF 2, 26 en cas principal. Cause n°1 : 60 des 125 virages de câble sur arêtes vives. Liste des changements CAD dans docs/handkit/fea/cad_requests.md, en cours d'application. Résultats FEA committés en c5c3284. Reste : arrondir les arêtes de virage en CAD (3 mm ou plus), puis relancer la FEA sur le nouvel avant-bras. CAD 7e0462dd (0d7dbb0, b824300) : demandes FEA appliquées en partie, toujours 41 entrées sur 44 sous SF 2 (26 en cas principal). Plus faibles : paume 0,03 (axe little_abd, la FEA ignore carried_by), jonction du cadre 0,13, forearm_frame 0,14. Fait en f85b1cc : joints carried_by chargent l'alésage de leur goupille, têtes de vis exigent une assise en anneau (paume 0,03 à revérifier). Cache mesh CAD : fichier temporaire par process (53269dd). FEA cubes raffinés : règles committées (42c3bee, 851eb08, 463a199, 4836699, 932dc9d). Restent : inserts ou autre spigot pour les vis du coude, anneaux M3 du capot à revérifier, cas de paroi instables au voxel 0,77, epl pp_out dans le vide, DFM non relancé. Estimateur : BallFit + gel glissant par défaut dans hk5 (6bfe091), HK5_EST=ekf pour l'ancien. Held-out 2000 sur 7e0462dd, tca9 : 40,15 % (IC 38,0 à 42,3) contre EKF 30,80 %. 7e0462dd perd 1,15 point contre dc53ed5a (significatif, CAD). Réentraînement BallFit tbf7 : +1,00 point, IC apparié -0,25 à +2,25, pas gardé, tca9 reste. Doc docs/handkit/sim/estimator.md. CAD candidat e4c3ee5b committé en 10f005b (canal de fil dans le cap rond, couture de cap à fleur, décimation GLB plafonnée, interférences réelles corrigées, ajustements voulus déclarés). Export 12 et FEA de l'avant-bras et de la jonction pas rapportés : à relancer sur e4c3ee5b. e4c3ee5b : 39,95 %, -1,35 point contre dc53ed5a (significatif). Cause : sièges de cordon R 6 de thumb_proximal 1,7 mm au-dessus du coussinet ; demande CAD item 21 dans docs/handkit/sim/cad_requests.md. a92a2dc6 (sièges du pouce corrigés) : 41,15 %, écart apparié avec dc53ed5a -0,15 point (IC -0,64 à +0,34), perte disparue, item 21 fermé. Session 2026-11-30 : dossier PDF de 33 pages et 5 rendus (vue d'ensemble, paume, butée du poignet, doigts au repos) générés pour le candidat 9e114b75 dans docs/handkit/render/dossier/, non commités. Marges de résistance pas relancées sur 9e114b75 (table reprise de a92a2dc6). Défauts visibles : avant-bras en forme de bouteille vu de face, tendons et axes visibles dans la paume, nid d'abeille sur le dessus de l'avant-bras.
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
- VF-45 P2 Film de rattrapage HandKit, provisoire `since:2026-11-28`
  Reste : 4 films provisoires rendus avec ViaScan sur le candidat 513c681e… non figé : rattrapage balle de tennis et lancer rapide, échecs rebond sur le pouce et grosse balle (marqués en rouge). Petite balle refusée automatiquement (repose sur une tête de goupille). Chaque film porte la mention provisoire, la version de la main et le taux de 15,8 % (carte de titre et coin). Revue des films par Quentin pas faite. Corriger la gestion des graines et des épisodes avant d'utiliser un résultat dans le film. Session 2026-11-29 : films balle de tennis, rebond sur auriculaire et butée de poignet rendus sur d420e8f4 (mention INTERIM). Périmés depuis 8b44301f : à refaire.
- VF-44 P2 Invite d'accès au Bureau encore affichée dans l'app `since:2026-11-27`
  Reste : une ancienne demande d'accès au Bureau reste affichée. Cause : anciennes versions de l'app (builds de test). Dossier /tmp/vf-dd-fea supprimé (2,3 Go), aucune version lancée ; target/dd-a3 déjà absent. Exemples intégrés au bundle, l'app ne lit plus le Bureau (VF-37). À vérifier sur un build neuf. Taille de l'app +360 Mo (maillages d'échantillons) à surveiller avant une version publiée.
- VF-48 P2 Cadre drone5 par optimisation topologique, rattaché au support `since:2026-11-29`
  Reste : bloc plein sain au voxel 2,5 (modes vers 430 Hz, déplacements de l'ordre du µm). Au voxel 4 mm (12 itérations) et au voxel 3,12, le cadre se détache du support au seuillage (environ 0,3 g de reste). Essais faits : maintien 3-2-1 sur les bosses (insuffisant), puis plaque de plancher pleine sous le stack reliant les 4 bosses, support au centre (garde 6,2 g, le reste du cadre se détache encore). Cause probable : avec l'inertia relief, les charges s'équilibrent sans passer par le cadre. Relire le résultat de l'optimisation voxel 3,12 (30 itérations, lancée) et le champ de densité brut à la dernière itération. Dire si le détachement vient de la grille grossière ou apparaît aussi au maillage réel. Long run sur le Mac seulement après un check grossier. Rien commité.
- VF-49 P1 Module fluide généraliste : corps mobiles, maillage, raffinement, acoustique, GPU, app `since:2026-11-29`
  Reste : Oscillation fixed (243f294, strain restriction). prop5 0.5 mm 32 rev: 0.885 N / 28.5 W vs BEMT 2.02 N / 22.7 W. Next: force estimator bias on moving bodies, then prop5 + 51466 at 0.3 mm 32 rev, report vs BEMT; PSM GPU port; Gutin check
- VF-51 P2 Optimiser la forme et le bruit de l'hélice drone5 avec le solveur fluide `since:2026-11-30`
  Reste : agent de diagnostic de l'oscillation de poussée prop5 (a4d51322462a11c66) sans rapport rendu. Cause supposée : frontières entre zones de maillage, non confirmée. Banc relancé avec une correction, sans chiffres. Lire le fichier de sortie de l'agent avant de compter dessus. Comparaison hélice avec poussée et bruit à livrer à Quentin, pas faite.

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
- VF-50 P2 Stabiliser deux tests de timing de viaform-generative
  Reste : deux tests échouent sous charge dans la suite complète `cargo test --release --workspace`, mais passent seuls (2/2, 0,78 s). Cause probable : charge machine (load ~960), pas le code. Isoler ou rendre les seuils robustes.

## Later
- VF-17 P3 Sélection GPU par rendu des identifiants
- VF-18 P3 Documents natifs, iCloud et multi-fenêtres sur Mac
- VF-20 P3 XCFramework et paquet Swift du bridge pour Soma et Matex
- VF-47 P3 prop5 : marge Campbell sur une plage de régime (r_int, i0) au lieu d'un point plein gaz, et comparaison des spectres mesurés Zawodny

## Done
- VF-46 P2 Hélice 5 pouces générative silencieuse (prop5) `since:2026-11-28` `done:2026-11-29`
  Reste : provenance des lignes de sensibilité batterie (README seulement, exemple temporaire supprimé, pas dans results.json) : à régénérer par un exemple committé ou à présenter comme hors dépôt ; re-review verdict Needs fixes. CFD au pas maximal (dérive 0,23 % pour 0,2 % visé). Marge de résonance 0,1002 fragile, documentée dans le README. Historique : ebb0e57 contient environ 9 Mo de STL et 3MF, non réécrit.
- VF-42 P0 Gestionnaire de fichiers et graphe de compatibilité `since:2026-11-27` `done:2026-11-28` `ba5bd4b`
  Réponse : Décide toi-même : prends l'option la plus prudente et réversible, explique ton choix dans le commit.
  Reste : voir la mise en page Mac et les deux dialogues Save As (garder ou remplacer l'historique) dans une vraie fenêtre, push ou PR sur ton oui. Mineurs round 4 committés (91ccdb9, 4a4ff60) : Save As demande, comptes Accept dans compat.items, cache des mesures CAD par révision, scripts/check-ffi-libs.sh. M9 (réécrire l'historique) laissé de côté.
- VF-43 P2 Retirer Electron et PCBCraft `since:2026-11-27` `done:2026-11-28` `d2ea05a`
  Electron retiré en 212038d (app et addon N-API). PCBCraft retiré en d2ea05a (submodule, migration à sens unique, bandeau Swift). `cargo test --release --workspace` : 1488 passent, 0 échec.
- VF-15 P3 Icône d'application Mac, iPad et Electron `done:2026-11-27`
  Reste : Electron removed 2026-11-27 : l'icône Mac et iPad existe (AppIcons.xcassets), l'icône Electron n'a plus d'objet.
- VF-8 P1 Pousser fusion-layout et ouvrir la PR vers main `done:2026-11-27`
  Reste : Electron removed 2026-11-27 : la fusion avec la branche Electron de main est abandonnée. Push de fusion-layout fait le 2026-11-29 (f5cdc56..851eb08). La PR vers main reste à décider par Quentin.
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
