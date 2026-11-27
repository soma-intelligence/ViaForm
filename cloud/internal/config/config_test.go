package config

import (
	"strings"
	"testing"
	"time"
)

func env(m map[string]string) func(string) string { return func(k string) string { return m[k] } }

func TestDefaults(t *testing.T) {
	c, err := Load(env(map[string]string{"VIAFORM_CLOUD_TOKEN_SECRET": strings.Repeat("x", 32)}))
	if err != nil {
		t.Fatal(err)
	}
	if c.Addr != ":8080" || c.AccessTTL != 15*time.Minute || c.BlobBackend != "fs" || c.Env != "dev" || c.MaxMeasureBytes != 16<<20 {
		t.Fatalf("unexpected defaults %+v", c)
	}
}

func TestErrors(t *testing.T) {
	_, err := Load(env(map[string]string{
		"VIAFORM_CLOUD_ENV":          "prod",
		"VIAFORM_CLOUD_BLOB_BACKEND": "azure",
		"VIAFORM_CLOUD_ACCESS_TTL":   "soon",
	}))
	if err == nil {
		t.Fatal("want errors")
	}
	for _, want := range []string{"TOKEN_SECRET", "DATABASE_URL", "AZURE_BLOB_URL", "ACCESS_TTL"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("missing %s in %v", want, err)
		}
	}
}
