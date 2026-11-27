package auth

import (
	"context"
	"errors"
	"strings"
	"testing"
	"time"

	"github.com/golang-jwt/jwt/v5"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/store/memstore"
)

// TestArgon2 keeps the tests fast; production uses DefaultArgon2.
var TestArgon2 = Argon2Params{MemoryKiB: 1024, Iterations: 1, Parallelism: 1, SaltLen: 16, KeyLen: 32}

type clock struct{ t time.Time }

func (c *clock) now() time.Time { return c.t }

func newService(t *testing.T) (*Service, *clock) {
	t.Helper()
	c := &clock{t: time.Date(2026, 11, 27, 12, 0, 0, 0, time.UTC)}
	signer, err := NewSigner([]byte(strings.Repeat("s", 32)), 15*time.Minute)
	if err != nil {
		t.Fatal(err)
	}
	s, err := NewService(memstore.New(), Config{Signer: signer, Argon: TestArgon2, RefreshTTL: 24 * time.Hour, Now: c.now})
	if err != nil {
		t.Fatal(err)
	}
	return s, c
}

func TestPasswordHash(t *testing.T) {
	h, err := HashPassword("correct horse battery", TestArgon2)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(h, "$argon2id$v=19$m=1024,t=1,p=1$") {
		t.Fatalf("unexpected PHC string %s", h)
	}
	if ok, err := VerifyPassword("correct horse battery", h); err != nil || !ok {
		t.Fatalf("verify good: %v %v", ok, err)
	}
	if ok, _ := VerifyPassword("wrong horse battery", h); ok {
		t.Fatal("verify bad password passed")
	}
	h2, _ := HashPassword("correct horse battery", TestArgon2)
	if h == h2 {
		t.Fatal("same salt twice")
	}
	if _, err := VerifyPassword("x", "$bcrypt$nope"); err == nil {
		t.Fatal("malformed hash accepted")
	}
}

func TestRegisterLogin(t *testing.T) {
	s, _ := newService(t)
	ctx := context.Background()
	tok, err := s.Register(ctx, "Ada@Example.com", "long enough pass", "Ada")
	if err != nil {
		t.Fatal(err)
	}
	if tok.User.Email != "ada@example.com" || tok.AccessToken == "" || !strings.HasPrefix(tok.RefreshToken, "vfr_") {
		t.Fatalf("unexpected tokens %+v", tok)
	}
	uid, err := s.Authenticate(tok.AccessToken)
	if err != nil || uid != tok.User.ID {
		t.Fatalf("authenticate: %v %s", err, uid)
	}
	if _, err := s.Register(ctx, "ada@example.com", "long enough pass", ""); !errors.Is(err, domain.ErrConflict) {
		t.Fatalf("duplicate: %v", err)
	}
	if _, err := s.Register(ctx, "b@example.com", "short", ""); !errors.Is(err, domain.ErrInvalid) {
		t.Fatalf("short password: %v", err)
	}
	if _, err := s.Register(ctx, "not-an-email", "long enough pass", ""); !errors.Is(err, domain.ErrInvalid) {
		t.Fatalf("bad email: %v", err)
	}
	if _, err := s.Login(ctx, "ADA@example.com", "long enough pass"); err != nil {
		t.Fatalf("login: %v", err)
	}
	if _, err := s.Login(ctx, "ada@example.com", "wrong password!"); !errors.Is(err, domain.ErrUnauthorized) {
		t.Fatalf("wrong password: %v", err)
	}
	if _, err := s.Login(ctx, "ghost@example.com", "long enough pass"); !errors.Is(err, domain.ErrUnauthorized) {
		t.Fatalf("unknown email: %v", err)
	}
}

func TestAccessTokenChecks(t *testing.T) {
	s, c := newService(t)
	tok, err := s.Register(context.Background(), "t@example.com", "long enough pass", "")
	if err != nil {
		t.Fatal(err)
	}
	c.t = c.t.Add(16 * time.Minute)
	if _, err := s.Authenticate(tok.AccessToken); !errors.Is(err, domain.ErrUnauthorized) {
		t.Fatalf("expired token accepted: %v", err)
	}
	c.t = c.t.Add(-16 * time.Minute)

	// Signed with another secret.
	other, _ := NewSigner([]byte(strings.Repeat("o", 32)), time.Minute)
	forged, _, _ := other.Issue(tok.User.ID, c.t)
	if _, err := s.Authenticate(forged); err == nil {
		t.Fatal("token from another secret accepted")
	}
	// alg none.
	none := jwt.NewWithClaims(jwt.SigningMethodNone, jwt.RegisteredClaims{Subject: tok.User.ID, Issuer: issuer,
		ExpiresAt: jwt.NewNumericDate(c.t.Add(time.Hour))})
	unsigned, _ := none.SignedString(jwt.UnsafeAllowNoneSignatureType)
	if _, err := s.Authenticate(unsigned); err == nil {
		t.Fatal("alg none accepted")
	}
	if _, err := NewSigner([]byte("short"), time.Minute); err == nil {
		t.Fatal("short secret accepted")
	}
}

func TestRefreshRotationAndReuse(t *testing.T) {
	s, c := newService(t)
	ctx := context.Background()
	first, err := s.Register(ctx, "r@example.com", "long enough pass", "")
	if err != nil {
		t.Fatal(err)
	}
	second, err := s.Refresh(ctx, first.RefreshToken)
	if err != nil {
		t.Fatalf("refresh: %v", err)
	}
	if second.RefreshToken == first.RefreshToken {
		t.Fatal("refresh token not rotated")
	}
	// Reusing the rotated token revokes the family, including the new one.
	if _, err := s.Refresh(ctx, first.RefreshToken); !errors.Is(err, domain.ErrUnauthorized) {
		t.Fatalf("reuse accepted: %v", err)
	}
	if _, err := s.Refresh(ctx, second.RefreshToken); !errors.Is(err, domain.ErrUnauthorized) {
		t.Fatalf("family not revoked after reuse: %v", err)
	}

	// Expiry.
	fresh, _ := s.Login(ctx, "r@example.com", "long enough pass")
	c.t = c.t.Add(25 * time.Hour)
	if _, err := s.Refresh(ctx, fresh.RefreshToken); !errors.Is(err, domain.ErrUnauthorized) {
		t.Fatalf("expired refresh accepted: %v", err)
	}
	c.t = c.t.Add(-25 * time.Hour)

	// Logout.
	other, _ := s.Login(ctx, "r@example.com", "long enough pass")
	if err := s.Logout(ctx, other.RefreshToken); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Refresh(ctx, other.RefreshToken); !errors.Is(err, domain.ErrUnauthorized) {
		t.Fatalf("refresh after logout: %v", err)
	}
	if _, err := s.Refresh(ctx, "vfr_garbage"); !errors.Is(err, domain.ErrUnauthorized) {
		t.Fatalf("garbage refresh: %v", err)
	}
}
