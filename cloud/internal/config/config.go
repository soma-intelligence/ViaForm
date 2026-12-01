// Package config reads the service configuration from environment variables.
package config

import (
	"errors"
	"fmt"
	"os"
	"strconv"
	"strings"
	"time"
)

// Config is the whole runtime configuration.
type Config struct {
	Addr        string
	Env         string
	Version     string
	DatabaseURL string // empty means the in-memory store (dev only)
	TokenSecret []byte

	AccessTTL  time.Duration
	RefreshTTL time.Duration
	InviteTTL  time.Duration

	BlobBackend    string // "fs" or "azure"
	BlobDir        string
	AzureBlobURL   string
	AzureContainer string

	MaxObjectBytes  int64
	MaxPackBytes    int64
	MaxLearnBytes   int64
	MaxMeasureBytes int64
}

// Load reads every VIAFORM_CLOUD_* variable. getenv is os.Getenv in main and
// a map in tests.
func Load(getenv func(string) string) (Config, error) {
	if getenv == nil {
		getenv = os.Getenv
	}
	var errs []error
	str := func(key, def string) string {
		if v := strings.TrimSpace(getenv(key)); v != "" {
			return v
		}
		return def
	}
	dur := func(key string, def time.Duration) time.Duration {
		v := str(key, "")
		if v == "" {
			return def
		}
		d, err := time.ParseDuration(v)
		if err != nil || d <= 0 {
			errs = append(errs, fmt.Errorf("%s: want a positive duration like 15m", key))
			return def
		}
		return d
	}
	size := func(key string, def int64) int64 {
		v := str(key, "")
		if v == "" {
			return def
		}
		n, err := strconv.ParseInt(v, 10, 64)
		if err != nil || n <= 0 {
			errs = append(errs, fmt.Errorf("%s: want a positive number of bytes", key))
			return def
		}
		return n
	}

	c := Config{
		Addr:            str("VIAFORM_CLOUD_ADDR", ":8080"),
		Env:             str("VIAFORM_CLOUD_ENV", "dev"),
		Version:         str("VIAFORM_CLOUD_VERSION", "dev"),
		DatabaseURL:     str("VIAFORM_CLOUD_DATABASE_URL", ""),
		TokenSecret:     []byte(getenv("VIAFORM_CLOUD_TOKEN_SECRET")),
		AccessTTL:       dur("VIAFORM_CLOUD_ACCESS_TTL", 15*time.Minute),
		RefreshTTL:      dur("VIAFORM_CLOUD_REFRESH_TTL", 30*24*time.Hour),
		InviteTTL:       dur("VIAFORM_CLOUD_INVITE_TTL", 7*24*time.Hour),
		BlobBackend:     str("VIAFORM_CLOUD_BLOB_BACKEND", "fs"),
		BlobDir:         str("VIAFORM_CLOUD_BLOB_DIR", "./data/blobs"),
		AzureBlobURL:    str("VIAFORM_CLOUD_AZURE_BLOB_URL", ""),
		AzureContainer:  str("VIAFORM_CLOUD_AZURE_CONTAINER", ""),
		MaxObjectBytes:  size("VIAFORM_CLOUD_MAX_OBJECT_BYTES", 64<<20),
		MaxPackBytes:    size("VIAFORM_CLOUD_MAX_PACK_BYTES", 1<<30),
		MaxLearnBytes:   size("VIAFORM_CLOUD_MAX_LEARN_BYTES", 16<<20),
		MaxMeasureBytes: size("VIAFORM_CLOUD_MAX_MEASURE_BYTES", 16<<20),
	}

	if len(c.TokenSecret) < 32 {
		errs = append(errs, errors.New("VIAFORM_CLOUD_TOKEN_SECRET: required, at least 32 bytes"))
	}
	if c.DatabaseURL == "" && c.Env != "dev" {
		errs = append(errs, errors.New("VIAFORM_CLOUD_DATABASE_URL: required outside dev"))
	}
	switch c.BlobBackend {
	case "fs":
	case "azure":
		if c.AzureBlobURL == "" || c.AzureContainer == "" {
			errs = append(errs, errors.New("VIAFORM_CLOUD_AZURE_BLOB_URL and VIAFORM_CLOUD_AZURE_CONTAINER: required with the azure backend"))
		}
	default:
		errs = append(errs, errors.New("VIAFORM_CLOUD_BLOB_BACKEND: fs or azure"))
	}
	if c.MaxObjectBytes > c.MaxPackBytes {
		errs = append(errs, errors.New("VIAFORM_CLOUD_MAX_OBJECT_BYTES must not exceed VIAFORM_CLOUD_MAX_PACK_BYTES"))
	}
	return c, errors.Join(errs...)
}
