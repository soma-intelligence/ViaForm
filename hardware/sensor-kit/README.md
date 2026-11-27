# Kit capteur connecté ViaForm (K1, prototype E1)

Le kit mesure la vraie pièce (force, déformation, température, courant) et renvoie les mesures à
ViaForm, à côté de ce que la simulation prédit. Un hub BLE échantillonne des sondes, garde chaque
trame dans un tampon jusqu'à l'accusé de réception de l'app, et chaque sonde porte sa fiche
d'étalonnage dans une EEPROM.

- Protocole : [`probe/PROTOCOL.md`](../../probe/PROTOCOL.md) (GATT, fiches CBOR, trames, tampon
  et reprise, commandes signées, synchro d'horloge, vecteurs de référence).
- Côté hôte : crate Rust [`probe/`](../../probe) (`viaform-probe`) avec un hub simulé.
- Micrologiciel du hub : [`firmware/viaform_hub/`](firmware/viaform_hub).

Ce dossier décrit **E1** : un hub de table fait de cartes du commerce, pour valider le protocole
et l'étalonnage avant la carte K1 dessinée dans ViaForm (étape E5).

## 1. Nomenclature K1 (prototype E1)

Prix indicatifs en dollars US, à l'unité, hors port et taxes (novembre 2026). Les lignes marquées
« à vérifier » viennent d'une estimation, pas d'un devis.

| # | Rôle | Référence | Qté | Prix unitaire | Total |
|---|---|---|---|---|---|
| 1 | Hub : MCU BLE 5, 8 Mo de PSRAM | Seeed Studio XIAO ESP32-S3 (113991114) | 1 | 7,49 $ | 7,49 $ |
| 2 | Pont 2 voies, 24 bits, PGA 128 | Breakout ADS1220 (ProtoCentral ou équivalent) | 1 | 10 à 15 $ (à vérifier) | 12,50 $ |
| 3 | Thermocouple K, 19 bits | Adafruit 3263 (MAX31856) | 2 | 17,50 $ | 35,00 $ |
| 4 | Courant, tension, puissance, 20 bits | SparkFun SEN-31438 (INA228) ; la fiche nominale suppose un shunt de 15 mΩ, à vérifier sur la carte | 1 | 14,95 $ | 14,95 $ |
| 5 | Ambiance T, HR, pression | Breakout BME280 (adresse 0x76) | 1 | ~5 $ (à vérifier) | 5,00 $ |
| 6 | Fiche de sonde | EEPROM 24C32 (AT24C32, 4 Ko, I2C), sur petit adaptateur | 3 | ~0,60 $ | 1,80 $ |
| 7 | Force | Cellule de charge 5 kg, 2 mV/V, 4 fils | 1 | 8 à 15 $ (à vérifier) | 10,00 $ |
| 8 | Déformation | Jauge 350 Ω, facteur 2,0 (type BF350-3AA) | 2 | ~1 $ (à vérifier) | 2,00 $ |
| 9 | Complément du quart de pont | Résistances 350 Ω 0,1 %, 10 ppm/K | 3 | ~0,70 $ | 2,10 $ |
| 10 | Température contact | Thermocouple K à fil fin, isolant verre | 2 | ~5 $ (à vérifier) | 10,00 $ |
| 11 | Toc de synchro | Disque piézo 27 mm + 1 MΩ + diode double BAT54S | 1 | ~1 $ | 1,00 $ |
| 12 | Montage | Plaque d'essai, fils Dupont, câble USB-C | 1 | ~8 $ | 8,00 $ |
| | | | | **Total E1** | **~110 $** |

Pour l'étalonnage de la cellule (étape E3) : 8 masses connues, par exemple un jeu de masses
de classe M1 de 100 g à 2 kg (5 pour étaler, 3 pour contrôler).

## 2. Câblage E1

Tout est alimenté en 3,3 V par le XIAO (broche 3V3), masse commune. Le bus SPI est celui par
défaut du XIAO ESP32-S3 ; le bus I2C est sur D4 et D5 (400 kHz, rappels 4,7 kΩ, souvent déjà
sur les breakouts).

### 2.1 Broches du XIAO ESP32-S3

| Broche XIAO | GPIO | Signal | Vers |
|---|---|---|---|
| D0 | 1 | CS ADS1220 | ADS1220 CS |
| D1 | 2 | DRDY ADS1220 (entrée, rappel interne) | ADS1220 DRDY |
| D2 | 3 | CS thermocouple 1 | MAX31856 n°1 CS |
| D3 | 4 | CS thermocouple 2 | MAX31856 n°2 CS |
| D4 | 5 | SDA | INA228, BME280, EEPROM des sondes |
| D5 | 6 | SCL | idem |
| D6 | 43 | SYNC (sortie, change à chaque tic de 160 Hz) | libre, pour l'oscilloscope ou une sonde future |
| D7 | 44 | TOC (entrée, front montant) | conditionneur du piézo |
| D8 | 7 | SCK | ADS1220 SCLK, MAX31856 SCK x2 |
| D9 | 8 | MISO | ADS1220 DOUT, MAX31856 SDO x2 |
| D10 | 9 | MOSI | ADS1220 DIN, MAX31856 SDI x2 |
| LED | 21 | LED utilisateur (active à l'état bas) | éclair de synchro |
| BOOT | 0 | bouton BOOT | tenu au démarrage : ouvre la fenêtre de clé |

### 2.2 Ports et sondes

| Port | Sonde | Convertisseur | EEPROM (I2C) | Branchement capteur |
|---|---|---|---|---|
| 0 | Ambiance (dans le hub) | BME280, 0x76 | aucune (fiche intégrée) | SDO à la masse |
| 1 | Pont 2 voies | ADS1220 | 24C32 en 0x51 (A0 = 1) | voie 0 : cellule E+ sur AVDD, E- sur AGND, S+ sur AIN0, S- sur AIN1 ; voie 1 : quart de pont (jauge + 3 x 350 Ω) entre AIN2 et AIN3 ; REFP0 sur AVDD, REFN0 sur AGND (mesure ratiométrique) |
| 2 | 2 thermocouples | MAX31856 x2 | 24C32 en 0x52 (A1 = 1) | thermocouple K sur T+ et T- de chaque carte, polarité respectée (fil jaune +, rouge - en code ANSI) |
| 3 | Puissance | INA228, 0x40 | 24C32 en 0x53 (A0 = A1 = 1) | VIN+ et VIN- en série dans l'alimentation de la carte testée (côté haut), VBUS sur le + de cette alimentation, 85 V max |

Sans EEPROM, le hub sert une fiche nominale (valeurs de fiche technique, traçabilité « none »).
La commande console `provision <port>` écrit cette fiche nominale dans l'EEPROM du port ; l'app
remplace ensuite la fiche par celle de l'étalonnage réel (`WRITE_DESCRIPTOR`).

### 2.3 Toc piézo

Disque piézo collé ou posé sur la pièce, en parallèle avec 1 MΩ vers la masse. Son point chaud
passe par 10 kΩ vers D7, avec la BAT54S qui écrête entre la masse et 3,3 V. Un tapotement donne
un événement `knock` horodaté sur l'horloge du hub ; le micro de l'iPhone l'entend au même
instant (synchro à quelques millisecondes, `PROTOCOL.md` section 9).

## 3. Micrologiciel

Croquis Arduino pour le cœur `esp32:esp32` (3.3.x, pile NimBLE derrière l'API `BLEDevice`),
aucune bibliothèque externe.

| Fichier | Rôle |
|---|---|
| `viaform_hub.ino` | GATT, sessions, tic de 160 Hz, tâche d'échantillonnage, envoi, console série |
| `vf_proto.h/.cpp` | trames, commandes, SHA-256 et HMAC, CBOR `hub_info` (C++ pur, testé sur l'ordinateur) |
| `vf_ring.h/.cpp` | tampon circulaire de trames (PSRAM), ACK, reprise |
| `vf_sensors.h/.cpp` | pilotes ADS1220, MAX31856, INA228, BME280, EEPROM 24C32 |
| `vf_tables.h` | fiches nominales et UUID, **générés** par `cargo run --example firmware_tables` dans `probe/` |

Compiler (sans téléverser) :

```sh
arduino-cli compile --fqbn esp32:esp32:XIAO_ESP32S3:PSRAM=opi hardware/sensor-kit/firmware/viaform_hub
```

Le croquis compile tel quel (cœur esp32 3.3.11 : 616 Ko de flash, 45 Ko de RAM statique).
Téléverser : `arduino-cli upload -p <port> --fqbn esp32:esp32:XIAO_ESP32S3:PSRAM=opi ...`,
à faire à la main, carte branchée.

Test du codec sur l'ordinateur (mêmes vecteurs que la crate Rust, octet pour octet) :

```sh
cd hardware/sensor-kit/firmware/test
c++ -std=c++17 -DVF_HOST_TEST -I../viaform_hub proto_test.cpp ../viaform_hub/vf_proto.cpp ../viaform_hub/vf_ring.cpp -o /tmp/vf_proto_test && /tmp/vf_proto_test
```

Console série (USB, 115200 bauds) : `status`, `provision <1..3>`, `erase <port>`, `key-reset`.
Au premier démarrage, le hub tire un code d'appairage à 6 chiffres et l'affiche sur la console.
La clé de commande s'installe une fois avec `KEY_SETUP`, seulement dans les 120 s qui suivent un
démarrage bouton BOOT tenu.

## 4. Limites connues de E1

- Rien n'a encore tourné sur la carte : le protocole est validé contre le hub simulé (crate
  `probe/`) et le codec C++ contre les mêmes vecteurs, pas en vrai.
- UUID provisoires, pas d'UUID 16 bits enregistré.
- Les fréquences max par voie sont codées dans le micrologiciel (celles des fiches nominales) ;
  une fiche EEPROM qui annonce autre chose n'est pas lue pour ça.
- L'ADS1220 alterne ses deux entrées : deux voies du pont ne convertissent jamais au même tic.
- Clé de commande en NVS sans chiffrement de la flash : à corriger avant tout produit.

## 5. Licences

- **Matériel** (schémas, câblage, nomenclature, futurs fichiers de carte et de boîtier) :
  CERN Open Hardware Licence Version 2, Permissive (`CERN-OHL-P-2.0`),
  <https://ohwr.org/cern_ohl_p_v2.txt>.
- **Micrologiciel et code** (`firmware/`, `probe/`) : au choix MIT ou Apache-2.0
  (`MIT OR Apache-2.0`).
