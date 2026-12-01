# Étude : perception (2026-11-29, candidats d420e8f4, 8b44301f, dc53ed5a)

Question : la perception parfaite donne +12 points. Quel terme coûte le plus, et combien
un meilleur estimateur récupère-t-il sans changer le matériel ?

## Verdict

L'estimateur était le goulot, pas le matériel. Un ajustement balistique par lots (traînée
et Magnus) remplace l'EKF : held-out 2000 lancers depuis 1e9, politique tca9 sans
réentraînement, 32,05 % devient 41,40 % (+9,35 points). L'écart vers la perception
parfaite mesurée avec l'EKF (44,10 %) est comblé à 78 %. Mais l'EKF limitait aussi ce
plafond : ajustement par lots plus perception parfaite donne 48,20 %, donc l'estimateur seul
comble 58 % de l'écart réel (32,05 vers 48,20). Le réentraînement CEM n'apporte rien
(40,25 %), donc tca9 reste. Le reste est matériel : stéréo global shutter 250 Hz à 20 ms
donne 47,85 % (+6,7 points, presque le plafond), mais il change les plages du SPEC.

## Chaîne modélisée (telle que construite)

Aucune caméra n'existe dans la BOM ni dans le firmware (`handkit/fw-core` n'a que le budget
bus de 2 ms ; `spec.json` ne décrit pas la vision). La chaîne est celle de la sim
(`hk5/vision.py`) et du SPEC 4T :

- une caméra 100 Hz, phase aléatoire, centre de balle 3D avec bruit isotrope 1 à 4 mm (1
  sigma par axe), latence 20 à 60 ms plus 0 à 4 ms de gigue, pertes 0 à 10 % des images ;
- la balle n'est plus vue dès le premier contact ;
- estimateur EKF : position, vitesse, traînée (a priori balle de 30 g), accélération
  supplémentaire en marche aléatoire ;
- planificateur : replanifie à 50 Hz, gel 60 ms avant le contact prévu ; fermeture des
  doigts `lead_ms` avant ce contact.

## Quel terme coûte le plus (EKF, tca9, held-out 2000)

| Terme retiré | Prise | Rebonds | Ratés |
|---|---|---|---|
| aucun (référence) | 32,05 % | 1035 | 235 |
| pertes d'images (0 %) | 33,25 % | | |
| gel de 60 ms (replanif jusqu'au contact) | 32,50 % | 1040 | 225 |
| latence (0 ms, gigue gardée) | 39,50 % | 973 | 144 |
| cadence (1 kHz, même bruit par image) | 40,60 % | 932 | 171 |
| bruit pixel (0) | 40,70 % | 948 | 158 |
| perception parfaite (bruit 0, 20 ms, 0 perte) | 44,10 % | 898 | 132 |

Bruit, cadence et latence coûtent chacun 7,5 à 8,5 points. Ils agissent par la même voie :
l'EKF prédit mal la trajectoire courte (0,22 à 0,55 s de vol). Le gel de 60 ms et les pertes
ne coûtent presque rien.

Banc hors épisode (200 lancers d'entraînement, vol libre, erreur au point d'arrivée de la
trajectoire prédite) : à 100 ms avant l'arrivée, EKF médiane 27 mm, p90 135 mm. Avec un
bruit nul, l'EKF garde un p90 de 100 à 225 mm : c'est l'erreur de modèle (balles légères,
Magnus), pas le bruit.

## Estimateur (held-out 2000, tca9 sans réentraînement)

