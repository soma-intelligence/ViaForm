// Package api is the HTTP JSON interface of the service. See API.md.
package api

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"strings"
	"time"

	"github.com/rs/zerolog"

	"github.com/soma-intelligence/viaform/cloud/internal/app"
	"github.com/soma-intelligence/viaform/cloud/internal/auth"
	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/learn"
	"github.com/soma-intelligence/viaform/cloud/internal/logging"
	"github.com/soma-intelligence/viaform/cloud/internal/logging/httplog"
)

// Pinger is the liveness check of the database.
type Pinger interface {
	Ping(ctx context.Context) error
}

// Server wires the services to routes.
type Server struct {
	Auth          *auth.Service
	App           *app.App
	DB            Pinger
	Logger        zerolog.Logger
	MaxPackBytes  int64
	MaxLearnBytes int64
	// MaxMeasureBytes bounds a measurement batch (default 16 MiB).
	MaxMeasureBytes int64
}

// maxJSONBytes bounds every small JSON body (auth, teams, refs, id lists).
const maxJSONBytes = 2 << 20

// Handler returns the full HTTP handler, logging middleware included.
func (s *Server) Handler() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /healthz", s.healthz)

	mux.HandleFunc("POST /v1/auth/register", s.register)
	mux.HandleFunc("POST /v1/auth/login", s.login)
	mux.HandleFunc("POST /v1/auth/refresh", s.refresh)
	mux.HandleFunc("POST /v1/auth/logout", s.logout)
	mux.HandleFunc("GET /v1/me", s.authed(s.me))

	mux.HandleFunc("POST /v1/teams", s.authed(s.createTeam))
	mux.HandleFunc("GET /v1/teams", s.authed(s.listTeams))
	mux.HandleFunc("GET /v1/teams/{team}", s.authed(s.getTeam))
	mux.HandleFunc("GET /v1/teams/{team}/members", s.authed(s.listMembers))
	mux.HandleFunc("PUT /v1/teams/{team}/members/{user}", s.authed(s.setRole))
	mux.HandleFunc("DELETE /v1/teams/{team}/members/{user}", s.authed(s.removeMember))
	mux.HandleFunc("POST /v1/teams/{team}/invites", s.authed(s.invite))
	mux.HandleFunc("POST /v1/invites/accept", s.authed(s.acceptInvite))

	mux.HandleFunc("POST /v1/teams/{team}/projects", s.authed(s.createProject))
	mux.HandleFunc("GET /v1/teams/{team}/projects", s.authed(s.listProjects))
	mux.HandleFunc("GET /v1/projects/{project}", s.authed(s.getProject))

	mux.HandleFunc("POST /v1/projects/{project}/objects/missing", s.authed(s.missing))
	mux.HandleFunc("POST /v1/projects/{project}/objects", s.authed(s.push))
	mux.HandleFunc("POST /v1/projects/{project}/objects/fetch", s.authed(s.fetch))
	mux.HandleFunc("GET /v1/projects/{project}/objects/{id}", s.authed(s.object))

	mux.HandleFunc("GET /v1/projects/{project}/refs", s.authed(s.listRefs))
	mux.HandleFunc("GET /v1/projects/{project}/refs/{name...}", s.authed(s.getRef))
	mux.HandleFunc("PUT /v1/projects/{project}/refs/{name...}", s.authed(s.updateRef))

	mux.HandleFunc("POST /v1/learn/records", s.authed(s.submitLearn))
	mux.HandleFunc("POST /v1/measure/records", s.authed(s.submitMeasure))

	return httplog.Middleware(s.Logger, "api")(mux)
}

type authedFunc func(w http.ResponseWriter, r *http.Request, userID string)

// authed checks the bearer access token, tags the logs with the user id and
// calls h.
func (s *Server) authed(h authedFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		tok, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
		if !ok || tok == "" {
			s.fail(w, r, domain.ErrUnauthorized)
			return
		}
		uid, err := s.Auth.Authenticate(tok)
		if err != nil {
			s.fail(w, r, err)
			return
		}
		ctx := logging.WithUserID(r.Context(), uid)
		httplog.SetUserID(ctx, uid)
		h(w, r.WithContext(ctx), uid)
	}
}

// Responses

