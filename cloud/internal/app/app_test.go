package app

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"testing"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/blob"
	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/pack"
	"github.com/soma-intelligence/viaform/cloud/internal/store/memstore"
)

var t0 = time.Date(2026, 11, 27, 12, 0, 0, 0, time.UTC)

type fixture struct {
	app   *App
	st    *memstore.Store
	blobs *countingBlobs
}

// countingBlobs counts real writes, to prove deduplication.
type countingBlobs struct {
	blob.Store
	puts int
}

func (c *countingBlobs) Put(ctx context.Context, key string, data []byte) (bool, error) {
	w, err := c.Store.Put(ctx, key, data)
	if w {
		c.puts++
	}
	return w, err
}

func newFixture(t *testing.T) *fixture {
	t.Helper()
	fs, err := blob.NewFS(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	cb := &countingBlobs{Store: fs}
	st := memstore.New()
	return &fixture{app: New(st, cb, Config{Now: func() time.Time { return t0 }, MaxObjectBytes: 1 << 20}), st: st, blobs: cb}
}

func (f *fixture) user(t *testing.T, email string) string {
	t.Helper()
	id := domain.NewID()
	if err := f.st.CreateUser(context.Background(), domain.User{ID: id, Email: email, CreatedAt: t0}, "h"); err != nil {
		t.Fatal(err)
	}
	return id
}

// join adds userID to team with role through a real invite.
func (f *fixture) join(t *testing.T, owner, teamID, userID, email string, role domain.Role) {
	t.Helper()
	ctx := context.Background()
	_, secret, err := f.app.Invite(ctx, owner, teamID, email, role)
	if err != nil {
		t.Fatalf("invite: %v", err)
	}
	if _, err := f.app.AcceptInvite(ctx, userID, secret); err != nil {
		t.Fatalf("accept: %v", err)
	}
}

func sha(data []byte) string {
	s := sha256.Sum256(data)
	return "sha256:" + hex.EncodeToString(s[:])
}

func mkPack(t *testing.T, objs ...[]byte) *bytes.Buffer {
	t.Helper()
	var buf bytes.Buffer
	w := pack.NewWriter(&buf)
	for _, o := range objs {
		if err := w.Write(pack.Object{ID: sha(o), Data: o}); err != nil {
			t.Fatal(err)
		}
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return &buf
}

func TestRoles(t *testing.T) {
	f := newFixture(t)
	ctx := context.Background()
	owner := f.user(t, "owner@example.com")
	editor := f.user(t, "editor@example.com")
	viewer := f.user(t, "viewer@example.com")
	stranger := f.user(t, "stranger@example.com")

	team, err := f.app.CreateTeam(ctx, owner, "Lab")
	if err != nil {
		t.Fatal(err)
	}
	f.join(t, owner, team.ID, editor, "editor@example.com", domain.RoleEditor)
	f.join(t, owner, team.ID, viewer, "viewer@example.com", domain.RoleViewer)

	// Inviting: owners only.
	if _, _, err := f.app.Invite(ctx, editor, team.ID, "x@example.com", domain.RoleViewer); !errors.Is(err, domain.ErrForbidden) {
		t.Fatalf("editor invite: %v", err)
	}
	// Strangers see nothing (not found rather than forbidden).
	if _, err := f.app.Team(ctx, stranger, team.ID); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("stranger team: %v", err)
	}
	// Projects: editor creates, viewer cannot.
	p, err := f.app.CreateProject(ctx, editor, team.ID, "Gripper")
	if err != nil {
		t.Fatalf("editor create project: %v", err)
	}
	if _, err := f.app.CreateProject(ctx, viewer, team.ID, "Nope"); !errors.Is(err, domain.ErrForbidden) {
		t.Fatalf("viewer create project: %v", err)
	}
	// Push: editor yes, viewer no; viewer can read.
	if _, err := f.app.Push(ctx, viewer, p.ID, mkPack(t, []byte("a"))); !errors.Is(err, domain.ErrForbidden) {
		t.Fatalf("viewer push: %v", err)
	}
	if _, err := f.app.Push(ctx, editor, p.ID, mkPack(t, []byte("a"))); err != nil {
		t.Fatalf("editor push: %v", err)
	}
	if _, err := f.app.Object(ctx, viewer, p.ID, sha([]byte("a"))); err != nil {
		t.Fatalf("viewer read: %v", err)
	}
	if _, err := f.app.Object(ctx, stranger, p.ID, sha([]byte("a"))); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("stranger read: %v", err)
	}
	// Refs: viewer cannot move them.
	if err := f.app.UpdateRef(ctx, viewer, p.ID, "main", "", sha([]byte("a"))); !errors.Is(err, domain.ErrForbidden) {
		t.Fatalf("viewer ref: %v", err)
	}
	// Roles: only owners change them; the last owner cannot step down.
	if err := f.app.SetRole(ctx, editor, team.ID, viewer, domain.RoleEditor); !errors.Is(err, domain.ErrForbidden) {
		t.Fatalf("editor set role: %v", err)
	}
	if err := f.app.SetRole(ctx, owner, team.ID, owner, domain.RoleViewer); !errors.Is(err, domain.ErrLastOwner) {
		t.Fatalf("last owner demotion: %v", err)
	}
	if err := f.app.SetRole(ctx, owner, team.ID, viewer, domain.RoleEditor); err != nil {
		t.Fatalf("owner set role: %v", err)
	}
	// Anyone may leave; only owners remove others.
	if err := f.app.RemoveMember(ctx, editor, team.ID, viewer); !errors.Is(err, domain.ErrForbidden) {
		t.Fatalf("editor remove other: %v", err)
	}
	if err := f.app.RemoveMember(ctx, editor, team.ID, editor); err != nil {
		t.Fatalf("leave: %v", err)
	}
	if _, err := f.app.Projects(ctx, editor, team.ID); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("left member still reads: %v", err)
	}
}

