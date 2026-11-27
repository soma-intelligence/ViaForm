// Package auth owns accounts and sessions: email and password sign-up and
// sign-in (argon2id), short access tokens, rotating refresh tokens.
//
// Passkeys come later as a second credential kind (see domain.CredentialKind
// and the credentials table); Service.issue is the one place a successful
// proof of identity turns into tokens, so a passkey login only needs its own
// verify step before calling it.
package auth

import (
	"context"
	"errors"
	"fmt"
	"net/mail"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/store"
)

// Tokens is what a successful sign-in returns.
type Tokens struct {
	AccessToken      string
	AccessExpiresAt  time.Time
	RefreshToken     string
	RefreshExpiresAt time.Time
	User             domain.User
}

// Service implements sign-up, sign-in, refresh and sign-out.
type Service struct {
	store      store.Store
	signer     *Signer
	argon      Argon2Params
	refreshTTL time.Duration
	now        func() time.Time
	dummyHash  string
	// hashSlots caps concurrent argon2 runs: each one takes MemoryKiB of RAM,
	// so a burst of sign-ins must queue rather than exhaust memory.
	hashSlots chan struct{}
}

// Config for NewService.
type Config struct {
	Signer     *Signer
	Argon      Argon2Params
	RefreshTTL time.Duration
	Now        func() time.Time
	// MaxConcurrentHashes defaults to 4.
	MaxConcurrentHashes int
}

// NewService builds the service. A dummy hash is computed once so that a
// sign-in with an unknown email costs the same as a wrong password.
func NewService(s store.Store, c Config) (*Service, error) {
	if c.Now == nil {
		c.Now = time.Now
	}
	if c.RefreshTTL <= 0 {
		return nil, errors.New("refresh ttl must be positive")
	}
	dummy, err := HashPassword("viaform-dummy-password", c.Argon)
	if err != nil {
		return nil, err
	}
	if c.MaxConcurrentHashes <= 0 {
		c.MaxConcurrentHashes = 4
	}
	return &Service{store: s, signer: c.Signer, argon: c.Argon, refreshTTL: c.RefreshTTL, now: c.Now, dummyHash: dummy,
		hashSlots: make(chan struct{}, c.MaxConcurrentHashes)}, nil
}

// withHashSlot runs fn once a hashing slot is free, or gives up with the
// context.
func (s *Service) withHashSlot(ctx context.Context, fn func()) error {
	select {
	case s.hashSlots <- struct{}{}:
	case <-ctx.Done():
		return ctx.Err()
	}
	defer func() { <-s.hashSlots }()
	fn()
	return nil
}

// MinPasswordLen and MaxPasswordLen bound passwords. The upper bound keeps a
// single request from burning CPU in argon2.
const (
	MinPasswordLen = 10
	MaxPasswordLen = 256
)

func normalizeEmail(raw string) (string, error) {
	e := strings.TrimSpace(raw)
	if len(e) > 254 {
		return "", domain.Invalidf("email is too long")
	}
	a, err := mail.ParseAddress(e)
	if err != nil || a.Address != e || !strings.Contains(e, "@") {
		return "", domain.Invalidf("email is not valid")
	}
	return strings.ToLower(e), nil
}

func checkPassword(p string) error {
	n := utf8.RuneCountInString(p)
	if n < MinPasswordLen {
		return domain.Invalidf("password must be at least %d characters", MinPasswordLen)
	}
	if len(p) > MaxPasswordLen {
		return domain.Invalidf("password must be at most %d bytes", MaxPasswordLen)
	}
	return nil
}

// Register creates an account and signs it in.
func (s *Service) Register(ctx context.Context, email, password, name string) (Tokens, error) {
	e, err := normalizeEmail(email)
	if err != nil {
		return Tokens{}, err
	}
	if err := checkPassword(password); err != nil {
		return Tokens{}, err
	}
	name = strings.TrimSpace(name)
	if utf8.RuneCountInString(name) > 100 {
		return Tokens{}, domain.Invalidf("name must be at most 100 characters")
	}
	var hash string
	if slotErr := s.withHashSlot(ctx, func() { hash, err = HashPassword(password, s.argon) }); slotErr != nil {
		return Tokens{}, slotErr
	}
	if err != nil {
		return Tokens{}, fmt.Errorf("hash password: %w", err)
	}
	u := domain.User{ID: domain.NewID(), Email: e, Name: name, CreatedAt: s.now().UTC()}
	if err := s.store.CreateUser(ctx, u, hash); err != nil {
		return Tokens{}, err
	}
	return s.issue(ctx, u, domain.NewID())
}

