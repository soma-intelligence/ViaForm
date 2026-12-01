# ViaForm cloud

Service Go de la fondation F4 (feuille de route `docs/specs/2026-11-27-viaform-pro-roadmap.md`,
P-D4, P-D5, P-D9). C'est la partie payante de l'open core : licence propriétaire (voir `LICENSE`),
contrairement au reste du dépôt.

Ce qu'il fait :

- comptes par e-mail et mot de passe (argon2id), jetons d'accès courts (JWT HS256, 15 min) et
  jetons de rafraîchissement tournants (30 jours, réutilisation détectée, famille révoquée) ;
- équipes avec rôles owner, editor, viewer, invitations liées à une adresse e-mail ;
- projets d'équipe : envoi et lecture des objets d'historique du crate `history` dans le format
  de paquet de ce crate (le même des deux côtés), objets opaques adressés par leur SHA-256,
  dédupliqués par équipe ; refs avec compare-and-swap sur l'ancienne valeur ;
- réception des lots d'apprentissage `viaform.learn/1` tels que le crate `learn` les émet : seule
  l'enveloppe est vérifiée (schéma, id, consentement), le reste est gardé tel quel pour le
  modèle commun ;
- réception des mesures partageables `viaform.measure/1` du crate `measure`
  (`MeasureRecord::shareable()`), sur le même modèle.

Les formats partagés avec les crates Rust sont vérifiés dans les deux sens par des fichiers de
`testdata/` : chaque côté écrit le sien et lit celui de l'autre. Après un changement de format,
`VIAFORM_WRITE_TESTDATA=1 cargo test` dans `learn/`, `measure/` et `history/`, puis
`VIAFORM_WRITE_TESTDATA=1 go test ./internal/app/` ici (paquet renvoyé par le cloud).

L'API est décrite dans `API.md`. Les passkeys viendront comme un second type d'identifiant
(table `credentials`, `domain.CredentialKind`), sans toucher aux comptes.

## Organisation

| Dossier | Rôle |
|---|---|
| `cmd/viaform-cloud` | point d'entrée, configuration, arrêt propre |
| `internal/api` | routes HTTP JSON, erreurs, journal par requête |
| `internal/app` | règles métier : rôles, objets, refs, apprentissage, mesures |
| `internal/auth` | argon2id, jetons, inscription, connexion, rafraîchissement |
| `internal/store` | interfaces des dépôts ; `pgstore` (Postgres), `memstore` (mémoire), `storetest` (contrat commun) |
| `internal/blob` | stockage des objets : `FS` (disque, dev et tests) et `Azure` (Blob Storage, identité managée) |
| `internal/pack` | paquets d'historique, format du crate `history` |
| `internal/learn` | vérification de l'enveloppe `viaform.learn/1` |
| `internal/measure` | vérification de l'enveloppe `viaform.measure/1` |
| `testdata` | fichiers croisés avec les crates `learn`, `measure` et `history` |
| `internal/logging` | copie du package canonique `Soma_Backend/pkg/logging` (zerolog) |
| `migrations` | migrations SQL versionnées, appliquées au démarrage |

Journalisation : zerolog via `internal/logging`, jamais `log` ni `log/slog`. Ce dossier est une
copie : on ne le modifie jamais à la main. Pour le mettre à jour, changer le canonique puis :

```sh
../../Soma_Backend/scripts/sync-logging.sh "$PWD" internal/logging github.com/soma-intelligence/viaform/cloud
```

(la racine passée est `cloud/`, celle du module Go, pas celle du dépôt).

## Lancer en local

Prérequis : Go 1.26, Docker.

Tout en conteneurs (service sur `127.0.0.1:8497`, Postgres 17 sur `127.0.0.1:55497`) :

```sh
cp .env.example .env
# mettre un secret : VIAFORM_CLOUD_TOKEN_SECRET=$(openssl rand -base64 48)
docker compose up --build
curl localhost:8497/healthz
```

