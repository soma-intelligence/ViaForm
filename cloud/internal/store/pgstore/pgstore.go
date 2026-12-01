// Package pgstore is the Postgres implementation of store.Store.
package pgstore

import (
	"context"
	"errors"
	"fmt"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/store"
)

// Store wraps a pgx pool.
type Store struct {
	pool *pgxpool.Pool
}

var _ store.Store = (*Store)(nil)

// Open connects and pings. It does not migrate; call Migrate.
func Open(ctx context.Context, url string) (*Store, error) {
	pool, err := pgxpool.New(ctx, url)
	if err != nil {
		return nil, fmt.Errorf("open pool: %w", err)
	}
	if err := pool.Ping(ctx); err != nil {
		pool.Close()
		return nil, fmt.Errorf("ping: %w", err)
	}
	return &Store{pool: pool}, nil
}

// Pool exposes the pool, for Migrate and tests.
func (s *Store) Pool() *pgxpool.Pool { return s.pool }

func (s *Store) Ping(ctx context.Context) error { return s.pool.Ping(ctx) }
func (s *Store) Close()                         { s.pool.Close() }

func isUnique(err error) bool {
	var pg *pgconn.PgError
	return errors.As(err, &pg) && pg.Code == "23505"
}

func notFound(err error) error {
	if errors.Is(err, pgx.ErrNoRows) {
		return domain.ErrNotFound
	}
	return err
}

// inTx runs fn in a transaction and commits when it returns nil.
func (s *Store) inTx(ctx context.Context, fn func(pgx.Tx) error) error {
	tx, err := s.pool.Begin(ctx)
	if err != nil {
		return fmt.Errorf("begin: %w", err)
	}
	defer func() { _ = tx.Rollback(context.WithoutCancel(ctx)) }()
	if err := fn(tx); err != nil {
		return err
	}
	if err := tx.Commit(ctx); err != nil {
		return fmt.Errorf("commit: %w", err)
	}
	return nil
}

// Users

func (s *Store) CreateUser(ctx context.Context, u domain.User, hash string) error {
	return s.inTx(ctx, func(tx pgx.Tx) error {
		if _, err := tx.Exec(ctx, `INSERT INTO users (id, email, name, created_at) VALUES ($1, $2, $3, $4)`,
			u.ID, u.Email, u.Name, u.CreatedAt); err != nil {
			if isUnique(err) {
				return domain.ErrConflict
			}
			return fmt.Errorf("insert user: %w", err)
		}
		if _, err := tx.Exec(ctx, `INSERT INTO credentials (id, user_id, kind, secret_hash, created_at) VALUES ($1, $2, $3, $4, $5)`,
			domain.NewID(), u.ID, string(domain.CredentialPassword), hash, u.CreatedAt); err != nil {
			return fmt.Errorf("insert credential: %w", err)
		}
		return nil
	})
}

func (s *Store) UserByEmail(ctx context.Context, email string) (domain.User, string, error) {
	var u domain.User
	var hash string
	err := s.pool.QueryRow(ctx, `SELECT u.id, u.email, u.name, u.created_at, c.secret_hash
		FROM users u JOIN credentials c ON c.user_id = u.id AND c.kind = 'password'
		WHERE lower(u.email) = lower($1)`, email).Scan(&u.ID, &u.Email, &u.Name, &u.CreatedAt, &hash)
	if err != nil {
		return domain.User{}, "", notFound(err)
	}
	return u, hash, nil
}

func (s *Store) UserByID(ctx context.Context, id string) (domain.User, error) {
	var u domain.User
	err := s.pool.QueryRow(ctx, `SELECT id, email, name, created_at FROM users WHERE id = $1`, id).
		Scan(&u.ID, &u.Email, &u.Name, &u.CreatedAt)
	if err != nil {
		return domain.User{}, notFound(err)
	}
	return u, nil
}

// Sessions

func (s *Store) CreateRefresh(ctx context.Context, t domain.RefreshToken) error {
	_, err := s.pool.Exec(ctx, `INSERT INTO refresh_tokens (id, user_id, family_id, token_hash, expires_at, created_at)
		VALUES ($1, $2, $3, $4, $5, $6)`, t.ID, t.UserID, t.FamilyID, t.Hash, t.ExpiresAt, t.CreatedAt)
	if err != nil {
		return fmt.Errorf("insert refresh token: %w", err)
	}
	return nil
}

