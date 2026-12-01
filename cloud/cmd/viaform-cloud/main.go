// Command viaform-cloud runs the ViaForm cloud service: accounts, teams,
// history object sync, learning and measurement record intake. Configuration comes from
// VIAFORM_CLOUD_* environment variables (see README.md).
package main

import (
	"context"
	"errors"
	"net/http"
	"os"
	"os/signal"
	"syscall"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/api"
	"github.com/soma-intelligence/viaform/cloud/internal/app"
	"github.com/soma-intelligence/viaform/cloud/internal/auth"
	"github.com/soma-intelligence/viaform/cloud/internal/blob"
	"github.com/soma-intelligence/viaform/cloud/internal/config"
	"github.com/soma-intelligence/viaform/cloud/internal/logging"
	"github.com/soma-intelligence/viaform/cloud/internal/store"
	"github.com/soma-intelligence/viaform/cloud/internal/store/memstore"
	"github.com/soma-intelligence/viaform/cloud/internal/store/pgstore"
	"github.com/soma-intelligence/viaform/cloud/migrations"
)

func main() {
	cfg, cfgErr := config.Load(os.Getenv)
	logging.Init(logging.Options{Service: "viaform-cloud", Version: cfg.Version, Env: cfg.Env})
	log := logging.Module("main")
	if cfgErr != nil {
		log.Fatal().Err(cfgErr).Msg("config_invalid")
	}

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	var st store.Store
	if cfg.DatabaseURL == "" {
		log.Warn().Msg("store_memory_dev_only")
		st = memstore.New()
	} else {
		pg, err := pgstore.Open(ctx, cfg.DatabaseURL)
		if err != nil {
			log.Fatal().Err(err).Msg("database_unreachable")
		}
		applied, err := pgstore.Migrate(ctx, pg.Pool(), migrations.FS)
		if err != nil {
			log.Fatal().Err(err).Msg("migration_failed")
		}
		log.Info().Strs("applied", applied).Int("count", len(applied)).Msg("migrations_applied")
		st = pg
	}
	defer st.Close()

	var blobs blob.Store
	var err error
	switch cfg.BlobBackend {
	case "azure":
		blobs, err = blob.NewAzure(cfg.AzureBlobURL, cfg.AzureContainer)
	default:
		blobs, err = blob.NewFS(cfg.BlobDir)
	}
	if err != nil {
		log.Fatal().Err(err).Msg("blob_store_failed")
	}

	signer, err := auth.NewSigner(cfg.TokenSecret, cfg.AccessTTL)
	if err != nil {
		log.Fatal().Err(err).Msg("token_signer_failed")
	}
	authSvc, err := auth.NewService(st, auth.Config{Signer: signer, Argon: auth.DefaultArgon2, RefreshTTL: cfg.RefreshTTL})
	if err != nil {
		log.Fatal().Err(err).Msg("auth_service_failed")
	}
	appSvc := app.New(st, blobs, app.Config{InviteTTL: cfg.InviteTTL, MaxObjectBytes: cfg.MaxObjectBytes})

	srv := &api.Server{
		Auth: authSvc, App: appSvc, DB: st, Logger: logging.Module("api"),
		MaxPackBytes: cfg.MaxPackBytes, MaxLearnBytes: cfg.MaxLearnBytes, MaxMeasureBytes: cfg.MaxMeasureBytes,
	}
	httpSrv := &http.Server{
		Addr:              cfg.Addr,
		Handler:           srv.Handler(),
		ReadHeaderTimeout: 10 * time.Second,
		IdleTimeout:       120 * time.Second,
	}

	errc := make(chan error, 1)
	go func() { errc <- httpSrv.ListenAndServe() }()
	log.Info().Str("addr", cfg.Addr).Str("blob_backend", cfg.BlobBackend).Bool("database", cfg.DatabaseURL != "").
		Msg("service_started")

	select {
	case err := <-errc:
		if !errors.Is(err, http.ErrServerClosed) {
			log.Error().Err(err).Msg("http_server_failed")
			os.Exit(1)
		}
	case <-ctx.Done():
	}
	shutdownCtx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	if err := httpSrv.Shutdown(shutdownCtx); err != nil {
		log.Error().Err(err).Msg("http_shutdown_failed")
	}
	log.Info().Msg("service_stopped")
}