// Login checks email and password. Every failure is ErrUnauthorized, so the
// caller cannot tell an unknown email from a wrong password.
func (s *Service) Login(ctx context.Context, email, password string) (Tokens, error) {
	if len(password) > MaxPasswordLen {
		return Tokens{}, domain.ErrUnauthorized
	}
	u, hash, err := s.store.UserByEmail(ctx, strings.TrimSpace(email))
	if errors.Is(err, domain.ErrNotFound) {
		if slotErr := s.withHashSlot(ctx, func() { _, _ = VerifyPassword(password, s.dummyHash) }); slotErr != nil {
			return Tokens{}, slotErr
		}
		return Tokens{}, domain.ErrUnauthorized
	}
	if err != nil {
		return Tokens{}, fmt.Errorf("load user: %w", err)
	}
	var ok bool
	if slotErr := s.withHashSlot(ctx, func() { ok, err = VerifyPassword(password, hash) }); slotErr != nil {
		return Tokens{}, slotErr
	}
	if err != nil {
		return Tokens{}, fmt.Errorf("verify password: %w", err)
	}
	if !ok {
		return Tokens{}, domain.ErrUnauthorized
	}
	return s.issue(ctx, u, domain.NewID())
}

// issue mints an access token and a refresh token in family.
func (s *Service) issue(ctx context.Context, u domain.User, family string) (Tokens, error) {
	now := s.now().UTC()
	access, exp, err := s.signer.Issue(u.ID, now)
	if err != nil {
		return Tokens{}, err
	}
	secret, hash := NewSecret("vfr_")
	rt := domain.RefreshToken{ID: domain.NewID(), UserID: u.ID, FamilyID: family, Hash: hash, ExpiresAt: now.Add(s.refreshTTL), CreatedAt: now}
	if err := s.store.CreateRefresh(ctx, rt); err != nil {
		return Tokens{}, err
	}
	return Tokens{AccessToken: access, AccessExpiresAt: exp, RefreshToken: secret, RefreshExpiresAt: rt.ExpiresAt, User: u}, nil
}

// Refresh trades a refresh token for a new pair. The old token is revoked.
// Presenting a token that was already rotated means it leaked: the whole
// family is revoked and the caller must sign in again.
func (s *Service) Refresh(ctx context.Context, refreshToken string) (Tokens, error) {
	now := s.now().UTC()
	old, err := s.store.RefreshByHash(ctx, HashSecret(refreshToken))
	if errors.Is(err, domain.ErrNotFound) {
		return Tokens{}, domain.ErrUnauthorized
	}
	if err != nil {
		return Tokens{}, fmt.Errorf("load refresh token: %w", err)
	}
	if old.RevokedAt != nil {
		if err := s.store.RevokeFamily(ctx, old.FamilyID, now); err != nil {
			return Tokens{}, err
		}
		return Tokens{}, domain.ErrUnauthorized
	}
	if !now.Before(old.ExpiresAt) {
		return Tokens{}, domain.ErrUnauthorized
	}
	u, err := s.store.UserByID(ctx, old.UserID)
	if err != nil {
		return Tokens{}, fmt.Errorf("load user: %w", err)
	}
	access, exp, err := s.signer.Issue(u.ID, now)
	if err != nil {
		return Tokens{}, err
	}
	secret, hash := NewSecret("vfr_")
	next := domain.RefreshToken{ID: domain.NewID(), UserID: u.ID, FamilyID: old.FamilyID, Hash: hash, ExpiresAt: now.Add(s.refreshTTL), CreatedAt: now}
	if err := s.store.RotateRefresh(ctx, old.ID, next, now); err != nil {
		if errors.Is(err, domain.ErrConflict) {
			// Lost a race with another use of the same token: same as reuse.
			if err := s.store.RevokeFamily(ctx, old.FamilyID, now); err != nil {
				return Tokens{}, err
			}
			return Tokens{}, domain.ErrUnauthorized
		}
		return Tokens{}, err
	}
	return Tokens{AccessToken: access, AccessExpiresAt: exp, RefreshToken: secret, RefreshExpiresAt: next.ExpiresAt, User: u}, nil
}

// Logout revokes the family of a refresh token. Unknown tokens are ignored.
func (s *Service) Logout(ctx context.Context, refreshToken string) error {
	t, err := s.store.RefreshByHash(ctx, HashSecret(refreshToken))
	if errors.Is(err, domain.ErrNotFound) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("load refresh token: %w", err)
	}
	return s.store.RevokeFamily(ctx, t.FamilyID, s.now().UTC())
}

// Authenticate returns the user id behind an access token.
func (s *Service) Authenticate(accessToken string) (string, error) {
	id, err := s.signer.Verify(accessToken, s.now())
	if err != nil {
		return "", domain.ErrUnauthorized
	}
	return id, nil
}

// NormalizeEmail is exposed for the invite flow.
func NormalizeEmail(raw string) (string, error) { return normalizeEmail(raw) }

// User returns the account behind a user id.
func (s *Service) User(ctx context.Context, id string) (domain.User, error) {
	return s.store.UserByID(ctx, id)
}
