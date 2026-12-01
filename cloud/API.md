# ViaForm cloud API

HTTP JSON API, version 1. All paths start with `/v1` except `/healthz`.

## Conventions

- Bodies are JSON (`Content-Type: application/json`) except history packs, which use
  `application/x-viaform-pack` (format below). JSON bodies are capped at 2 MiB.
- Authenticated routes need `Authorization: Bearer <access_token>`.
- Every response carries `X-Request-Id` (an incoming valid one is reused).
- Ids (users, teams, projects, invites) are opaque 32-character hex strings.
- Times are RFC 3339 in UTC.
- Errors share one shape:

```json
{"error": "invalid", "message": "password must be at least 10 characters"}
```

| Status | `error` | When |
|---|---|---|
| 400 | `invalid` | Malformed body, id, name, pack, learning or measurement record. `message` says what. |
| 401 | `unauthorized` | Missing, expired or bad token; wrong email or password. |
| 403 | `forbidden` | Member of the team, but the role is too low. |
| 404 | `not_found` | Absent, or not visible to you (non-members get 404, never 403). |
| 409 | `conflict`, `email_taken`, `last_owner`, `ref_conflict` | See each route. |
| 413 | `too_large` | Body over the configured limit. |
| 500 | `internal` | Server fault, logged with the request id. |

Roles, from most to least: `owner` > `editor` > `viewer`. A higher role can do everything a
lower one can.

| Action | viewer | editor | owner |
|---|---|---|---|
| Read team, members, projects, refs, objects | yes | yes | yes |
| Create project, push objects, move refs | | yes | yes |
| Invite, change roles, remove others | | | yes |
| Leave the team | yes | yes | yes (unless last owner) |

## Health

### `GET /healthz`

`200 {"status":"ok"}`, or `503 {"status":"degraded","database":"down"}` when Postgres does not
answer within 2 s. No auth.

## Accounts

### `POST /v1/auth/register`

```json
{"email": "ada@example.com", "password": "at least 10 chars", "name": "Ada"}
```

`201` with a token pair (below). `409 email_taken` if the address exists (compared without case).
Passwords: 10 characters to 256 bytes. Hashed with argon2id.

Token pair, returned by register, login and refresh:

```json
{
  "access_token": "eyJ...",
  "token_type": "Bearer",
  "access_expires_at": "2026-11-27T12:15:00Z",
  "refresh_token": "vfr_...",
  "refresh_expires_at": "2026-12-27T12:00:00Z",
  "user": {"id": "…", "email": "ada@example.com", "name": "Ada", "created_at": "…"}
}
```

Access tokens live 15 minutes by default (`VIAFORM_CLOUD_ACCESS_TTL`), refresh tokens 30 days
(`VIAFORM_CLOUD_REFRESH_TTL`).

### `POST /v1/auth/login`

`{"email": "...", "password": "..."}`. `200` token pair, `401` for any failure (unknown email and
wrong password look the same).

### `POST /v1/auth/refresh`

`{"refresh_token": "vfr_..."}`. `200` with a new pair; the old refresh token is revoked. Presenting
a refresh token that was already used revokes every token of that sign-in (it leaked) and returns
`401`: the client must sign in again.

### `POST /v1/auth/logout`

`{"refresh_token": "vfr_..."}`. `204`. Revokes that sign-in. Access tokens already issued stay
valid until they expire.

### `GET /v1/me`

`200 {"user": {...}, "teams": [{"id", "name", "role", "created_at"}]}`.

## Teams

### `POST /v1/teams`

`{"name": "Lab"}` (1 to 100 characters). `201 {"id","name","role":"owner","created_at"}`. The
creator is the first owner.

### `GET /v1/teams`

`200 {"teams": [...]}`, the teams you belong to, with your role.

### `GET /v1/teams/{team}`

`200` team with your role.

### `GET /v1/teams/{team}/members`

`200 {"members": [{"user_id","email","name","role","joined_at"}]}`.

### `POST /v1/teams/{team}/invites` (owner)

`{"email": "bob@example.com", "role": "editor"}`.
`201 {"id","team_id","email","role","expires_at","token":"vfi_..."}`. The token is shown once and
only its hash is stored; deliver it to the invitee (email sending is not part of the service yet).
Invites expire after 7 days (`VIAFORM_CLOUD_INVITE_TTL`).

### `POST /v1/invites/accept`

`{"token": "vfi_..."}`. `200` team with the granted role. The signed-in account's email must be
the invited one (`403` otherwise). Used, expired or unknown tokens give `404`. Already a member:
`409 conflict`.

### `PUT /v1/teams/{team}/members/{user}` (owner)

`{"role": "viewer"}`. `204`. `409 last_owner` if it would leave the team without an owner.

### `DELETE /v1/teams/{team}/members/{user}`

`204`. Owners remove anyone; any member may remove themselves. `409 last_owner` for the last owner.

## Projects

### `POST /v1/teams/{team}/projects` (editor)