type errorBody struct {
	Error   string  `json:"error"`
	Message string  `json:"message,omitempty"`
	Current *string `json:"current,omitempty"`
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

// fail maps an error to a status. It is the one place a request error is
// logged: 5xx at error, a client that left at debug, the rest not at all
// (the access line already records the 4xx).
func (s *Server) fail(w http.ResponseWriter, r *http.Request, err error) {
	var conflict *domain.RefConflictError
	var tooBig *http.MaxBytesError
	switch {
	case errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded):
		logging.Ctx(r.Context()).Debug().Err(err).Msg("request_canceled")
		writeJSON(w, http.StatusServiceUnavailable, errorBody{Error: "canceled"})
	case errors.As(err, &tooBig):
		writeJSON(w, http.StatusRequestEntityTooLarge, errorBody{Error: "too_large", Message: "request body exceeds the limit"})
	case errors.As(err, &conflict):
		cur := conflict.Current
		writeJSON(w, http.StatusConflict, errorBody{Error: "ref_conflict", Message: "the ref changed, fetch and retry", Current: &cur})
	case errors.Is(err, domain.ErrInvalid):
		writeJSON(w, http.StatusBadRequest, errorBody{Error: "invalid", Message: strings.TrimPrefix(err.Error(), domain.ErrInvalid.Error()+": ")})
	case errors.Is(err, domain.ErrUnauthorized):
		writeJSON(w, http.StatusUnauthorized, errorBody{Error: "unauthorized"})
	case errors.Is(err, domain.ErrForbidden):
		writeJSON(w, http.StatusForbidden, errorBody{Error: "forbidden"})
	case errors.Is(err, domain.ErrNotFound):
		writeJSON(w, http.StatusNotFound, errorBody{Error: "not_found"})
	case errors.Is(err, domain.ErrLastOwner):
		writeJSON(w, http.StatusConflict, errorBody{Error: "last_owner", Message: "a team keeps at least one owner"})
	case errors.Is(err, domain.ErrConflict):
		writeJSON(w, http.StatusConflict, errorBody{Error: "conflict"})
	default:
		logging.Ctx(r.Context()).Error().Err(err).Str("route", r.Pattern).Msg("request_failed")
		writeJSON(w, http.StatusInternalServerError, errorBody{Error: "internal"})
	}
}

func decode(w http.ResponseWriter, r *http.Request, v any) error {
	r.Body = http.MaxBytesReader(w, r.Body, maxJSONBytes)
	if err := json.NewDecoder(r.Body).Decode(v); err != nil {
		var tooBig *http.MaxBytesError
		if errors.As(err, &tooBig) {
			return err
		}
		return domain.Invalidf("body is not valid JSON")
	}
	return nil
}

// JSON shapes

type userJSON struct {
	ID        string    `json:"id"`
	Email     string    `json:"email"`
	Name      string    `json:"name"`
	CreatedAt time.Time `json:"created_at"`
}

func toUser(u domain.User) userJSON {
	return userJSON{ID: u.ID, Email: u.Email, Name: u.Name, CreatedAt: u.CreatedAt}
}

type tokensJSON struct {
	AccessToken      string    `json:"access_token"`
	TokenType        string    `json:"token_type"`
	AccessExpiresAt  time.Time `json:"access_expires_at"`
	RefreshToken     string    `json:"refresh_token"`
	RefreshExpiresAt time.Time `json:"refresh_expires_at"`
	User             userJSON  `json:"user"`
}

func toTokens(t auth.Tokens) tokensJSON {
	return tokensJSON{AccessToken: t.AccessToken, TokenType: "Bearer", AccessExpiresAt: t.AccessExpiresAt,
		RefreshToken: t.RefreshToken, RefreshExpiresAt: t.RefreshExpiresAt, User: toUser(t.User)}
}

type teamJSON struct {
	ID        string    `json:"id"`
	Name      string    `json:"name"`
	Role      string    `json:"role,omitempty"`
	CreatedAt time.Time `json:"created_at"`
}

func toTeam(t domain.Team, role domain.Role) teamJSON {
	return teamJSON{ID: t.ID, Name: t.Name, Role: string(role), CreatedAt: t.CreatedAt}
}

type memberJSON struct {
	UserID   string    `json:"user_id"`
	Email    string    `json:"email"`
	Name     string    `json:"name"`
	Role     string    `json:"role"`
	JoinedAt time.Time `json:"joined_at"`
}

