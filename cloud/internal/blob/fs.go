package blob

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

// FS stores blobs as files under a root directory.
type FS struct {
	root string
}

// NewFS creates root if needed.
func NewFS(root string) (*FS, error) {
	if root == "" {
		return nil, errors.New("blob fs: empty root")
	}
	if err := os.MkdirAll(root, 0o750); err != nil {
		return nil, fmt.Errorf("blob fs: create root: %w", err)
	}
	return &FS{root: root}, nil
}

// path maps a key to a file, refusing anything that could leave the root.
func (f *FS) path(key string) (string, error) {
	if key == "" || strings.HasPrefix(key, "/") || strings.Contains(key, "..") || strings.Contains(key, "\\") {
		return "", fmt.Errorf("blob fs: bad key %q", key)
	}
	// Colons are legal in object ids ("sha256:...") but not on every file
	// system; they are swapped for a character no id contains.
	return filepath.Join(f.root, filepath.FromSlash(strings.ReplaceAll(key, ":", "_"))), nil
}

func (f *FS) Put(_ context.Context, key string, data []byte) (bool, error) {
	p, err := f.path(key)
	if err != nil {
		return false, err
	}
	if _, err := os.Stat(p); err == nil {
		return false, nil
	}
	if err := os.MkdirAll(filepath.Dir(p), 0o750); err != nil {
		return false, fmt.Errorf("blob fs: mkdir: %w", err)
	}
	tmp, err := os.CreateTemp(filepath.Dir(p), ".tmp-*")
	if err != nil {
		return false, fmt.Errorf("blob fs: temp: %w", err)
	}
	defer func() { _ = os.Remove(tmp.Name()) }()
	if _, err := tmp.Write(data); err != nil {
		_ = tmp.Close()
		return false, fmt.Errorf("blob fs: write: %w", err)
	}
	if err := tmp.Close(); err != nil {
		return false, fmt.Errorf("blob fs: close: %w", err)
	}
	// Link fails when the target exists, so two concurrent writers of the
	// same key cannot overwrite each other.
	if err := os.Link(tmp.Name(), p); err != nil {
		if errors.Is(err, fs.ErrExist) {
			return false, nil
		}
		return false, fmt.Errorf("blob fs: link: %w", err)
	}
	return true, nil
}

func (f *FS) Get(_ context.Context, key string) ([]byte, error) {
	p, err := f.path(key)
	if err != nil {
		return nil, err
	}
	b, err := os.ReadFile(p)
	if errors.Is(err, fs.ErrNotExist) {
		return nil, ErrNotFound
	}
	if err != nil {
		return nil, fmt.Errorf("blob fs: read: %w", err)
	}
	return b, nil
}

func (f *FS) Exists(_ context.Context, key string) (bool, error) {
	p, err := f.path(key)
	if err != nil {
		return false, err
	}
	_, err = os.Stat(p)
	if errors.Is(err, fs.ErrNotExist) {
		return false, nil
	}
	if err != nil {
		return false, fmt.Errorf("blob fs: stat: %w", err)
	}
	return true, nil
}