func (s *Store) RefreshByHash(ctx context.Context, hash string) (domain.RefreshToken, error) {
	var t domain.RefreshToken
	err := s.pool.QueryRow(ctx, `SELECT id, user_id, family_id, token_hash, expires_at, revoked_at, created_at
		FROM refresh_tokens WHERE token_hash = $1`, hash).
		Scan(&t.ID, &t.UserID, &t.FamilyID, &t.Hash, &t.ExpiresAt, &t.RevokedAt, &t.CreatedAt)
	if err != nil {
		return domain.RefreshToken{}, notFound(err)
	}
	return t, nil
}

func (s *Store) RotateRefresh(ctx context.Context, oldID string, next domain.RefreshToken, now time.Time) error {
	return s.inTx(ctx, func(tx pgx.Tx) error {
		tag, err := tx.Exec(ctx, `UPDATE refresh_tokens SET revoked_at = $2 WHERE id = $1 AND revoked_at IS NULL`, oldID, now)
		if err != nil {
			return fmt.Errorf("revoke old refresh token: %w", err)
		}
		if tag.RowsAffected() == 0 {
			return domain.ErrConflict
		}
		if _, err := tx.Exec(ctx, `INSERT INTO refresh_tokens (id, user_id, family_id, token_hash, expires_at, created_at)
			VALUES ($1, $2, $3, $4, $5, $6)`, next.ID, next.UserID, next.FamilyID, next.Hash, next.ExpiresAt, next.CreatedAt); err != nil {
			return fmt.Errorf("insert refresh token: %w", err)
		}
		return nil
	})
}

func (s *Store) RevokeRefresh(ctx context.Context, id string, now time.Time) error {
	if _, err := s.pool.Exec(ctx, `UPDATE refresh_tokens SET revoked_at = $2 WHERE id = $1 AND revoked_at IS NULL`, id, now); err != nil {
		return fmt.Errorf("revoke refresh token: %w", err)
	}
	return nil
}

func (s *Store) RevokeFamily(ctx context.Context, family string, now time.Time) error {
	if _, err := s.pool.Exec(ctx, `UPDATE refresh_tokens SET revoked_at = $2 WHERE family_id = $1 AND revoked_at IS NULL`, family, now); err != nil {
		return fmt.Errorf("revoke refresh family: %w", err)
	}
	return nil
}

// Teams

func (s *Store) CreateTeam(ctx context.Context, t domain.Team, ownerID string, now time.Time) error {
	return s.inTx(ctx, func(tx pgx.Tx) error {
		if _, err := tx.Exec(ctx, `INSERT INTO teams (id, name, created_at) VALUES ($1, $2, $3)`, t.ID, t.Name, t.CreatedAt); err != nil {
			return fmt.Errorf("insert team: %w", err)
		}
		if _, err := tx.Exec(ctx, `INSERT INTO team_members (team_id, user_id, role, joined_at) VALUES ($1, $2, 'owner', $3)`,
			t.ID, ownerID, now); err != nil {
			return fmt.Errorf("insert owner: %w", err)
		}
		return nil
	})
}

func (s *Store) TeamByID(ctx context.Context, id string) (domain.Team, error) {
	var t domain.Team
	if err := s.pool.QueryRow(ctx, `SELECT id, name, created_at FROM teams WHERE id = $1`, id).Scan(&t.ID, &t.Name, &t.CreatedAt); err != nil {
		return domain.Team{}, notFound(err)
	}
	return t, nil
}

func (s *Store) TeamsForUser(ctx context.Context, userID string) ([]domain.TeamWithRole, error) {
	rows, err := s.pool.Query(ctx, `SELECT t.id, t.name, t.created_at, m.role
		FROM teams t JOIN team_members m ON m.team_id = t.id WHERE m.user_id = $1 ORDER BY t.created_at, t.id`, userID)
	if err != nil {
		return nil, fmt.Errorf("list teams: %w", err)
	}
	defer rows.Close()
	out := []domain.TeamWithRole{}
	for rows.Next() {
		var t domain.TeamWithRole
		var role string
		if err := rows.Scan(&t.ID, &t.Name, &t.CreatedAt, &role); err != nil {
			return nil, fmt.Errorf("scan team: %w", err)
		}
		t.Role = domain.Role(role)
		out = append(out, t)
	}
	return out, rows.Err()
}

const memberCols = `m.team_id, m.user_id, u.email, u.name, m.role, m.joined_at`

func scanMember(row pgx.Row) (domain.Membership, error) {
	var m domain.Membership
	var role string
	if err := row.Scan(&m.TeamID, &m.UserID, &m.Email, &m.Name, &role, &m.JoinedAt); err != nil {
		return domain.Membership{}, err
	}
	m.Role = domain.Role(role)
	return m, nil
}