`{"name": "Gripper"}`. `201 {"id","team_id","name","created_at"}`. `409 conflict` if the team has a
project with that name (without case).

### `GET /v1/teams/{team}/projects`

`200 {"projects": [...]}`.

### `GET /v1/projects/{project}`

`200` project with your `role`.

## History objects

The cloud stores history objects (blobs, trees, commits of the `history` crate) as opaque bytes.
It never parses them.

**Object ids**: the SHA-256 of the object's encoded bytes, as 64 lowercase hex digits, exactly the
`ObjectId` of the `history` crate (`history/src/id.rs`). No prefix, no other algorithm. The cloud
computes the id of every pushed object from its bytes, so an object can never claim another
address. Objects are stored per team (`teams/<team_id>/objects/<id>` in blob storage).

**Deduplication**: an object is written once per team. Pushing it again, from the same project or
another project of the team, only links it.

**Pack format** (`application/x-viaform-pack`), used to push and fetch. It is the pack of the
`history` crate (`Pack::encode` and `Pack::decode` in `history/src/sync.rs`), one format for both
sides:

```
"viaform.history/1 pack\n"     header (a newer version is refused: update ViaForm)
refs_len  u64 big-endian
refs      refs_len bytes: JSON object, full ref name to object id,
          {"refs/heads/main": "<64 hex>", "refs/tags/v1": "<64 hex>"}
          (compact, keys sorted; {} when empty)
count     u64 big-endian
repeat count times:
  size    u64 big-endian
  data    size bytes, one encoded object
sum       32 bytes: SHA-256 of everything above
```

Objects carry no id: the reader hashes `data`. Ref names follow the `history` crate:
`refs/heads/` or `refs/tags/`, then letters, digits, `-`, `_`, `.` and `/`. A pack whose
checksum is missing or wrong is truncated or damaged and must be discarded; trailing bytes after
the checksum are refused.

The refs block of a **pushed** pack is checked but not applied: refs move only through
`PUT .../refs/{name}` (compare-and-swap), using the same full names (`refs/heads/main`).
A **fetched** pack always carries `{}` as refs; read them with `GET .../refs`. The `history` crate
receives such a pack as objects only (`Store::receive_pack`), then applies the refs it read.

`cloud/testdata` holds packs written by each side and read by the other
(`history/tests/cloud_interop.rs`, `internal/pack` and `internal/app` tests).

Limits: one object at most 64 MiB (`VIAFORM_CLOUD_MAX_OBJECT_BYTES`, `400` above), one pack at
most 1 GiB (`VIAFORM_CLOUD_MAX_PACK_BYTES`, `413` above), refs block at most 1 MiB.

### `POST /v1/projects/{project}/objects/missing` (viewer)

`{"ids": ["<64 hex>", …]}` (at most 10 000). `200 {"missing": [...]}`: the ids, in request order
and without repeats, that the project does not hold. Call it before a push to send only those.

### `POST /v1/projects/{project}/objects` (editor)

Body: a pack. Objects are written to blob storage as they arrive; they are linked to the project
only once the whole pack is read and its checksum verified, so a damaged or failed push links
nothing; retrying the same pack is safe.

`200 {"received": 3, "stored": 2, "deduplicated": 1, "linked": 2}`:
`received` objects in the pack, `stored` written to blob storage, `deduplicated` already held by
the team or repeated in the pack, `linked` newly added to this project.

### `POST /v1/projects/{project}/objects/fetch` (viewer)

`{"ids": [...]}` (at most 10 000). `200` with a pack of those objects, in request order, repeats
sent once, refs `{}`. `404` if any id is not in the project (checked before the first byte is sent).

### `GET /v1/projects/{project}/objects/{id}` (viewer)

`200 application/octet-stream`, the raw bytes. Cacheable forever (`immutable`), since an id names
fixed content.

## Refs

A ref is a name (`main`, `heads/feature-x`, `tags/v1`) pointing at an object id. Names: 1 to 200
characters of `[A-Za-z0-9._/-]`, starting with a letter or digit, no `..`, no `//`, no trailing
`/` or `.`.

### `GET /v1/projects/{project}/refs` (viewer)

`200 {"refs": [{"name","target","updated_at","updated_by"}]}`, sorted by name.

### `GET /v1/projects/{project}/refs/{name}` (viewer)

`200` one ref, `404` if absent. `{name}` may contain slashes.

### `PUT /v1/projects/{project}/refs/{name}` (editor)

Compare-and-swap:

```json
{"old": "<64 hex: value you last saw, or empty if the ref must not exist>",
 "new": "<64 hex: new target, or empty to delete>"}
```

- `old: ""` creates the ref and fails if it exists.
- `new: ""` deletes the ref if it still points at `old` (`204`).
- `new` must be an object the project already holds (`400` otherwise: push first).
- Success: `200` with the ref.
- Someone moved it first: `409 {"error":"ref_conflict","current":"<value now, empty if absent>"}`.
  Fetch, merge, retry with `old` set to `current`.

