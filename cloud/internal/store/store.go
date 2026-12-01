// Package store declares the repositories the service needs. Two
// implementations sit behind the same interfaces: pgstore (Postgres, the real
// one) and memstore (tests and a database-less dev run). storetest holds the
// contract both must pass.
package store

import (
	"context"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
)

// Users stores accounts and their credentials.
type Users interface {
	// CreateUser inserts the user and a password credential in one step.
	// ErrConflict when the email is taken (compared case-insensitively).
	CreateUser(ctx context.Context, u domain.User, passwordHash string) error
	// UserByEmail returns the user and the password hash. ErrNotFound when absent.
	UserByEmail(ctx context.Context, email string) (domain.User, string, error)
	UserByID(ctx context.Context, id string) (domain.User, error)
}

// Sessions stores refresh tokens.
type Sessions interface {
	CreateRefresh(ctx context.Context, t domain.RefreshToken) error
	// RefreshByHash returns the token whatever its state. ErrNotFound when absent.
	RefreshByHash(ctx context.Context, hash string) (domain.RefreshToken, error)
	// RotateRefresh revokes oldID and inserts next, atomically, only if oldID
	// was not revoked yet. ErrConflict when it already was (a reuse).
	RotateRefresh(ctx context.Context, oldID string, next domain.RefreshToken, now time.Time) error
	RevokeRefresh(ctx context.Context, id string, now time.Time) error
	RevokeFamily(ctx context.Context, familyID string, now time.Time) error
}

// Teams stores teams, memberships and invites.
type Teams interface {
	// CreateTeam inserts the team with ownerID as its first owner.
	CreateTeam(ctx context.Context, t domain.Team, ownerID string, now time.Time) error
	TeamByID(ctx context.Context, id string) (domain.Team, error)
	TeamsForUser(ctx context.Context, userID string) ([]domain.TeamWithRole, error)
	// Membership returns ErrNotFound when the user is not in the team.
	Membership(ctx context.Context, teamID, userID string) (domain.Membership, error)
	Members(ctx context.Context, teamID string) ([]domain.Membership, error)
	// SetRole changes a role. ErrLastOwner when it would leave no owner.
	SetRole(ctx context.Context, teamID, userID string, role domain.Role) error
	// RemoveMember removes a member. ErrLastOwner when it would leave no owner.
	RemoveMember(ctx context.Context, teamID, userID string) error
	CreateInvite(ctx context.Context, inv domain.Invite) error
	InviteByHash(ctx context.Context, hash string) (domain.Invite, error)
	// AcceptInvite marks the invite used and adds the member, atomically.
	// ErrConflict when the invite was used already or the user is a member.
	AcceptInvite(ctx context.Context, inviteID, userID string, now time.Time) error
}

// Projects stores projects, their object index and their refs.
type Projects interface {
	CreateProject(ctx context.Context, p domain.Project) error
	ProjectByID(ctx context.Context, id string) (domain.Project, error)
	ProjectsForTeam(ctx context.Context, teamID string) ([]domain.Project, error)

	// HasObjects returns the subset of ids already linked to the project.
	HasObjects(ctx context.Context, projectID string, ids []string) (map[string]bool, error)
	// LinkObjects links objects to the project, ignoring those already there,
	// and returns how many were new.
	LinkObjects(ctx context.Context, projectID string, objs []domain.ObjectMeta, now time.Time) (int, error)

	ListRefs(ctx context.Context, projectID string) ([]domain.Ref, error)
	GetRef(ctx context.Context, projectID, name string) (domain.Ref, error)
	// CASRef sets name to next only if its value is old. old "" means the ref
	// must not exist; next "" deletes it. A mismatch returns
	// *domain.RefConflictError carrying the current value.
	CASRef(ctx context.Context, projectID, name, old, next, userID string, now time.Time) error
}

// Learn stores accepted learning records.
type Learn interface {
	// InsertLearnRecords stores records, skipping (user, record id) pairs that
	// exist, and returns how many were inserted.
	InsertLearnRecords(ctx context.Context, recs []domain.LearnRecord) (int, error)
}

// Measure stores accepted measurement records.
type Measure interface {
	// InsertMeasureRecords stores records, skipping (user, record id) pairs
	// that exist, and returns how many were inserted.
	InsertMeasureRecords(ctx context.Context, recs []domain.MeasureRecord) (int, error)
}

// Store is every repository plus a liveness check.
type Store interface {
	Users
	Sessions
	Teams
	Projects
	Learn
	Measure
	Ping(ctx context.Context) error
	Close()
}