Le service seul, sans Postgres (dépôts en mémoire, perdus à l'arrêt, refusé hors `dev`) :

```sh
VIAFORM_CLOUD_TOKEN_SECRET=$(openssl rand -base64 48) go run ./cmd/viaform-cloud
```

## Tests

```sh
go vet ./...
go test ./...
```

Les tests unitaires (auth, rôles, refs CAS, déduplication, paquets, enveloppes) et le scénario de
bout en bout HTTP tournent contre les dépôts en mémoire. Le même contrat de dépôts
(`internal/store/storetest`) tourne contre Postgres si la base de test est fournie :

```sh
docker compose up -d db
VIAFORM_CLOUD_TEST_DATABASE_URL='postgres://viaform:viaform-dev@127.0.0.1:55497/viaform?sslmode=disable' \
  go test ./internal/store/pgstore/
```

Chaque test crée son propre schéma et le supprime ensuite.

## Configuration

| Variable | Défaut | Rôle |
|---|---|---|
| `VIAFORM_CLOUD_TOKEN_SECRET` | aucun, requis | secret HMAC des jetons d'accès, 32 octets au moins |
| `VIAFORM_CLOUD_DATABASE_URL` | vide (mémoire, dev seulement) | URL Postgres |
| `VIAFORM_CLOUD_ENV` | `dev` | `dev`, `staging`, `prod` |
| `VIAFORM_CLOUD_ADDR` | `:8080` | adresse d'écoute |
| `VIAFORM_CLOUD_VERSION` | `dev` | version affichée dans les journaux |
| `VIAFORM_CLOUD_BLOB_BACKEND` | `fs` | `fs` ou `azure` |
| `VIAFORM_CLOUD_BLOB_DIR` | `./data/blobs` | dossier du backend `fs` |
| `VIAFORM_CLOUD_AZURE_BLOB_URL` | | `https://<compte>.blob.core.windows.net` |
| `VIAFORM_CLOUD_AZURE_CONTAINER` | | conteneur des objets |
| `VIAFORM_CLOUD_ACCESS_TTL` | `15m` | durée des jetons d'accès |
| `VIAFORM_CLOUD_REFRESH_TTL` | `720h` | durée des jetons de rafraîchissement |
| `VIAFORM_CLOUD_INVITE_TTL` | `168h` | durée des invitations |
| `VIAFORM_CLOUD_MAX_OBJECT_BYTES` | 64 Mio | taille maximale d'un objet |
| `VIAFORM_CLOUD_MAX_PACK_BYTES` | 1 Gio | taille maximale d'un paquet |
| `VIAFORM_CLOUD_MAX_LEARN_BYTES` | 16 Mio | taille maximale d'un lot d'apprentissage |
| `VIAFORM_CLOUD_MAX_MEASURE_BYTES` | 16 Mio | taille maximale d'un lot de mesures |
| `LOG_LEVEL`, `LOG_FORMAT` | `info`, auto | lus par `internal/logging` |

## Ce qui reste pour la production Azure

Rien n'est déployé et aucune ressource Azure n'a été créée. Sur le modèle de la VM Soma News
(une base par produit, noms opaques) :

1. VM dédiée (ou cellule existante) dans le groupe de ressources du produit, Postgres 17 en
   conteneur sur `127.0.0.1`, disque de données, base et rôle `viaform` propres à ce produit.
2. Compte de stockage et conteneur des objets ; identité managée de la VM avec le rôle
   Storage Blob Data Contributor sur ce conteneur (aucune clé à configurer, `DefaultAzureCredential`).
3. Binaire Linux (`GOOS=linux GOARCH=amd64 CGO_ENABLED=0 go build ./cmd/viaform-cloud`) ou image
   Docker, unité systemd, fichier d'environnement root-only avec `VIAFORM_CLOUD_TOKEN_SECRET` et
   l'URL de la base ; `VIAFORM_CLOUD_ENV=prod`, `VIAFORM_CLOUD_BLOB_BACKEND=azure`.
4. Caddy devant le service (TLS Let's Encrypt), nom DNS sous somalabs.me, NSG limité à 80/443 et
   SSH depuis l'IP du propriétaire.
5. Sauvegarde quotidienne `pg_dump` vers Blob (même recette que `news-backup.timer`), suppression
   douce activée sur le conteneur des objets.
6. Avant d'ouvrir au public :
   - limitation de débit sur `/v1/auth/*` (par IP et par compte) ; pour l'instant seul le nombre
     de calculs argon2 simultanés est borné ;
   - envoi des invitations par e-mail (le jeton est aujourd'hui rendu à l'owner) ;
   - vérification de l'adresse e-mail et réinitialisation du mot de passe ;
   - rotation du secret des jetons (accepter l'ancien et le nouveau pendant la bascule) ;
   - nettoyage périodique des jetons de rafraîchissement expirés et des invitations ;
   - quotas de stockage par équipe et facturation ;
   - texte de consentement de l'apprentissage et des mesures relu (P-D9) et procédure de retrait
     des données d'un utilisateur ;
   - passkeys (WebAuthn) comme second identifiant.
7. Vérifier `blob.Azure` contre un vrai compte : il compile mais n'est pas exécuté par les tests.
