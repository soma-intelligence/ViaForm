# Étude : coude motorisé (2026-11-28, candidat d420e8f4)

Question : le coude fixe serait la cause de 63 % des rebonds (plan miss > 20 mm). Un coude
motorisé met-il la paume sur la trajectoire, et quel actionneur faut-il ? Étude seule : pas
de changement d'export CAD ni de CANDIDATE, rien de commité.

## Verdict

Non. Le coude motorisé ne gagne rien en held-out. Le témoin réentraîné sans coude fait
33,65 %, les trois coudes réentraînés 31,65 à 33,40 %. Le coude échange des rebonds contre
des ratés. Le levier mesuré est la perception : un bruit caméra nul donne +8 points sans
réentraîner, une perception parfaite +14 points. Recommandation : ne pas motoriser le coude
maintenant. Mettre l'effort sur la perception, puis sur les patins et l'écart au repos
(+1,7 et +2,8 points déjà mesurés).

## Modèle (sim seule, flag)

- `HK5_ELBOW=A` : charnière de flexion au pivot du coude (0, 0, hauteur du coude), axe y,
  butées ±`HK5_ELBOW_RANGE` (45 deg). `B` ajoute la rotation humérale (codée, non balayée).
  Sans flag, le modèle est inchangé (même position de la coupe, 0 sur tous les essais).
- Masses et inerties du CAD : avant-bras 1,359 kg + capot de coude 0,658 kg, centre de
  masse à 0,12 m de l'axe ; inertie au coude 0,0726 kg m² (armature 0,003 incluse) ; couple
  de gravité 1,95 N m en pose nominale.
- Actionneur : PD avec compensation de gravité, borné par une droite couple-vitesse de
  motoréducteur BLDC (`HK5_ELBOW_TAU` N m, `HK5_ELBOW_W` deg/s), jeu `HK5_ELBOW_BACKLASH`
  (zone morte sur l'erreur, approximation).
- Planificateur : la grille des poses reçoit le coude (pas 10 deg), l'avance tient compte du
  temps du coude en trapèze, raffinement Gauss-Newton sur 3 + 1 DOF, gel 60 ms avant le
  contact comme avant.
- Fichiers : `handkit/sim/py/hk5/{params,model,plant,catch,episode}.py` ; mesure de
  perception `HK5_SENSE_NOISE` / `_LAT` / `_DROP` dans `hk5/diag.py`.

## Balayage (400 lancers d'entraînement, tca9 non réentraîné)

Base sans coude 29,75 %, rebonds 55,0 %, plan miss > 20 mm sur 62,7 % des rebonds.

| Couple \ vitesse | 180 deg/s | 360 deg/s | 720 deg/s |
|---|---|---|---|
| 5 N m | 22,75 % | 24,25 % | 23,50 % |
| 10 N m | 28,50 % | 26,00 % | 26,25 % |
| 20 N m | 29,50 % | 26,25 % | 23,75 % |
| 40 N m | 30,50 % | 27,50 % | 24,75 % |

La vitesse nuit, le couple sature (p95 au plafond). À 180 deg/s : |coude| p95 21 à 22 deg,
puissance mécanique crête p95 8 / 16 / 31 W (10 / 20 / 40 N m), énergie médiane 0,7 à
1,3 J par lancer. Jeu 2 et 5 deg à 20 N m : 30,75 et 30,50 % (29,50 sans jeu), sans effet.

## Réentraînement et held-out

CEM 8 itérations depuis tca9, objectif paume, graines d'entraînement seules ; held-out 2000
lancers depuis 1e9, même protocole. Bruit statistique environ ±1 point.

| Politique | Prise | Rebonds | Ratés | Plan miss > 20 mm (rebonds) | Plan miss médian |
|---|---|---|---|---|---|
| tca9 sur d420e8f4 (référence) | 32,05 % | 51,8 % | 235 | 64,3 % | 21,3 mm |
| témoin sans coude, réentraîné | 33,65 % | 53,3 % | 190 | 65,8 % | 21,3 mm |
| coude 10 N m, 180 deg/s | 31,65 % | 49,2 % | 318 | 59,6 % | 18,5 mm |
| coude 20 N m, 180 deg/s | 33,40 % | 50,2 % | 265 | 63,8 % | 19,6 mm |
| coude 40 N m, 180 deg/s | 32,70 % | 51,7 % | 252 | 64,1 % | 19,6 mm |

Distribution du plan miss (témoin, puis coude 20 N m) : < 10 mm 24,8 puis 31,6 % des
lancers ; 10 à 20 mm 22,2 puis 19,2 % ; 20 à 40 mm 30,9 puis 23,6 % ; > 40 mm 22,1 puis
25,4 %. Le coude rapproche la paume sur une partie des lancers et l'éloigne sur d'autres. Il
retire 63 rebonds et ajoute 75 ratés : il suit plus loin une trajectoire estimée fausse.

## Pourquoi : la perception

Sur 25 lancers, au gel, la grille sans coude contient des poses à 2 à 10 mm de la
trajectoire, mais 100 à 500 ms trop tard ou mal alignées. Le manque est le temps et
l'estimation, pas la portée. Mesure directe (400 lancers, tca9, coude fixe) :

| Perception | Prise | Rebonds |
|---|---|---|
| actuelle (bruit 1 à 4 mm, latence 20 à 60 ms, pertes ≤ 10 %) | 29,75 % | 55,0 % |
| latence 20 ms, sans pertes | 33,25 % | 54,0 % |
| bruit nul | 37,75 % | 46,0 % |
| parfaite | 43,75 % | 41,5 % |
| parfaite + coude 20 N m, 180 deg/s | 44,25 % | 41,8 % |

Avec une perception parfaite, le plan miss reste > 20 mm sur 70 % des rebonds : ce chiffre
est le manque prévu par le planificateur au gel, pas la cause des rebonds. La phrase « 63 %
des rebonds viennent du coude fixe » (GAPS, tf07) est donc fausse.

## Spécification minimale, si le coude revient

Pour garder l'essentiel de ce que le coude change (plan miss < 10 mm de 25 à 31 % des
lancers) : 10 N m crête (15 conseillés), 2 N m continu (gravité 1,95), 180 deg/s à vide à
la sortie, ±30 deg (p95 utilisé 22), accélération 110 rad/s² (à 10 N m), jeu ≤ 2 deg (5
toléré en sim avec le modèle zone morte), puissance mécanique crête 8 à 16 W, 1 J par
lancer. À refaire après la perception : la sim parfaite + coude ne gagne que 0,5 point.

