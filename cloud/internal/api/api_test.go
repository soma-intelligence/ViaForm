package api

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/rs/zerolog"

	"github.com/soma-intelligence/viaform/cloud/internal/app"
	"github.com/soma-intelligence/viaform/cloud/internal/auth"
	"github.com/soma-intelligence/viaform/cloud/internal/blob"
	"github.com/soma-intelligence/viaform/cloud/internal/pack"
	"github.com/soma-intelligence/viaform/cloud/internal/store/memstore"
)

func newServer(t *testing.T) *httptest.Server {
	t.Helper()
	return newServerLogging(t, zerolog.Nop())
}

func newServerLogging(t *testing.T, logger zerolog.Logger) *httptest.Server {
	t.Helper()
	st := memstore.New()
	fs, err := blob.NewFS(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	signer, _ := auth.NewSigner([]byte(strings.Repeat("k", 32)), 15*time.Minute)
	a, err := auth.NewService(st, auth.Config{Signer: signer,
		Argon: auth.Argon2Params{MemoryKiB: 1024, Iterations: 1, Parallelism: 1, SaltLen: 16, KeyLen: 32}, RefreshTTL: time.Hour})
	if err != nil {
		t.Fatal(err)
	}
	s := &Server{Auth: a, App: app.New(st, fs, app.Config{MaxObjectBytes: 1 << 20}), DB: st,
		Logger: logger, MaxPackBytes: 4 << 20, MaxLearnBytes: 1 << 20}
	srv := httptest.NewServer(s.Handler())
	t.Cleanup(srv.Close)
	return srv
}

type client struct {
	t     *testing.T
	base  string
	token string
}

func (c *client) do(method, path string, body any, wantStatus int) map[string]any {
	c.t.Helper()
	var rd io.Reader
	ctype := "application/json"
	switch b := body.(type) {
	case nil:
	case []byte:
		rd, ctype = bytes.NewReader(b), pack.MediaType
	default:
		raw, _ := json.Marshal(b)
		rd = bytes.NewReader(raw)
	}
	req, _ := http.NewRequest(method, c.base+path, rd)
	req.Header.Set("Content-Type", ctype)
	if c.token != "" {
		req.Header.Set("Authorization", "Bearer "+c.token)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		c.t.Fatal(err)
	}
	defer resp.Body.Close()
	raw, _ := io.ReadAll(resp.Body)
	if resp.StatusCode != wantStatus {
		c.t.Fatalf("%s %s: status %d, want %d, body %s", method, path, resp.StatusCode, wantStatus, raw)
	}
	out := map[string]any{}
	if strings.HasPrefix(resp.Header.Get("Content-Type"), "application/json") {
		_ = json.Unmarshal(raw, &out)
	} else {
		out["_raw"] = raw
	}
	return out
}

func sha(b []byte) string { return pack.IDOf(b) }

// mkPack encodes objects into a history pack without refs.
func mkPack(objs ...[]byte) []byte {
	var buf bytes.Buffer
	w, _ := pack.NewWriter(&buf, nil, len(objs))
	for _, o := range objs {
		_ = w.Write(o)
	}
	_ = w.Close()
	return buf.Bytes()
}

func TestEndToEnd(t *testing.T) {
	srv := newServer(t)
	anon := &client{t: t, base: srv.URL}

	anon.do("GET", "/healthz", nil, 200)
	anon.do("GET", "/v1/me", nil, 401)

	reg := anon.do("POST", "/v1/auth/register", map[string]string{"email": "ada@example.com", "password": "long enough pass", "name": "Ada"}, 201)
	anon.do("POST", "/v1/auth/register", map[string]string{"email": "ada@example.com", "password": "long enough pass"}, 409)
	anon.do("POST", "/v1/auth/login", map[string]string{"email": "ada@example.com", "password": "nope nope nope"}, 401)
	ada := &client{t: t, base: srv.URL, token: reg["access_token"].(string)}

	bobReg := anon.do("POST", "/v1/auth/register", map[string]string{"email": "bob@example.com", "password": "another long one"}, 201)
	bob := &client{t: t, base: srv.URL, token: bobReg["access_token"].(string)}

	team := ada.do("POST", "/v1/teams", map[string]string{"name": "Lab"}, 201)
	teamID := team["id"].(string)
	bob.do("GET", "/v1/teams/"+teamID, nil, 404)

	inv := ada.do("POST", "/v1/teams/"+teamID+"/invites", map[string]string{"email": "bob@example.com", "role": "viewer"}, 201)
	bob.do("POST", "/v1/invites/accept", map[string]string{"token": inv["token"].(string)}, 200)
	members := ada.do("GET", "/v1/teams/"+teamID+"/members", nil, 200)
	if len(members["members"].([]any)) != 2 {
		t.Fatalf("members: %v", members)
	}

	proj := ada.do("POST", "/v1/teams/"+teamID+"/projects", map[string]string{"name": "Gripper"}, 201)
	pid := proj["id"].(string)
	bob.do("POST", "/v1/teams/"+teamID+"/projects", map[string]string{"name": "X"}, 403)

	blobA, commit := []byte("blob bytes"), []byte("commit bytes")
	ids := []string{sha(blobA), sha(commit)}
	miss := ada.do("POST", "/v1/projects/"+pid+"/objects/missing", map[string]any{"ids": ids}, 200)
	if len(miss["missing"].([]any)) != 2 {
		t.Fatalf("missing: %v", miss)
	}
	body := mkPack(blobA, commit)
	bob.do("POST", "/v1/projects/"+pid+"/objects", body, 403)
	push := ada.do("POST", "/v1/projects/"+pid+"/objects", body, 200)
	if push["stored"].(float64) != 2 {
		t.Fatalf("push: %v", push)
	}
	push = ada.do("POST", "/v1/projects/"+pid+"/objects", body, 200)
	if push["stored"].(float64) != 0 || push["deduplicated"].(float64) != 2 {
		t.Fatalf("repush: %v", push)
	}

	ada.do("PUT", "/v1/projects/"+pid+"/refs/heads/main", map[string]string{"old": "", "new": ids[1]}, 200)
	conflict := ada.do("PUT", "/v1/projects/"+pid+"/refs/heads/main", map[string]string{"old": "", "new": ids[0]}, 409)
	if conflict["error"] != "ref_conflict" || conflict["current"] != ids[1] {
		t.Fatalf("conflict body: %v", conflict)
	}
	bob.do("PUT", "/v1/projects/"+pid+"/refs/heads/main", map[string]string{"old": ids[1], "new": ids[0]}, 403)
	ref := bob.do("GET", "/v1/projects/"+pid+"/refs/heads/main", nil, 200)
	if ref["target"] != ids[1] {
		t.Fatalf("ref: %v", ref)
	}

	fetched := bob.do("POST", "/v1/projects/"+pid+"/objects/fetch", map[string]any{"ids": ids}, 200)
	r := pack.NewReader(bytes.NewReader(fetched["_raw"].([]byte)), 1<<20)
	if o, err := r.Next(); err != nil || !bytes.Equal(o.Data, blobA) {
		t.Fatalf("fetched pack: %v", err)
	}
	raw := bob.do("GET", "/v1/projects/"+pid+"/objects/"+ids[1], nil, 200)
	if !bytes.Equal(raw["_raw"].([]byte), commit) {
		t.Fatal("single object bytes")
	}
	bob.do("GET", "/v1/projects/"+pid+"/objects/"+sha([]byte("other")), nil, 404)

	learn := `{"schema":"viaform.learn/1","records":[{"schema":"viaform.learn/1","id":"gen-1","consent":{"granted":true,"notice_id":"learn-notice-2026-11-27","notice_sha256":"c0a9f038c9eca66a415ac0bb164959f527786d26633cac4ef3c09c8fc81eafed"},"judge":{"score":0.8}}]}`
	res := bob.do("POST", "/v1/learn/records", json.RawMessage(learn), 200)
	if res["stored"].(float64) != 1 {
		t.Fatalf("learn: %v", res)
	}
	bad := bob.do("POST", "/v1/learn/records", json.RawMessage(strings.Replace(learn, `"granted":true`, `"granted":false`, 1)), 400)
	if !strings.Contains(bad["message"].(string), "consent") {
		t.Fatalf("learn error message: %v", bad)
	}

	measure := `{"schema":"viaform.measure/1","records":[{"schema":"viaform.measure/1","id":"m-1","kind":"scan",` +
		`"consent":{"shared_model":true,"notice_version":"2026-11-27","accepted_utc":"2026-11-20T09:12:00Z"}}]}`
	res = bob.do("POST", "/v1/measure/records", json.RawMessage(measure), 200)
	if res["stored"].(float64) != 1 {
		t.Fatalf("measure: %v", res)
	}
	res = bob.do("POST", "/v1/measure/records", json.RawMessage(measure), 200)
	if res["duplicates"].(float64) != 1 {
		t.Fatalf("measure resend: %v", res)
	}
	bad = bob.do("POST", "/v1/measure/records", json.RawMessage(strings.Replace(measure, `"kind":"scan",`, `"kind":"scan","operator":"op-7",`, 1)), 400)
	if !strings.Contains(bad["message"].(string), "operator") {
		t.Fatalf("measure error message: %v", bad)
	}
	anon.do("POST", "/v1/measure/records", json.RawMessage(measure), 401)

	// Refresh rotates; logout ends the session.
	rt := reg["refresh_token"].(string)
	next := anon.do("POST", "/v1/auth/refresh", map[string]string{"refresh_token": rt}, 200)
	anon.do("POST", "/v1/auth/refresh", map[string]string{"refresh_token": rt}, 401)
	anon.do("POST", "/v1/auth/refresh", map[string]string{"refresh_token": next["refresh_token"].(string)}, 401)

	me := ada.do("GET", "/v1/me", nil, 200)
	if me["user"].(map[string]any)["email"] != "ada@example.com" {
		t.Fatalf("me: %v", me)
	}
	ada.do("PUT", "/v1/teams/"+teamID+"/members/"+me["user"].(map[string]any)["id"].(string), map[string]string{"role": "viewer"}, 409)
}

func TestPackTooLarge(t *testing.T) {
	srv := newServer(t)
	anon := &client{t: t, base: srv.URL}
	reg := anon.do("POST", "/v1/auth/register", map[string]string{"email": "big@example.com", "password": "long enough pass"}, 201)
	c := &client{t: t, base: srv.URL, token: reg["access_token"].(string)}
	team := c.do("POST", "/v1/teams", map[string]string{"name": "T"}, 201)
	proj := c.do("POST", "/v1/teams/"+team["id"].(string)+"/projects", map[string]string{"name": "P"}, 201)

	var objs [][]byte
	for i := range 6 {
		objs = append(objs, bytes.Repeat([]byte{byte(i)}, 900<<10))
	}
	c.do("POST", "/v1/projects/"+proj["id"].(string)+"/objects", mkPack(objs...), 413)

	big := bytes.Repeat([]byte{9}, 2<<20)
	c.do("POST", "/v1/projects/"+proj["id"].(string)+"/objects", mkPack(big), 400)
}

// syncBuffer collects log lines written from the server goroutines.
type syncBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (b *syncBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *syncBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.String()
}

// TestLearnRefusesBadConsent: a record whose consent notice is too long or
// unknown gets a 400 naming the problem, one log line, and nothing stored.
func TestLearnRefusesBadConsent(t *testing.T) {
	var logs syncBuffer
	srv := newServerLogging(t, zerolog.New(&logs))
	anon := &client{t: t, base: srv.URL}
	reg := anon.do("POST", "/v1/auth/register", map[string]string{"email": "eve@example.com", "password": "long enough pass"}, 201)
	eve := &client{t: t, base: srv.URL, token: reg["access_token"].(string)}

	batch := func(id, noticeID string) json.RawMessage {
		return json.RawMessage(`{"schema":"viaform.learn/1","records":[{"schema":"viaform.learn/1","id":"` + id + `",` +
			`"consent":{"granted":true,"notice_id":"` + noticeID + `","notice_sha256":"c0a9f038c9eca66a415ac0bb164959f527786d26633cac4ef3c09c8fc81eafed"}}]}`)
	}
	long := strings.Repeat("viaform-learns-from-the-parts-it-generates-", 3)
	cases := []struct{ noticeID, reason, says string }{
		{long, "notice_id_too_long", "longer than 64 bytes"},
		{"learn-notice-1999-01-01", "notice_id_unknown", "not a known notice"},
		{"", "notice_id_missing", "notice_id is missing"},
	}
	for i, c := range cases {
		before := strings.Count(logs.String(), "learn_consent_rejected")
		bad := eve.do("POST", "/v1/learn/records", batch("gen-bad", c.noticeID), 400)
		if bad["error"] != "invalid" || !strings.Contains(bad["message"].(string), "record 0: consent.notice_") || !strings.Contains(bad["message"].(string), c.says) {
			t.Fatalf("case %d: error body %v", i, bad)
		}
		out := logs.String()
		if n := strings.Count(out, "learn_consent_rejected") - before; n != 1 {
			t.Fatalf("case %d: want one learn_consent_rejected line, got %d in %s", i, n, out)
		}
		if !strings.Contains(out, `"reason":"`+c.reason+`"`) {
			t.Fatalf("case %d: log misses reason %s: %s", i, c.reason, out)
		}
	}
	if strings.Contains(logs.String(), long) {
		t.Fatal("the log carries the rejected notice")
	}
	// Nothing was stored: the same id under a good notice is new.
	res := eve.do("POST", "/v1/learn/records", batch("gen-bad", "learn-notice-2026-11-27"), 200)
	if res["stored"].(float64) != 1 {
		t.Fatalf("a refused record was stored: %v", res)
	}
}
