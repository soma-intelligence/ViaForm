# ViaForm pro : feuille de route en paliers

Date : 2026-11-27. Statut : validé par Quentin en conversation, exécution lancée. Ce document
élargit `2026-11-27-sota-redesign.md` (outil perso) en produit vendu aux pros. Les pistes A, B
et C de ce document restent valables et entrent dans le palier 1.

## 1. Décisions (Quentin, 2026-11-27)

| # | Décision |
|---|---|
| P-D1 | ViaForm est un produit pour les pros, plus seulement l'outil de Quentin. |
| P-D2 | Premier public : équipes hardware et mécatronique (carte, boîtier, mécanique ensemble). But à terme : grands comptes auto et aéro (niveau CATIA). |
| P-D3 | Mac et iPad seulement pour l'instant. Windows est une condition pour le niveau auto et aéro, sans date. |
| P-D4 | Open core : cœur et app de base sous MIT OR Apache-2.0, fonctions pro, cloud et support payants. Le retrait de PCBCraft (piste A, A1) est donc une condition de départ. |
| P-D5 | Local d'abord : historique, versions et branches dans le projet, hors ligne. Cloud payant sur Azure par-dessus (comptes, partage, revues, plus tard édition à plusieurs). Une base par produit, auth propre. |
| P-D6 | Pilier transversal « du réel au virtuel » : scan 3D intégré, iPhone comme poste de mesure, kit capteur Bluetooth, simulation recalée sur le réel. Les quatre boucles avancent en parallèle. |
| P-D7 | Pilier transversal « apprentissage génératif » : générer, lisser, juger, stocker, apprendre. |
| P-D8 | Juge : physique, fabrication et esthétique (IA) dès le départ. L'esthétique a un poids faible et ne repêche jamais une pièce qui échoue en physique ou en fabrication. |
| P-D9 | Données d'apprentissage : toutes mises en commun dans un modèle partagé sur notre cloud. Ce qui est collecté est dit clairement à l'utilisateur. Risque connu : refus probable des grands comptes, à traiter au palier 4. |
| P-D10 | Organisation par paliers de clientèle, fondations d'abord. Paliers 1, 2 et 3 exécutés ; le palier 4 reste le cap. |

Règles reprises : Mac identique à Fusion, iPad identique à Shapr3D ; toute action passe par une
commande du moteur avec schéma ; pas de git worktree ; pas de tiret cadratin.

## 2. Fondations (avant tout palier)

Chaque fondation vit dans un dossier neuf, sous MIT OR Apache-2.0, pour ne pas toucher les
fichiers que d'autres sessions modifient (dessin, calcul de résistance, HandKit).

| # | Fondation | Où | Sert à |
|---|---|---|---|
| F1 | Mesures : enregistrement unique pour scan, test, contrôle et capteur (unités SI, incertitude, étalonnage, rattachement au modèle, schéma `viaform.measure/1`) | `measure/` (crate Rust) | les quatre boucles réel-virtuel |
| F2 | Apprentissage : magasin des générations (cahier des charges, réglages, pièce, notes des juges, test réel), juges composés selon P-D8, export vers le modèle commun | `learn/` (crate Rust) | boucle génératif, modèle commun |
| F3 | Historique local : instantanés adressés par contenu, commits, branches, différences, fusion par objet, rangés dans le projet | `history/` (crate Rust) | P-D5, versions et revues |
| F4 | Service cloud : comptes, équipes, envoi et réception des objets d'historique, réception des données d'apprentissage | `cloud/` (service Go, zerolog via `Soma_Backend/pkg/logging`) | P-D5, P-D9 |
| F5 | Paquet de scan : ScanCore et ScanCapture de SomaScan extraits en paquet Swift autonome, sans SomaUI ni chemin propre au Bureau | `apple/Packages/ViaScan` | boucles 1, 2, 3 |
| F6 | Licence : retrait de PCBCraft | piste A, lot A1 (déjà spécifié) | P-D4 |
| F7 | Références stables : sélection par noms persistants du noyau | piste B | tout ce qui pointe une face |

F1 à F5 démarrent maintenant, en parallèle. F6 et F7 restent aux pistes A et B. Le
branchement de F1 à F3 dans le workspace Cargo, le bridge et le format `.viaform` se fait en
une étape à part, un seul rédacteur, quand les fichiers partagés sont libres.

## 3. Palier 1 : équipes mécatronique

But : une équipe conçoit, simule, partage et envoie en fabrication un produit complet (carte et
boîtier) sans Fusion ni Altium.

- Pistes A, B et C de `2026-11-27-sota-redesign.md` (chaîne complète, cœur CAO, agent).
- Versions locales et cloud (F3, F4) visibles dans les apps : historique, branches, partage.
- Électronique pro de base : paires différentielles, accord de longueurs, empilement des
  couches et impédance, routage interactif simple.
- Réel-virtuel, quatre boucles (conceptions dans `docs/research/real-virtual/`) :
  1. test physique qui recale la simulation (crate `testlab/`, commandes `test.*`) ;
  2. scan vers CAO (commandes `scan.*`, paquet F5) ;
  3. contrôle de la pièce fabriquée (crate `inspect/`, compensation par profil machine) ;
  4. kit capteur K1 (boîtier ESP32-S3, force et déformation, thermocouples, courant et
     tension), conçu dans ViaForm, open hardware.
- Génératif : lissage (maillage, puis surface continue), juges P-D8, magasin F2, réglage
  automatique des paramètres d'après les notes.

## 4. Palier 2 : ingénieurs mécaniques

- GD&T et tolérances sur le modèle (MBD), chaînes de tolérances.
- Gros assemblages (scène mise à jour par morceaux, chargement partiel).
- Tôlerie complète, mécano-soudure, outillage de moules.
- CAM : parcours 2,5 axes puis 3 axes, simulation d'usinage.
- Simulation : non linéaire (matériau, contact), études de mouvement, fatigue.
- Apprentissage : forme de départ apprise pour le génératif ; recalage bayésien à partir de
  la bibliothèque de propriétés mesurées.

## 5. Palier 3 : ingénieurs électroniques

- Intégrité du signal et de l'alimentation, contraintes haute vitesse.
- Routage interactif qui pousse les pistes, accord de longueurs avancé.
- Cartes rigides-flexibles, projets à plusieurs cartes, variantes d'assemblage.
- Bibliothèques pro (fournisseurs, modèles 3D, simulation SPICE).
- Apprentissage : modèle substitut qui prédit les champs en moins d'une seconde.

## 6. Palier 4 (cap, non exécuté)

Surfaces classe A, conception par squelette, assemblages géants, PLM, Windows, mode isolé
pour les données des grands comptes (P-D9).

## 7. Exécution

- Sous-agents en parallèle, un rédacteur par ensemble de fichiers, dans le checkout principal,
  sans changer de branche. Chaque agent ne commit que ses propres fichiers
  (`git commit -- <chemins>`), jamais `git add -A`.
- Chaque fondation livre son code, ses tests (`cargo test` dans son crate) et un README court.
- Ordre : fondations F1 à F5, puis branchement, puis palier 1 (les quatre boucles et le
  génératif en parallèle des pistes A, B et C), puis paliers 2 et 3.