type projectJSON struct {
	ID        string    `json:"id"`
	TeamID    string    `json:"team_id"`
	Name      string    `json:"name"`
	Role      string    `json:"role,omitempty"`
	CreatedAt time.Time `json:"created_at"`
}

func toProject(p domain.Project, role domain.Role) projectJSON {
	return projectJSON{ID: p.ID, TeamID: p.TeamID, Name: p.Name, Role: string(role), CreatedAt: p.CreatedAt}
}

type refJSON struct {
	Name      string    `json:"name"`
	Target    string    `json:"target"`
	UpdatedAt time.Time `json:"updated_at"`
	UpdatedBy string    `json:"updated_by"`
}

func toRef(r domain.Ref) refJSON {
	return refJSON{Name: r.Name, Target: r.Target, UpdatedAt: r.UpdatedAt, UpdatedBy: r.UpdatedBy}
}

// Health

func (s *Server) healthz(w http.ResponseWriter, r *http.Request) {
	ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
	defer cancel()
	if err := s.DB.Ping(ctx); err != nil {
		logging.Ctx(r.Context()).Warn().Err(err).Msg("health_database_down")
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"status": "degraded", "database": "down"})
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"status": "ok"})
}

// Auth

type credentialsReq struct {
	Email    string `json:"email"`
	Password string `json:"password"`
	Name     string `json:"name"`
}

type refreshReq struct {
	RefreshToken string `json:"refresh_token"`
}

func (s *Server) register(w http.ResponseWriter, r *http.Request) {
	var req credentialsReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	t, err := s.Auth.Register(r.Context(), req.Email, req.Password, req.Name)
	if errors.Is(err, domain.ErrConflict) {
		writeJSON(w, http.StatusConflict, errorBody{Error: "email_taken"})
		return
	}
	if err != nil {
		s.fail(w, r, err)
		return
	}
	logging.Ctx(r.Context()).Info().Str("user_id", t.User.ID).Msg("user_registered")
	writeJSON(w, http.StatusCreated, toTokens(t))
}

func (s *Server) login(w http.ResponseWriter, r *http.Request) {
	var req credentialsReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	t, err := s.Auth.Login(r.Context(), req.Email, req.Password)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, toTokens(t))
}

func (s *Server) refresh(w http.ResponseWriter, r *http.Request) {
	var req refreshReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	t, err := s.Auth.Refresh(r.Context(), req.RefreshToken)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, toTokens(t))
}

func (s *Server) logout(w http.ResponseWriter, r *http.Request) {
	var req refreshReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	if err := s.Auth.Logout(r.Context(), req.RefreshToken); err != nil {
		s.fail(w, r, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) me(w http.ResponseWriter, r *http.Request, uid string) {
	u, err := s.Auth.User(r.Context(), uid)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	teams, err := s.App.Teams(r.Context(), uid)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	out := make([]teamJSON, 0, len(teams))
	for _, t := range teams {
		out = append(out, toTeam(t.Team, t.Role))
	}
	writeJSON(w, http.StatusOK, map[string]any{"user": toUser(u), "teams": out})
}

// Teams

type nameReq struct {
	Name string `json:"name"`
}

func (s *Server) createTeam(w http.ResponseWriter, r *http.Request, uid string) {
	var req nameReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	t, err := s.App.CreateTeam(r.Context(), uid, req.Name)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusCreated, toTeam(t, domain.RoleOwner))
}

func (s *Server) listTeams(w http.ResponseWriter, r *http.Request, uid string) {
	teams, err := s.App.Teams(r.Context(), uid)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	out := make([]teamJSON, 0, len(teams))
	for _, t := range teams {
		out = append(out, toTeam(t.Team, t.Role))
	}
	writeJSON(w, http.StatusOK, map[string]any{"teams": out})
}

func (s *Server) getTeam(w http.ResponseWriter, r *http.Request, uid string) {
	t, err := s.App.Team(r.Context(), uid, r.PathValue("team"))
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, toTeam(t.Team, t.Role))
}

func (s *Server) listMembers(w http.ResponseWriter, r *http.Request, uid string) {
	ms, err := s.App.Members(r.Context(), uid, r.PathValue("team"))
	if err != nil {
		s.fail(w, r, err)
		return
	}
	out := make([]memberJSON, 0, len(ms))
	for _, m := range ms {
		out = append(out, memberJSON{UserID: m.UserID, Email: m.Email, Name: m.Name, Role: string(m.Role), JoinedAt: m.JoinedAt})
	}
	writeJSON(w, http.StatusOK, map[string]any{"members": out})
}