func (s *Store) Membership(ctx context.Context, teamID, userID string) (domain.Membership, error) {
	m, err := scanMember(s.pool.QueryRow(ctx, `SELECT `+memberCols+`
		FROM team_members m JOIN users u ON u.id = m.user_id WHERE m.team_id = $1 AND m.user_id = $2`, teamID, userID))
	if err != nil {
		return domain.Membership{}, notFound(err)
	}
	return m, nil
}

func (s *Store) Members(ctx context.Context, teamID string) ([]domain.Membership, error) {
	rows, err := s.pool.Query(ctx, `SELECT `+memberCols+`
		FROM team_members m JOIN users u ON u.id = m.user_id WHERE m.team_id = $1 ORDER BY u.email`, teamID)
	if err != nil {
		return nil, fmt.Errorf("list members: %w", err)
	}
	defer rows.Close()
	out := []domain.Membership{}
	for rows.Next() {
		m, err := scanMember(rows)
		if err != nil {
			return nil, fmt.Errorf("scan member: %w", err)
		}
		out = append(out, m)
	}
	return out, rows.Err()
}

// lockOwners locks the team row so two concurrent demotions cannot both see
// two owners, then returns the current role of userID and the owner count.
func lockOwners(ctx context.Context, tx pgx.Tx, teamID, userID string) (domain.Role, int, error) {
	if _, err := tx.Exec(ctx, `SELECT 1 FROM teams WHERE id = $1 FOR UPDATE`, teamID); err != nil {
		return "", 0, fmt.Errorf("lock team: %w", err)
	}
	var role string
	if err := tx.QueryRow(ctx, `SELECT role FROM team_members WHERE team_id = $1 AND user_id = $2`, teamID, userID).Scan(&role); err != nil {
		return "", 0, notFound(err)
	}
	var owners int
	if err := tx.QueryRow(ctx, `SELECT count(*) FROM team_members WHERE team_id = $1 AND role = 'owner'`, teamID).Scan(&owners); err != nil {
		return "", 0, fmt.Errorf("count owners: %w", err)
	}
	return domain.Role(role), owners, nil
}

func (s *Store) SetRole(ctx context.Context, teamID, userID string, role domain.Role) error {
	return s.inTx(ctx, func(tx pgx.Tx) error {
		cur, owners, err := lockOwners(ctx, tx, teamID, userID)
		if err != nil {
			return err
		}
		if cur == domain.RoleOwner && role != domain.RoleOwner && owners <= 1 {
			return domain.ErrLastOwner
		}
		if _, err := tx.Exec(ctx, `UPDATE team_members SET role = $3 WHERE team_id = $1 AND user_id = $2`, teamID, userID, string(role)); err != nil {
			return fmt.Errorf("update role: %w", err)
		}
		return nil
	})
}

func (s *Store) RemoveMember(ctx context.Context, teamID, userID string) error {
	return s.inTx(ctx, func(tx pgx.Tx) error {
		cur, owners, err := lockOwners(ctx, tx, teamID, userID)
		if err != nil {
			return err
		}
		if cur == domain.RoleOwner && owners <= 1 {
			return domain.ErrLastOwner
		}
		if _, err := tx.Exec(ctx, `DELETE FROM team_members WHERE team_id = $1 AND user_id = $2`, teamID, userID); err != nil {
			return fmt.Errorf("delete member: %w", err)
		}
		return nil
	})
}

func (s *Store) CreateInvite(ctx context.Context, inv domain.Invite) error {
	_, err := s.pool.Exec(ctx, `INSERT INTO team_invites (id, team_id, email, role, token_hash, invited_by, expires_at, created_at)
		VALUES ($1, $2, $3, $4, $5, $6, $7, $8)`,
		inv.ID, inv.TeamID, inv.Email, string(inv.Role), inv.Hash, inv.InvitedBy, inv.ExpiresAt, inv.CreatedAt)
	if err != nil {
		return fmt.Errorf("insert invite: %w", err)
	}
	return nil
}

func (s *Store) InviteByHash(ctx context.Context, hash string) (domain.Invite, error) {
	var inv domain.Invite
	var role string
	err := s.pool.QueryRow(ctx, `SELECT id, team_id, email, role, token_hash, invited_by, expires_at, accepted_at, created_at
		FROM team_invites WHERE token_hash = $1`, hash).
		Scan(&inv.ID, &inv.TeamID, &inv.Email, &role, &inv.Hash, &inv.InvitedBy, &inv.ExpiresAt, &inv.AcceptedAt, &inv.CreatedAt)
	if err != nil {
		return domain.Invite{}, notFound(err)
	}
	inv.Role = domain.Role(role)
	return inv, nil
}

