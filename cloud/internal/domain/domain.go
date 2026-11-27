// Package domain holds the types shared by the stores, the services and the
// HTTP layer. It imports nothing from the rest of the service.
package domain

import (
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"regexp"
	"strings"
	"time"
)

// Errors the stores and services return. The HTTP layer maps each one to a
// status; anything else is a 500.
var (
	ErrNotFound     = errors.New("not found")
	ErrConflict     = errors.New("conflict")
	ErrForbidden    = errors.New("forbidden")
	ErrUnauthorized = errors.New("unauthorized")
	ErrInvalid      = errors.New("invalid")
	ErrLastOwner    = errors.New("last owner")
)

// Invalidf wraps ErrInvalid with a message that is safe to show the client.
func Invalidf(format string, args ...any) error {
	return fmt.Errorf("%w: %s", ErrInvalid, fmt.Sprintf(format, args...))
}

// Role is a member's role inside a team.
type Role string

const (
	RoleOwner  Role = "owner"
	RoleEditor Role = "editor"
	RoleViewer Role = "viewer"
)

// ParseRole accepts only the three known roles.
func ParseRole(s string) (Role, error) {
	switch r := Role(strings.ToLower(strings.TrimSpace(s))); r {
	case RoleOwner, RoleEditor, RoleViewer:
		return r, nil
	}
	return "", Invalidf("role must be owner, editor or viewer")
}

func (r Role) rank() int {
	switch r {
	case RoleOwner:
		return 3
	case RoleEditor:
		return 2
	case RoleViewer:
		return 1
	}
	return 0
}

// AtLeast reports whether r grants everything min grants.
func (r Role) AtLeast(min Role) bool { return r.rank() >= min.rank() && r.rank() > 0 }

// User is an account. The password lives in a credential, never here.
type User struct {
	ID        string
	Email     string
	Name      string
	CreatedAt time.Time
}

// CredentialKind names how a user proves who they are. Only passwords exist
// today; passkeys will add CredentialPasskey with their own columns, next to
// the password row, without touching users.
type CredentialKind string

const CredentialPassword CredentialKind = "password"

// RefreshToken is one stored refresh token. Only the hash of the secret is
// kept. Tokens issued by rotation share a FamilyID, so reuse of a rotated
// token can revoke the whole family.
type RefreshToken struct {
	ID        string
	UserID    string
	FamilyID  string
	Hash      string
	ExpiresAt time.Time
	RevokedAt *time.Time
	CreatedAt time.Time
}

// Team owns projects.
type Team struct {
	ID        string
	Name      string
	CreatedAt time.Time
}

// Membership ties a user to a team with a role.
type Membership struct {
	TeamID   string
	UserID   string
	Email    string
	Name     string
	Role     Role
	JoinedAt time.Time
}

// TeamWithRole is a team as seen by one member.
type TeamWithRole struct {
	Team
	Role Role
}

// Invite lets the holder of a secret join a team. Only the hash is stored and
// the invite is bound to an email address.
type Invite struct {
	ID         string
	TeamID     string
	Email      string
	Role       Role
	Hash       string
	InvitedBy  string
	ExpiresAt  time.Time
	AcceptedAt *time.Time
	CreatedAt  time.Time
}

// Project belongs to a team and holds history objects and refs.
type Project struct {
	ID        string
	TeamID    string
	Name      string
	CreatedAt time.Time
}

// ObjectMeta is what the database knows about an opaque history object.
type ObjectMeta struct {
	ID        string
	SizeBytes int64
}

// Ref is a named pointer to an object id.
type Ref struct {
	Name      string
	Target    string
	UpdatedAt time.Time
	UpdatedBy string
}

// RefConflictError is returned when a compare-and-swap finds another value.
// Current is "" when the ref does not exist.
type RefConflictError struct {
	Current string
}

func (e *RefConflictError) Error() string { return "ref changed: current value differs" }
func (e *RefConflictError) Unwrap() error { return ErrConflict }

// LearnRecord is one accepted learning record. Payload is the raw JSON the
// client sent; the service only read its envelope fields.
type LearnRecord struct {
	UserID         string
	RecordID       string
	Schema         string
	ConsentVersion string // consent.notice_id, a known notice (learn.KnownNotices)
	Payload        []byte
	ReceivedAt     time.Time
}

// MeasureRecord is one accepted measurement record, the output of the measure
// crate's MeasureRecord::shareable(). Payload is the raw JSON the client sent;
// the service only read its envelope fields.
type MeasureRecord struct {
	UserID         string
	RecordID       string
	Schema         string
	Kind           string
	ConsentVersion string // consent.notice_version
	Payload        []byte
	ReceivedAt     time.Time
}

// NewID returns a random 128-bit id in hex. It is not a UUID on purpose: ids
// are opaque to clients.
func NewID() string {
	var b [16]byte
	if _, err := rand.Read(b[:]); err != nil {
		panic(fmt.Errorf("crypto/rand: %w", err))
	}
	return hex.EncodeToString(b[:])
}

var objectIDRe = regexp.MustCompile(`^[0-9a-f]{64}$`)

// ValidObjectID accepts a history object id: the SHA-256 of the object's
// encoded bytes as 64 lowercase hex digits, the form of the history crate
// (history/src/id.rs). The service never decodes the object; the id is its
// address, computed from the bytes on every push.
func ValidObjectID(id string) bool { return objectIDRe.MatchString(id) }

var refNameRe = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._/-]{0,199}$`)

// ValidRefName accepts names like "main" or "heads/feature-x": at most 200
// characters, no "..", no empty segment, no trailing slash or dot.
func ValidRefName(name string) bool {
	if !refNameRe.MatchString(name) {
		return false
	}
	if strings.Contains(name, "..") || strings.Contains(name, "//") {
		return false
	}
	return !strings.HasSuffix(name, "/") && !strings.HasSuffix(name, ".")
}