func TestInviteRules(t *testing.T) {
	f := newFixture(t)
	ctx := context.Background()
	owner := f.user(t, "o@example.com")
	guest := f.user(t, "guest@example.com")
	other := f.user(t, "other@example.com")
	team, _ := f.app.CreateTeam(ctx, owner, "T")

	_, secret, err := f.app.Invite(ctx, owner, team.ID, "Guest@Example.com", domain.RoleEditor)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.app.AcceptInvite(ctx, other, secret); !errors.Is(err, domain.ErrForbidden) {
		t.Fatalf("wrong email accepted: %v", err)
	}
	got, err := f.app.AcceptInvite(ctx, guest, secret)
	if err != nil || got.Role != domain.RoleEditor {
		t.Fatalf("accept: %v %+v", err, got)
	}
	if _, err := f.app.AcceptInvite(ctx, guest, secret); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("reused invite: %v", err)
	}
	if _, err := f.app.AcceptInvite(ctx, guest, "vfi_unknown"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("unknown invite: %v", err)
	}
	// Expired.
	_, secret2, _ := f.app.Invite(ctx, owner, team.ID, "other@example.com", domain.RoleViewer)
	f.app.now = func() time.Time { return t0.Add(8 * 24 * time.Hour) }
	if _, err := f.app.AcceptInvite(ctx, other, secret2); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("expired invite: %v", err)
	}
}

func TestPushDeduplicates(t *testing.T) {
	f := newFixture(t)
	ctx := context.Background()
	u := f.user(t, "d@example.com")
	team, _ := f.app.CreateTeam(ctx, u, "T")
	p1, _ := f.app.CreateProject(ctx, u, team.ID, "One")
	p2, _ := f.app.CreateProject(ctx, u, team.ID, "Two")
	a, b, c := []byte("blob a"), []byte("tree b"), []byte("commit c")

	res, err := f.app.Push(ctx, u, p1.ID, mkPack(t, a, b, a))
	if err != nil {
		t.Fatal(err)
	}
	if res.Received != 3 || res.Stored != 2 || res.Deduplicated != 1 || res.Linked != 2 {
		t.Fatalf("first push: %+v", res)
	}
	missing, err := f.app.Missing(ctx, u, p1.ID, []string{sha(a), sha(b), sha(c), sha(c)})
	if err != nil || len(missing) != 1 || missing[0] != sha(c) {
		t.Fatalf("missing: %v %v", err, missing)
	}
	res, _ = f.app.Push(ctx, u, p1.ID, mkPack(t, b, c))
	if res.Stored != 1 || res.Deduplicated != 1 || res.Linked != 1 {
		t.Fatalf("second push: %+v", res)
	}
	// Another project of the same team reuses the stored bytes.
	res, _ = f.app.Push(ctx, u, p2.ID, mkPack(t, a))
	if res.Stored != 0 || res.Deduplicated != 1 || res.Linked != 1 {
		t.Fatalf("cross-project push: %+v", res)
	}
	if f.blobs.puts != 3 {
		t.Fatalf("want 3 blob writes in total, got %d", f.blobs.puts)
	}

	// Fetch returns the bytes in a pack.
	var out bytes.Buffer
	if err := f.app.Fetch(ctx, u, p1.ID, []string{sha(c), sha(a)}, &out); err != nil {
		t.Fatal(err)
	}
	r := pack.NewReader(&out, 1<<20)
	o1, _ := r.Next()
	o2, _ := r.Next()
	if o1.ID != sha(c) || !bytes.Equal(o2.Data, a) {
		t.Fatalf("fetch order or data wrong: %s %q", o1.ID, o2.Data)
	}
	if _, err := r.Next(); err != io.EOF {
		t.Fatalf("pack end: %v", err)
	}
	// p2 never received c.
	if err := f.app.Fetch(ctx, u, p2.ID, []string{sha(c)}, io.Discard); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("fetch of an object not in the project: %v", err)
	}
}