type roleReq struct {
	Role string `json:"role"`
}

func (s *Server) setRole(w http.ResponseWriter, r *http.Request, uid string) {
	var req roleReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	role, err := domain.ParseRole(req.Role)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	if err := s.App.SetRole(r.Context(), uid, r.PathValue("team"), r.PathValue("user"), role); err != nil {
		s.fail(w, r, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) removeMember(w http.ResponseWriter, r *http.Request, uid string) {
	if err := s.App.RemoveMember(r.Context(), uid, r.PathValue("team"), r.PathValue("user")); err != nil {
		s.fail(w, r, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

type inviteReq struct {
	Email string `json:"email"`
	Role  string `json:"role"`
}

func (s *Server) invite(w http.ResponseWriter, r *http.Request, uid string) {
	var req inviteReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	role, err := domain.ParseRole(req.Role)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	inv, secret, err := s.App.Invite(r.Context(), uid, r.PathValue("team"), req.Email, role)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	logging.Ctx(r.Context()).Info().Str("team_id", inv.TeamID).Str("invite_id", inv.ID).Msg("invite_created")
	writeJSON(w, http.StatusCreated, map[string]any{
		"id": inv.ID, "team_id": inv.TeamID, "email": inv.Email, "role": inv.Role,
		"expires_at": inv.ExpiresAt, "token": secret,
	})
}

type tokenReq struct {
	Token string `json:"token"`
}

func (s *Server) acceptInvite(w http.ResponseWriter, r *http.Request, uid string) {
	var req tokenReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	t, err := s.App.AcceptInvite(r.Context(), uid, req.Token)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, toTeam(t.Team, t.Role))
}

// Projects

func (s *Server) createProject(w http.ResponseWriter, r *http.Request, uid string) {
	var req nameReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	p, err := s.App.CreateProject(r.Context(), uid, r.PathValue("team"), req.Name)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusCreated, toProject(p, ""))
}

func (s *Server) listProjects(w http.ResponseWriter, r *http.Request, uid string) {
	ps, err := s.App.Projects(r.Context(), uid, r.PathValue("team"))
	if err != nil {
		s.fail(w, r, err)
		return
	}
	out := make([]projectJSON, 0, len(ps))
	for _, p := range ps {
		out = append(out, toProject(p, ""))
	}
	writeJSON(w, http.StatusOK, map[string]any{"projects": out})
}

func (s *Server) getProject(w http.ResponseWriter, r *http.Request, uid string) {
	p, role, err := s.App.Project(r.Context(), uid, r.PathValue("project"), domain.RoleViewer)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, toProject(p, role))
}

// Objects

type idsReq struct {
	IDs []string `json:"ids"`
}

func (s *Server) missing(w http.ResponseWriter, r *http.Request, uid string) {
	var req idsReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	m, err := s.App.Missing(r.Context(), uid, r.PathValue("project"), req.IDs)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"missing": m})
}

func (s *Server) push(w http.ResponseWriter, r *http.Request, uid string) {
	r.Body = http.MaxBytesReader(w, r.Body, s.MaxPackBytes)
	res, err := s.App.Push(r.Context(), uid, r.PathValue("project"), r.Body)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	logging.Ctx(r.Context()).Info().Str("project_id", r.PathValue("project")).
		Int("count", res.Received).Int("added", res.Stored).Int("skipped", res.Deduplicated).
		Msg("objects_pushed")
	writeJSON(w, http.StatusOK, map[string]int{
		"received": res.Received, "stored": res.Stored, "deduplicated": res.Deduplicated, "linked": res.Linked,
	})
}

// countingWriter remembers whether anything reached the client, so a failure
// before the first byte can still become a JSON error.
type countingWriter struct {
	w http.ResponseWriter
	n int64
}

func (c *countingWriter) Write(p []byte) (int, error) {
	if c.n == 0 {
		c.w.Header().Set("Content-Type", "application/x-viaform-pack")
	}
	n, err := c.w.Write(p)
	c.n += int64(n)
	return n, err
}