func (s *Store) AcceptInvite(ctx context.Context, inviteID, userID string, now time.Time) error {
	return s.inTx(ctx, func(tx pgx.Tx) error {
		var teamID, role string
		err := tx.QueryRow(ctx, `UPDATE team_invites SET accepted_at = $2 WHERE id = $1 AND accepted_at IS NULL
			RETURNING team_id, role`, inviteID, now).Scan(&teamID, &role)
		if errors.Is(err, pgx.ErrNoRows) {
			return domain.ErrConflict
		}
		if err != nil {
			return fmt.Errorf("mark invite: %w", err)
		}
		if _, err := tx.Exec(ctx, `INSERT INTO team_members (team_id, user_id, role, joined_at) VALUES ($1, $2, $3, $4)`,
			teamID, userID, role, now); err != nil {
			if isUnique(err) {
				return domain.ErrConflict
			}
			return fmt.Errorf("insert member: %w", err)
		}
		return nil
	})
}

// Projects

func (s *Store) CreateProject(ctx context.Context, p domain.Project) error {
	_, err := s.pool.Exec(ctx, `INSERT INTO projects (id, team_id, name, created_at) VALUES ($1, $2, $3, $4)`,
		p.ID, p.TeamID, p.Name, p.CreatedAt)
	if err != nil {
		if isUnique(err) {
			return domain.ErrConflict
		}
		return fmt.Errorf("insert project: %w", err)
	}
	return nil
}

func (s *Store) ProjectByID(ctx context.Context, id string) (domain.Project, error) {
	var p domain.Project
	if err := s.pool.QueryRow(ctx, `SELECT id, team_id, name, created_at FROM projects WHERE id = $1`, id).
		Scan(&p.ID, &p.TeamID, &p.Name, &p.CreatedAt); err != nil {
		return domain.Project{}, notFound(err)
	}
	return p, nil
}

func (s *Store) ProjectsForTeam(ctx context.Context, teamID string) ([]domain.Project, error) {
	rows, err := s.pool.Query(ctx, `SELECT id, team_id, name, created_at FROM projects WHERE team_id = $1 ORDER BY name`, teamID)
	if err != nil {
		return nil, fmt.Errorf("list projects: %w", err)
	}
	defer rows.Close()
	out := []domain.Project{}
	for rows.Next() {
		var p domain.Project
		if err := rows.Scan(&p.ID, &p.TeamID, &p.Name, &p.CreatedAt); err != nil {
			return nil, fmt.Errorf("scan project: %w", err)
		}
		out = append(out, p)
	}
	return out, rows.Err()
}

func (s *Store) HasObjects(ctx context.Context, projectID string, ids []string) (map[string]bool, error) {
	out := map[string]bool{}
	if len(ids) == 0 {
		return out, nil
	}
	rows, err := s.pool.Query(ctx, `SELECT object_id FROM project_objects WHERE project_id = $1 AND object_id = ANY($2)`, projectID, ids)
	if err != nil {
		return nil, fmt.Errorf("query objects: %w", err)
	}
	defer rows.Close()
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			return nil, fmt.Errorf("scan object: %w", err)
		}
		out[id] = true
	}
	return out, rows.Err()
}

func (s *Store) LinkObjects(ctx context.Context, projectID string, objs []domain.ObjectMeta, now time.Time) (int, error) {
	if len(objs) == 0 {
		return 0, nil
	}
	ids := make([]string, len(objs))
	sizes := make([]int64, len(objs))
	for i, o := range objs {
		ids[i], sizes[i] = o.ID, o.SizeBytes
	}
	tag, err := s.pool.Exec(ctx, `INSERT INTO project_objects (project_id, object_id, size_bytes, created_at)
		SELECT $1, o.id, o.size, $4 FROM unnest($2::text[], $3::bigint[]) AS o(id, size)
		ON CONFLICT (project_id, object_id) DO NOTHING`, projectID, ids, sizes, now)
	if err != nil {
		return 0, fmt.Errorf("link objects: %w", err)
	}
	return int(tag.RowsAffected()), nil
}