## Options d'actionneur (catalogue de mémoire, à vérifier sur fiche)

| | A. XING2 2207 + cycloïde imprimée 2 étages 10 x 10 | B. BLDC 8108 (~100 KV) + cycloïde 11:1 | C. Servo acheté CubeMars AK70-10 |
|---|---|---|---|
| Couple crête | 0,152 x 100 x 0,72 = 10,9 N m | ~1,1 x 11 x 0,85 = ~10 N m | ~25 N m (8 continu) |
| Vitesse sortie à vide (12 V) | ~1300 deg/s | ~650 deg/s | ~300 deg/s, 24 V |
| Inertie réfléchie | 0,023 kg m² (+32 % sur le bras) | ~0,015 kg m² | ~0,02 kg m² |
| Masse | ~220 g | ~450 g | ~520 g |
| Coût | ~70 $ + un HK-MD | ~110 $ + un HK-MD | ~450 $, pilote intégré |
| Courant crête / tenue gravité | 34 A / 6 A | ~15 A / 2,3 A | pilote intégré, CAN |
| Pertes cuivre | ~4 W en tenue, ~120 W en crête < 0,3 s | ~0,5 W en tenue | n.c. |
| Choc à la prise | réducteur 100:1 peu réversible, dents imprimées exposées | réversible, encaisse | réversible |

Choix : B. C'est la seule option froide en tenue et réversible au choc avec les pilotes
HK-MD actuels. A reprend la famille existante, mais 100:1 en PETG et 6 A de tenue la
chauffent. C demande un rail 24 V (l'alimentation RSP-750-12 est en 12 V).

Emplacement : le capot option A est plein (12 empilements HK-MD, aucun libre, GAPS « the
cap is full »). Le moteur et son pilote vont hors du capot, sur le support côté humérus, la
bride de sortie vissée sur la plaque d'extrémité du capot. Le budget du capot (26 W moyen,
77 W pendant la rafale de 1,6 s) ne change pas. L'alimentation 750 W absorbe la crête. Le
faisceau 10 AWG et les ventilateurs traversent l'articulation : boucle de service ±30 deg.

Contraintes : la main au-delà du poignet pèse 0,186 kg, son centre à 0,40 m de l'axe et à
0,086 m du poignet. À 110 rad/s², elle demande 0,7 N m au poignet, 37 % de la capacité WFX
(1,87 N m) ; à 20 N m (248 rad/s²), 1,6 N m, 85 %. Un gros coude vole le poignet, ce qui
explique que 40 N m ne fasse pas mieux. Le couple du coude (10 à 24 N m crête, à chaque
lancer) passe par le capot et la bride du cadre en z -215. Ces vis sont déjà sous SF 2
(screw_elbow_cap_1 0,13 ; bride 0,27 à 0,44) avec 1,95 N m de gravité seulement. Il
faudrait une bride métallique traversant le capot jusqu'au cadre avant tout coude motorisé.

## Limites

Le coude est planifié par la même grille et le même gel. Le CEM ne règle que les paramètres
de tca9, pas de gain propre au coude. Un planificateur qui coordonne coude et poignet dans
le temps pourrait changer le résultat. La variante B (rotation humérale) est codée mais pas
mesurée. Le jeu est une zone morte sur l'erreur, pas un vrai jeu en sortie.