func (s *Server) fetch(w http.ResponseWriter, r *http.Request, uid string) {
	var req idsReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	cw := &countingWriter{w: w}
	err := s.App.Fetch(r.Context(), uid, r.PathValue("project"), req.IDs, cw)
	if err == nil {
		return
	}
	if cw.n == 0 {
		s.fail(w, r, err)
		return
	}
	// Mid-stream: the status is sent. The pack lacks its end marker, which
	// the client reads as a truncated transfer.
	if errors.Is(err, context.Canceled) {
		logging.Ctx(r.Context()).Debug().Err(err).Msg("fetch_canceled")
		return
	}
	logging.Ctx(r.Context()).Error().Err(err).Msg("fetch_stream_failed")
}

func (s *Server) object(w http.ResponseWriter, r *http.Request, uid string) {
	data, err := s.App.Object(r.Context(), uid, r.PathValue("project"), r.PathValue("id"))
	if err != nil {
		s.fail(w, r, err)
		return
	}
	w.Header().Set("Content-Type", "application/octet-stream")
	w.Header().Set("Cache-Control", "private, max-age=31536000, immutable")
	_, _ = w.Write(data)
}

// Refs

func (s *Server) listRefs(w http.ResponseWriter, r *http.Request, uid string) {
	refs, err := s.App.Refs(r.Context(), uid, r.PathValue("project"))
	if err != nil {
		s.fail(w, r, err)
		return
	}
	out := make([]refJSON, 0, len(refs))
	for _, ref := range refs {
		out = append(out, toRef(ref))
	}
	writeJSON(w, http.StatusOK, map[string]any{"refs": out})
}

func (s *Server) getRef(w http.ResponseWriter, r *http.Request, uid string) {
	ref, err := s.App.Ref(r.Context(), uid, r.PathValue("project"), r.PathValue("name"))
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, toRef(ref))
}

type casReq struct {
	Old string `json:"old"`
	New string `json:"new"`
}

func (s *Server) updateRef(w http.ResponseWriter, r *http.Request, uid string) {
	var req casReq
	if err := decode(w, r, &req); err != nil {
		s.fail(w, r, err)
		return
	}
	project, name := r.PathValue("project"), r.PathValue("name")
	if err := s.App.UpdateRef(r.Context(), uid, project, name, req.Old, req.New); err != nil {
		s.fail(w, r, err)
		return
	}
	if req.New == "" {
		w.WriteHeader(http.StatusNoContent)
		return
	}
	ref, err := s.App.Ref(r.Context(), uid, project, name)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	writeJSON(w, http.StatusOK, toRef(ref))
}

// Learning

func (s *Server) submitLearn(w http.ResponseWriter, r *http.Request, uid string) {
	r.Body = http.MaxBytesReader(w, r.Body, s.MaxLearnBytes)
	body, err := io.ReadAll(r.Body)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	res, err := s.App.SubmitLearn(r.Context(), uid, body)
	if err != nil {
		// A consent refusal is a 4xx that fail does not log; it is logged here,
		// once, so a client sending bad notices shows up in the service logs.
		if ce, ok := learn.ConsentError(err); ok {
			logging.Ctx(r.Context()).Info().Int("record_index", ce.Index).Str("reason", ce.Code).
				Msg("learn_consent_rejected")
		}
		s.fail(w, r, err)
		return
	}
	logging.Ctx(r.Context()).Info().Int("count", res.Received).Int("added", res.Stored).Int("skipped", res.Duplicates).
		Msg("learn_records_received")
	writeJSON(w, http.StatusOK, map[string]int{"received": res.Received, "stored": res.Stored, "duplicates": res.Duplicates})
}

// Measurements

func (s *Server) submitMeasure(w http.ResponseWriter, r *http.Request, uid string) {
	limit := s.MaxMeasureBytes
	if limit <= 0 {
		limit = 16 << 20
	}
	r.Body = http.MaxBytesReader(w, r.Body, limit)
	body, err := io.ReadAll(r.Body)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	res, err := s.App.SubmitMeasure(r.Context(), uid, body)
	if err != nil {
		s.fail(w, r, err)
		return
	}
	logging.Ctx(r.Context()).Info().Int("count", res.Received).Int("added", res.Stored).Int("skipped", res.Duplicates).
		Msg("measure_records_received")
	writeJSON(w, http.StatusOK, map[string]int{"received": res.Received, "stored": res.Stored, "duplicates": res.Duplicates})
}