`HK5_EST=fit` (`BallFit`, `hk5/vision.py`) : toutes les mesures depuis la première sont
ajustées à chaque image par Gauss-Newton MAP sur p0, v0 à la première image, log de la
traînée et un terme Magnus c x v ; a = g - kd |v| v + c x v. A priori : kd d'une balle de
30 g de la taille vue (sigma x3,3), c 0,2 1/s par axe (réglé sur 200 lancers
d'entraînement : 4 donne p90 84 mm, 0,2 donne 54 mm, sans Magnus 247 mm). Banc à 100 ms :
médiane 12 mm (EKF 27), p90 54 mm (EKF 135). Coût : environ 10 ms par image en Python numpy (banc), à porter en code compilé pour la
cible (10 paramètres, une cinquantaine de mesures).

| Variante | Prise | Rebonds | Ratés |
|---|---|---|---|
| EKF (référence) | 32,05 % | 1035 | 235 |
| ajustement par lots | 41,15 % | 935 | 141 |
| + gel glissant (t_c suit l'estimation, pose figée), `HK5_ROLL=1` | **41,40 %** | 937 | 142 |
| + gel glissant avec correction bornée de la pose, `HK5_ROLL=2` | 41,00 % | | |
| + sans gel | 41,15 % | | |
| + réentraînement CEM 8 itérations depuis tca9 (tpcf) | 40,25 % | | |
| ajustement par lots + perception parfaite | 48,20 % | 830 | |

Le gel glissant et le recalage de l'instant de fermeture ne gagnent rien au-delà du bruit
(±1 point) : avec un bon modèle, l'instant de contact prévu est déjà juste (|dt| p90 3,5 ms
à 100 ms, EKF 12,6 ms). Plan miss : part des lancers sous 10 mm 25,8 puis 28,3 %, part
au-delà de 40 mm 20,9 puis 15,9 %. La prise sous 10 mm passe de 57 à 69 %.

Choix : `HK5_EST=fit HK5_ROLL=1` avec tca9, sans réentraînement (défaut de la sim depuis le
2026-11-29).

## Matériel, si l'on veut plus (ajustement par lots, held-out 2000)

| Changement | Prise | Gain |
|---|---|---|
| aucun | 41,15 % | |
| bruit x0,5 (stéréo) | 42,05 % | +0,9 |
| latence fixe 20 ms (pipeline rapide) | 44,30 % | +3,2 |
| cadence 250 Hz | 44,65 % | +3,5 |
| stéréo global shutter 250 Hz, 20 ms, bruit x0,5 | 47,85 % | +6,7 |

Option chiffrée (catalogue de mémoire, à vérifier) : deux caméras mono global shutter
OV9281 (1 MP, USB, environ 60 $ pièce, 120 images/s en pleine résolution, environ 210 en
640 x 400), synchronisées, base 0,25 à 0,3 m, détection de la balle sur l'hôte. Bruit
estimé à 1,5 m : environ 1,6 mm en profondeur, 0,2 mm en travers (0,1 px). Total environ
150 à 250 $ avec supports et câbles, hors calcul. Une caméra stéréo intégrée (type OAK-D
global shutter, environ 400 $) a une latence de 30 à 40 ms : moins bonne ici.

Réserve : le SPEC 4T impose la latence 20 à 60 ms et le bruit dans la randomisation du
critère de passage. Une caméra plus rapide ne compte au held-out que si Quentin resserre
ces plages dans le SPEC.

## Nouveaux candidats

La sim lit les longueurs de tendon au repos du CAD à chaque construction (`plant.rest_len`) ;
tendoncheck : 52 paires, aucune à plus de 1,5 mm, sur 8b44301f et dc53ed5a (FDP4 352,9 à
345,6 mm, FDP2 319,6 à 321,5 mm, comme la ligne CAD de GAPS). Le modèle sim fixe l'avant-bras
au monde : les masses du manchon et du cadre n'y entrent pas.

| Candidat | EKF (tca9) | Ajustement + gel glissant (tca9) |
|---|---|---|
| d420e8f4 | 32,05 % | 41,40 % |
| 8b44301f | 32,05 % | 41,40 % |
| dc53ed5a | 32,40 % | 41,30 % |
| 7e0462dd | 30,80 % | 40,15 % |
| e4c3ee5b | | 39,95 % |
| a92a2dc6 | | 41,15 % |

7e0462dd (CANDIDATE du 2026-11-29, tendons identiques à dc53ed5a) : sur les mêmes lancers,
BallFit perd 1,15 point contre dc53ed5a (IC 95 % apparié 0,4 à 1,9), l'EKF 1,6 point :
c'est la CAD, pas le bruit. e4c3ee5b : 39,95 %, -1,35 point (IC apparié 0,6 à 2,1). Cause
isolée : les sièges de cordon R 6 de thumb_proximal dépassent le coussinet de 1,7 mm (le
PETG est touché en premier sur 329 lancers au lieu de 154) ; remettre le STL dc53ed5a de
cette pièce regagne 21 des 27 lancers perdus nets. Demande CAD : cad_requests.md, item 21.
a92a2dc6 (sièges sous le coussinet) : 41,15 %, écart apparié avec dc53ed5a -0,15 point (IC
-0,64 à +0,34) : la perte a disparu, item 21 fermé.

## Défaut depuis le 2026-11-29

BallFit avec gel glissant est le défaut de la sim (`hk5/catch.py`, commit 6bfe091) ;
`HK5_EST=ekf` rend l'EKF et son gel fixe (`HK5_ROLL` 0 sauf s'il est donné). Doc :
`docs/handkit/sim/estimator.md`. Held-out 2000 depuis 1e9 sur 7e0462dd, tca9 : défaut
40,15 % (IC 95 % 38,0 à 42,3), EKF 30,80 % (28,8 à 32,9), écart apparié +9,35 points (+7,5
à +11,2).

Réentraînement court avec BallFit (tca9 a été entraînée avec l'EKF) : tbf7, CEM 8
itérations depuis tca9 sur 7e0462dd (recette de tpcf), held-out 41,15 % (39,0 à 43,3),
+1,00 point sur tca9, IC 95 % apparié -0,25 à +2,25. L'intervalle contient zéro : pas
gardé, tca9 reste. tpcf (entraînée sur d420e8f4) : 39,00 % sur 7e0462dd.

## Fichiers et drapeaux

`hk5/vision.py` (`BallFit`, `HK5_CAM_DT`, `HK5_FIT_SC`, `HK5_FIT_SKD`, `HK5_FIT_ITERS`),
`hk5/catch.py` (`HK5_EST`, `HK5_FREEZE_S`, `HK5_ROLL`, `HK5_ROLL_STEP`), `hk5/throws.py`
(`HK5_SENSE_NOISE`, `_NOISE_X`, `_LAT`, `_DROP`, après tous les tirages). Sans drapeau, le
modèle est inchangé, sauf `HK5_EST` et `HK5_ROLL` dont le défaut est BallFit avec gel
glissant depuis le 2026-11-29 (`HK5_EST=ekf` pour l'ancien).