func (s *Store) ListRefs(ctx context.Context, projectID string) ([]domain.Ref, error) {
	rows, err := s.pool.Query(ctx, `SELECT name, target, updated_at, updated_by FROM refs WHERE project_id = $1 ORDER BY name`, projectID)
	if err != nil {
		return nil, fmt.Errorf("list refs: %w", err)
	}
	defer rows.Close()
	out := []domain.Ref{}
	for rows.Next() {
		var r domain.Ref
		if err := rows.Scan(&r.Name, &r.Target, &r.UpdatedAt, &r.UpdatedBy); err != nil {
			return nil, fmt.Errorf("scan ref: %w", err)
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

func (s *Store) GetRef(ctx context.Context, projectID, name string) (domain.Ref, error) {
	var r domain.Ref
	if err := s.pool.QueryRow(ctx, `SELECT name, target, updated_at, updated_by FROM refs WHERE project_id = $1 AND name = $2`,
		projectID, name).Scan(&r.Name, &r.Target, &r.UpdatedAt, &r.UpdatedBy); err != nil {
		return domain.Ref{}, notFound(err)
	}
	return r, nil
}

func (s *Store) CASRef(ctx context.Context, projectID, name, old, next, userID string, now time.Time) error {
	var tag pgconn.CommandTag
	var err error
	switch {
	case old == "" && next == "":
		// Asserting absence without writing: succeed only if the ref is absent.
		tag, err = s.pool.Exec(ctx, `SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM refs WHERE project_id = $1 AND name = $2)`, projectID, name)
	case old == "":
		tag, err = s.pool.Exec(ctx, `INSERT INTO refs (project_id, name, target, updated_by, updated_at) VALUES ($1, $2, $3, $4, $5)
			ON CONFLICT (project_id, name) DO NOTHING`, projectID, name, next, userID, now)
	case next == "":
		tag, err = s.pool.Exec(ctx, `DELETE FROM refs WHERE project_id = $1 AND name = $2 AND target = $3`, projectID, name, old)
	default:
		tag, err = s.pool.Exec(ctx, `UPDATE refs SET target = $4, updated_by = $5, updated_at = $6
			WHERE project_id = $1 AND name = $2 AND target = $3`, projectID, name, old, next, userID, now)
	}
	if err != nil {
		return fmt.Errorf("cas ref: %w", err)
	}
	if tag.RowsAffected() == 1 {
		return nil
	}
	cur, err := s.GetRef(ctx, projectID, name)
	switch {
	case errors.Is(err, domain.ErrNotFound):
		return &domain.RefConflictError{Current: ""}
	case err != nil:
		return fmt.Errorf("read ref after conflict: %w", err)
	}
	return &domain.RefConflictError{Current: cur.Target}
}

func (s *Store) InsertLearnRecords(ctx context.Context, recs []domain.LearnRecord) (int, error) {
	if len(recs) == 0 {
		return 0, nil
	}
	batch := &pgx.Batch{}
	for _, r := range recs {
		batch.Queue(`INSERT INTO learn_records (user_id, record_id, schema, consent_version, payload, received_at)
			VALUES ($1, $2, $3, $4, $5::jsonb, $6) ON CONFLICT (user_id, record_id) DO NOTHING`,
			r.UserID, r.RecordID, r.Schema, r.ConsentVersion, string(r.Payload), r.ReceivedAt)
	}
	n := 0
	err := s.inTx(ctx, func(tx pgx.Tx) error {
		br := tx.SendBatch(ctx, batch)
		for range recs {
			tag, err := br.Exec()
			if err != nil {
				_ = br.Close()
				return fmt.Errorf("insert learn record: %w", err)
			}
			n += int(tag.RowsAffected())
		}
		return br.Close()
	})
	if err != nil {
		return 0, err
	}
	return n, nil
}

func (s *Store) InsertMeasureRecords(ctx context.Context, recs []domain.MeasureRecord) (int, error) {
	if len(recs) == 0 {
		return 0, nil
	}
	batch := &pgx.Batch{}
	for _, r := range recs {
		batch.Queue(`INSERT INTO measure_records (user_id, record_id, schema, kind, consent_version, payload, received_at)
			VALUES ($1, $2, $3, $4, $5, $6::jsonb, $7) ON CONFLICT (user_id, record_id) DO NOTHING`,
			r.UserID, r.RecordID, r.Schema, r.Kind, r.ConsentVersion, string(r.Payload), r.ReceivedAt)
	}
	n := 0
	err := s.inTx(ctx, func(tx pgx.Tx) error {
		br := tx.SendBatch(ctx, batch)
		for range recs {
			tag, err := br.Exec()
			if err != nil {
				_ = br.Close()
				return fmt.Errorf("insert measure record: %w", err)
			}
			n += int(tag.RowsAffected())
		}
		return br.Close()
	})
	if err != nil {
		return 0, err
	}
	return n, nil
}
