package auth

import (
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"time"

	"github.com/golang-jwt/jwt/v5"
)

const issuer = "viaform-cloud"

// Access tokens are HS256 JWTs. The method is pinned at parse time, so a
// token signed with "none" or an asymmetric algorithm is refused.
type accessClaims struct {
	jwt.RegisteredClaims
}

// Signer issues and checks access tokens.
type Signer struct {
	secret []byte
	ttl    time.Duration
}

// NewSigner needs at least 32 bytes of secret.
func NewSigner(secret []byte, ttl time.Duration) (*Signer, error) {
	if len(secret) < 32 {
		return nil, errors.New("token secret must be at least 32 bytes")
	}
	if ttl <= 0 {
		return nil, errors.New("access token ttl must be positive")
	}
	return &Signer{secret: secret, ttl: ttl}, nil
}

// Issue returns a signed access token for userID and its expiry.
func (s *Signer) Issue(userID string, now time.Time) (string, time.Time, error) {
	exp := now.Add(s.ttl)
	c := accessClaims{RegisteredClaims: jwt.RegisteredClaims{
		Issuer:    issuer,
		Subject:   userID,
		IssuedAt:  jwt.NewNumericDate(now),
		NotBefore: jwt.NewNumericDate(now.Add(-30 * time.Second)),
		ExpiresAt: jwt.NewNumericDate(exp),
	}}
	tok, err := jwt.NewWithClaims(jwt.SigningMethodHS256, c).SignedString(s.secret)
	if err != nil {
		return "", time.Time{}, fmt.Errorf("sign: %w", err)
	}
	return tok, exp, nil
}

// Verify returns the user id of a valid access token.
func (s *Signer) Verify(token string, now time.Time) (string, error) {
	var c accessClaims
	_, err := jwt.ParseWithClaims(token, &c, func(*jwt.Token) (any, error) { return s.secret, nil },
		jwt.WithValidMethods([]string{jwt.SigningMethodHS256.Alg()}),
		jwt.WithIssuer(issuer),
		jwt.WithExpirationRequired(),
		jwt.WithTimeFunc(func() time.Time { return now }),
	)
	if err != nil {
		return "", err
	}
	if c.Subject == "" {
		return "", errors.New("token has no subject")
	}
	return c.Subject, nil
}

// NewSecret returns a random opaque secret (refresh token, invite token) and
// the hash to store. Only the hash ever reaches the database.
func NewSecret(prefix string) (secret, hash string) {
	var b [32]byte
	if _, err := rand.Read(b[:]); err != nil {
		panic(fmt.Errorf("crypto/rand: %w", err))
	}
	secret = prefix + base64.RawURLEncoding.EncodeToString(b[:])
	return secret, HashSecret(secret)
}

// HashSecret is sha256 in hex. The secrets carry 256 bits of entropy, so a
// fast hash is enough; a slow one would only cost latency.
func HashSecret(secret string) string {
	h := sha256.Sum256([]byte(secret))
	return hex.EncodeToString(h[:])
}
