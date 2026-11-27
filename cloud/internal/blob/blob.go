// Package blob stores opaque history objects by key. Two implementations:
// FS (local disk, tests and dev) and Azure (Azure Blob Storage, production).
//
// Keys are written once. A Put on an existing key keeps the first bytes: the
// key is a content address, so the bytes cannot legitimately differ.
package blob

import (
	"context"
	"errors"
)

// ErrNotFound is returned by Get for a missing key.
var ErrNotFound = errors.New("blob not found")

// Store is the object storage the service writes history objects to.
type Store interface {
	// Put writes data under key unless the key exists. It reports whether it
	// wrote (false means the key was there already).
	Put(ctx context.Context, key string, data []byte) (bool, error)
	// Get returns the bytes of key, or ErrNotFound.
	Get(ctx context.Context, key string) ([]byte, error)
	// Exists reports whether key is stored.
	Exists(ctx context.Context, key string) (bool, error)
}

// ObjectKey is where a team's object lives. Objects are scoped per team so
// that a client claiming an id can never be linked to another team's bytes.
func ObjectKey(teamID, objectID string) string {
	return "teams/" + teamID + "/objects/" + objectID
}