## Learning records

### `POST /v1/learn/records` (any signed-in user)

Shareable learning records, schema `viaform.learn/1`, pooled for the common model. The body is
exactly what the `learn` crate emits (`ExportBatch`, `learn::batches`, `learn/src/export.rs`):
one wire form for both sides. The cloud reads only the envelope; every other field is stored as
sent.

```json
{
  "schema": "viaform.learn/1",
  "learn_version": "0.1.0",
  "created_at_ms": 1795780900000,
  "records": [
    {
      "schema": "viaform.learn/1",
      "id": "afa8222c4108975076b02bbec97af072",
      "consent": {"granted": true, "notice_id": "learn-notice-2026-11-27",
                  "notice_sha256": "c0a9f038c9eca66a415ac0bb164959f527786d26633cac4ef3c09c8fc81eafed"},
      "created_at_ms": 1795780800000,
      "engine_version": "0.2.0",
      "brief": {}, "settings": {}, "smoothing": {}, "result": {},
      "geometry": {"fingerprint": "…", "triangles": 0, "vertices": 0},
      "notes": [], "verdict": {}, "measure_id": null
    }
  ]
}
```

`consent.notice_id` names the collection notice the user was shown and `consent.notice_sha256` is
the SHA-256 of its text, both copied from the crate's local consent
(`Consent::Pooled { notice_id, notice_sha256 }`). The notice text stays on the device
(`learn/src/notice.rs`); the cloud knows each notice by id and hash (`KnownNotices` in
`cloud/internal/learn`). Local-only records never leave the device.
`learn_version` and `created_at_ms` of the batch are ignored.

Envelope rules, each checked per record (the whole batch is refused at the first bad one, and
`message` names it, for example `record 3: consent.granted must be true`):

- batch and record `schema` are exactly `viaform.learn/1`;
- `id` matches `[A-Za-z0-9._:-]{1,128}`, unique within the batch;
- `consent` is an object with `granted: true`, a `notice_id` that is present, at most 64 bytes,
  matches `[a-z0-9._-]+` and is a known notice, and the `notice_sha256` registered for that id.

A consent refusal is never a silent drop: the batch gets `400` with a message such as
`record 0: consent.notice_id is longer than 64 bytes (send the notice id, not its text)` or
`record 2: consent.notice_id "learn-notice-1999-01-01" is not a known notice`, and the service
logs one `learn_consent_rejected` line (info) with `record_index` and a `reason` code
(`consent_missing`, `consent_not_granted`, `notice_id_missing`, `notice_id_too_long`,
`notice_id_malformed`, `notice_id_unknown`, `notice_sha256_mismatch`).

1 to 1000 records per batch, body at most 16 MiB (`VIAFORM_CLOUD_MAX_LEARN_BYTES`).
`cloud/testdata/learn-export.json` is written by the `learn` crate and must pass this validator.

`200 {"received": 10, "stored": 9, "duplicates": 1}`. A record id already sent by the same user is
skipped, so a client can resend a batch after a timeout.

## Measurement records

### `POST /v1/measure/records` (any signed-in user)

Shareable measurement records, schema `viaform.measure/1` (the `measure` crate), pooled for the
common model. Each record is exactly the JSON of `MeasureRecord::shareable()`; the batch is what
`measure::share_batches` emits. The cloud reads only the envelope; every other field is stored as
sent.

```json
{
  "schema": "viaform.measure/1",
  "records": [
    {
      "schema": "viaform.measure/1",
      "id": "0f5c2b8e-6a1d-4f3e-9b2a-1c7d8e9f0a11",
      "kind": "scan",
      "created_utc": "2026-11-20T09:10:00Z",
      "consent": {"shared_model": true, "notice_version": "2026-11-27",
                  "accepted_utc": "2026-11-20T09:12:00Z"},
      "...": "the rest of the record, as shareable() left it"
    }
  ]
}
```

Envelope rules, each checked per record (the whole batch is refused at the first bad one, and
`message` names it, for example `record 0: consent.shared_model must be true`):

- batch and record `schema` are exactly `viaform.measure/1`;
- `id` matches `[A-Za-z0-9._:-]{1,128}`, unique within the batch;
- `kind` matches `[a-z][a-z0-9_]{0,63}` (`scan`, `modal_test`, `deflection_test`, `inspection`,
  `sensor_stream`);
- `consent` has `shared_model: true`, a non-empty `notice_version` (at most 64 characters) and an
  RFC 3339 `accepted_utc`;
- no top-level `operator` or `notes`: `shareable()` always removes them, a record that still has
  them did not go through it.

1 to 1000 records per batch, body at most 16 MiB (`VIAFORM_CLOUD_MAX_MEASURE_BYTES`).
`cloud/testdata/measure-share.json` is written by the `measure` crate and must pass this validator.

`200 {"received": 5, "stored": 4, "duplicates": 1}`. A record id already sent by the same user is
skipped (measurement ids live apart from learning ids).