func TestPushRefusesBadObjects(t *testing.T) {
	f := newFixture(t)
	ctx := context.Background()
	u := f.user(t, "b@example.com")
	team, _ := f.app.CreateTeam(ctx, u, "T")
	p, _ := f.app.CreateProject(ctx, u, team.ID, "P")

	var buf bytes.Buffer
	w := pack.NewWriter(&buf)
	_ = w.Write(pack.Object{ID: sha([]byte("real")), Data: []byte("forged")})
	_ = w.Close()
	if _, err := f.app.Push(ctx, u, p.ID, &buf); !errors.Is(err, domain.ErrInvalid) {
		t.Fatalf("sha256 mismatch: %v", err)
	}
	buf.Reset()
	w = pack.NewWriter(&buf)
	_ = w.Write(pack.Object{ID: "../../etc/passwd", Data: []byte("x")})
	_ = w.Close()
	if _, err := f.app.Push(ctx, u, p.ID, &buf); !errors.Is(err, domain.ErrInvalid) {
		t.Fatalf("bad id: %v", err)
	}
	if _, err := f.app.Push(ctx, u, p.ID, bytes.NewReader([]byte("garbage"))); !errors.Is(err, domain.ErrInvalid) {
		t.Fatalf("garbage pack: %v", err)
	}
	// Opaque ids (other algorithms) are accepted unverified.
	buf.Reset()
	w = pack.NewWriter(&buf)
	opaque := "blake3:" + hex.EncodeToString(bytes.Repeat([]byte{1}, 32))
	_ = w.Write(pack.Object{ID: opaque, Data: []byte("x")})
	_ = w.Close()
	if _, err := f.app.Push(ctx, u, p.ID, &buf); err != nil {
		t.Fatalf("opaque id: %v", err)
	}
}

func TestRefCAS(t *testing.T) {
	f := newFixture(t)
	ctx := context.Background()
	u := f.user(t, "c@example.com")
	team, _ := f.app.CreateTeam(ctx, u, "T")
	p, _ := f.app.CreateProject(ctx, u, team.ID, "P")
	c1, c2 := []byte("commit 1"), []byte("commit 2")
	if _, err := f.app.Push(ctx, u, p.ID, mkPack(t, c1, c2)); err != nil {
		t.Fatal(err)
	}
	if err := f.app.UpdateRef(ctx, u, p.ID, "main", "", sha([]byte("never pushed"))); !errors.Is(err, domain.ErrInvalid) {
		t.Fatalf("ref to unknown object: %v", err)
	}
	if err := f.app.UpdateRef(ctx, u, p.ID, "main", "", sha(c1)); err != nil {
		t.Fatal(err)
	}
	var conflict *domain.RefConflictError
	if err := f.app.UpdateRef(ctx, u, p.ID, "main", "", sha(c2)); !errors.As(err, &conflict) || conflict.Current != sha(c1) {
		t.Fatalf("lost update not caught: %v", err)
	}
	if err := f.app.UpdateRef(ctx, u, p.ID, "main", sha(c1), sha(c2)); err != nil {
		t.Fatal(err)
	}
	if err := f.app.UpdateRef(ctx, u, p.ID, "bad..name", "", sha(c1)); !errors.Is(err, domain.ErrInvalid) {
		t.Fatalf("bad ref name: %v", err)
	}
	if err := f.app.UpdateRef(ctx, u, p.ID, "main", "", ""); !errors.Is(err, domain.ErrInvalid) {
		t.Fatalf("empty old and new: %v", err)
	}
	if err := f.app.UpdateRef(ctx, u, p.ID, "main", sha(c2), ""); err != nil {
		t.Fatalf("delete: %v", err)
	}
	refs, _ := f.app.Refs(ctx, u, p.ID)
	if len(refs) != 0 {
		t.Fatalf("refs after delete: %+v", refs)
	}
}

func TestSubmitLearn(t *testing.T) {
	f := newFixture(t)
	ctx := context.Background()
	u := f.user(t, "l@example.com")
	body := []byte(`{"schema":"viaform.learn/1","records":[{"schema":"viaform.learn/1","id":"g1","consent":{"granted":true,"version":"1"}}]}`)
	res, err := f.app.SubmitLearn(ctx, u, body)
	if err != nil || res.Stored != 1 {
		t.Fatalf("submit: %v %+v", err, res)
	}
	res, _ = f.app.SubmitLearn(ctx, u, body)
	if res.Stored != 0 || res.Duplicates != 1 {
		t.Fatalf("resubmit: %+v", res)
	}
}

func TestValidNames(t *testing.T) {
	for _, ok := range []string{"main", "heads/feature-x", "v1.2", "a"} {
		if !domain.ValidRefName(ok) {
			t.Errorf("%q refused", ok)
		}
	}
	for _, bad := range []string{"", "/main", "main/", "a..b", "a//b", "-x", "main.", "sp ace"} {
		if domain.ValidRefName(bad) {
			t.Errorf("%q accepted", bad)
		}
	}
}
