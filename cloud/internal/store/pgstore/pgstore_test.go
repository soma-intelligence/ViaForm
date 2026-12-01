package pgstore

import (
	"context"
	"fmt"
	"os"
	"strings"
	"testing"

	"github.com/jackc/pgx/v5"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/store"
	"github.com/soma-intelligence/viaform/cloud/internal/store/storetest"
	"github.com/soma-intelligence/viaform/cloud/migrations"
)

// Integration tests run against a real Postgres when
// VIAFORM_CLOUD_TEST_DATABASE_URL is set (docker compose up -d db, see
// README.md). Each subtest gets a fresh schema, so runs never collide.
func testURL(t *testing.T) string {
	url := os.Getenv("VIAFORM_CLOUD_TEST_DATABASE_URL")
	if url == "" {
		t.Skip("VIAFORM_CLOUD_TEST_DATABASE_URL not set; the memstore runs the same contract")
	}
	return url
}

// freshStore creates a schema, points the pool's search_path at it, migrates
// and drops the schema at the end of the test.
func freshStore(t *testing.T, url string) *Store {
	t.Helper()
	ctx := context.Background()
	schema := "t_" + domain.NewID()[:12]
	admin, err := pgx.Connect(ctx, url)
	if err != nil {
		t.Fatalf("connect: %v", err)
	}
	if _, err := admin.Exec(ctx, "CREATE SCHEMA "+schema); err != nil {
		t.Fatalf("create schema: %v", err)
	}
	t.Cleanup(func() {
		_, _ = admin.Exec(context.Background(), "DROP SCHEMA "+schema+" CASCADE")
		_ = admin.Close(context.Background())
	})
	// pgx passes unknown URL parameters to the server as runtime params.
	s, err := Open(ctx, fmt.Sprintf("%s%ssearch_path=%s", url, sep(url), schema))
	if err != nil {
		t.Fatalf("open: %v", err)
	}
	t.Cleanup(s.Close)
	if _, err := Migrate(ctx, s.Pool(), migrations.FS); err != nil {
		t.Fatalf("migrate: %v", err)
	}
	return s
}

func sep(url string) string {
	if strings.Contains(url, "?") {
		return "&"
	}
	return "?"
}

func TestContractPostgres(t *testing.T) {
	url := testURL(t)
	storetest.Run(t, func(t *testing.T) store.Store { return freshStore(t, url) })
}

func TestMigrateIsIdempotent(t *testing.T) {
	url := testURL(t)
	s := freshStore(t, url)
	applied, err := Migrate(context.Background(), s.Pool(), migrations.FS)
	if err != nil || len(applied) != 0 {
		t.Fatalf("second migrate: %v %v", err, applied)
	}
}
