// Package storetest is the contract every store.Store must pass. memstore
// runs it always; pgstore runs it when a test database is configured.
package storetest

import (
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/store"
)

// Run runs the contract. newStore must return an empty store each call.
func Run(t *testing.T, newStore func(t *testing.T) store.Store) {
	t.Run("users", func(t *testing.T) { testUsers(t, newStore(t)) })
	t.Run("refresh", func(t *testing.T) { testRefresh(t, newStore(t)) })
	t.Run("teams", func(t *testing.T) { testTeams(t, newStore(t)) })
	t.Run("invites", func(t *testing.T) { testInvites(t, newStore(t)) })
	t.Run("objects", func(t *testing.T) { testObjects(t, newStore(t)) })
	t.Run("refs_cas", func(t *testing.T) { testRefs(t, newStore(t)) })
	t.Run("refs_cas_concurrent", func(t *testing.T) { testRefsConcurrent(t, newStore(t)) })
	t.Run("learn", func(t *testing.T) { testLearn(t, newStore(t)) })
	t.Run("measure", func(t *testing.T) { testMeasure(t, newStore(t)) })
}

var t0 = time.Date(2026, 11, 27, 12, 0, 0, 0, time.UTC)

func mkUser(t *testing.T, s store.Store, email string) domain.User {
	t.Helper()
	u := domain.User{ID: domain.NewID(), Email: email, Name: "N", CreatedAt: t0}
	if err := s.CreateUser(context.Background(), u, "hash-"+email); err != nil {
		t.Fatalf("create user: %v", err)
	}
	return u
}

func mkTeam(t *testing.T, s store.Store, owner string) domain.Team {
	t.Helper()
	tm := domain.Team{ID: domain.NewID(), Name: "T", CreatedAt: t0}
	if err := s.CreateTeam(context.Background(), tm, owner, t0); err != nil {
		t.Fatalf("create team: %v", err)
	}
	return tm
}

func mkProject(t *testing.T, s store.Store, team string) domain.Project {
	t.Helper()
	p := domain.Project{ID: domain.NewID(), TeamID: team, Name: "P-" + domain.NewID()[:6], CreatedAt: t0}
	if err := s.CreateProject(context.Background(), p); err != nil {
		t.Fatalf("create project: %v", err)
	}
	return p
}

func testUsers(t *testing.T, s store.Store) {
	ctx := context.Background()
	u := mkUser(t, s, "ada@example.com")
	err := s.CreateUser(ctx, domain.User{ID: domain.NewID(), Email: "ADA@example.com", CreatedAt: t0}, "h")
	if !errors.Is(err, domain.ErrConflict) {
		t.Fatalf("duplicate email: want ErrConflict, got %v", err)
	}
	got, hash, err := s.UserByEmail(ctx, "Ada@Example.com")
	if err != nil || got.ID != u.ID || hash != "hash-ada@example.com" {
		t.Fatalf("by email: %v %+v %s", err, got, hash)
	}
	if _, _, err := s.UserByEmail(ctx, "none@example.com"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("missing email: %v", err)
	}
	if _, err := s.UserByID(ctx, "nope"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("missing id: %v", err)
	}
}

func testRefresh(t *testing.T, s store.Store) {
	ctx := context.Background()
	u := mkUser(t, s, "r@example.com")
	a := domain.RefreshToken{ID: domain.NewID(), UserID: u.ID, FamilyID: "f1", Hash: "ha", ExpiresAt: t0.Add(time.Hour), CreatedAt: t0}
	if err := s.CreateRefresh(ctx, a); err != nil {
		t.Fatal(err)
	}
	b := domain.RefreshToken{ID: domain.NewID(), UserID: u.ID, FamilyID: "f1", Hash: "hb", ExpiresAt: t0.Add(time.Hour), CreatedAt: t0}
	if err := s.RotateRefresh(ctx, a.ID, b, t0); err != nil {
		t.Fatal(err)
	}
	c := domain.RefreshToken{ID: domain.NewID(), UserID: u.ID, FamilyID: "f1", Hash: "hc", ExpiresAt: t0.Add(time.Hour), CreatedAt: t0}
	if err := s.RotateRefresh(ctx, a.ID, c, t0); !errors.Is(err, domain.ErrConflict) {
		t.Fatalf("second rotation of the same token: want ErrConflict, got %v", err)
	}
	got, err := s.RefreshByHash(ctx, "ha")
	if err != nil || got.RevokedAt == nil {
		t.Fatalf("old token should be revoked: %v %+v", err, got)
	}
	if err := s.RevokeFamily(ctx, "f1", t0); err != nil {
		t.Fatal(err)
	}
	got, _ = s.RefreshByHash(ctx, "hb")
	if got.RevokedAt == nil {
		t.Fatal("family revoke missed a token")
	}
	if _, err := s.RefreshByHash(ctx, "zz"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("missing: %v", err)
	}
}

func testTeams(t *testing.T, s store.Store) {
	ctx := context.Background()
	owner := mkUser(t, s, "o@example.com")
	ed := mkUser(t, s, "e@example.com")
	tm := mkTeam(t, s, owner.ID)

	m, err := s.Membership(ctx, tm.ID, owner.ID)
	if err != nil || m.Role != domain.RoleOwner || m.Email != owner.Email {
		t.Fatalf("owner membership: %v %+v", err, m)
	}
	if _, err := s.Membership(ctx, tm.ID, ed.ID); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("non member: %v", err)
	}
	if err := s.SetRole(ctx, tm.ID, owner.ID, domain.RoleEditor); !errors.Is(err, domain.ErrLastOwner) {
		t.Fatalf("demote last owner: want ErrLastOwner, got %v", err)
	}
	if err := s.RemoveMember(ctx, tm.ID, owner.ID); !errors.Is(err, domain.ErrLastOwner) {
		t.Fatalf("remove last owner: want ErrLastOwner, got %v", err)
	}
	teams, err := s.TeamsForUser(ctx, owner.ID)
	if err != nil || len(teams) != 1 || teams[0].Role != domain.RoleOwner {
		t.Fatalf("teams for user: %v %+v", err, teams)
	}
	p := mkProject(t, s, tm.ID)
	dup := domain.Project{ID: domain.NewID(), TeamID: tm.ID, Name: p.Name, CreatedAt: t0}
	if err := s.CreateProject(ctx, dup); !errors.Is(err, domain.ErrConflict) {
		t.Fatalf("duplicate project name: %v", err)
	}
	ps, err := s.ProjectsForTeam(ctx, tm.ID)
	if err != nil || len(ps) != 1 {
		t.Fatalf("projects: %v %+v", err, ps)
	}
}

func testInvites(t *testing.T, s store.Store) {
	ctx := context.Background()
	owner := mkUser(t, s, "o2@example.com")
	guest := mkUser(t, s, "g@example.com")
	tm := mkTeam(t, s, owner.ID)
	inv := domain.Invite{ID: domain.NewID(), TeamID: tm.ID, Email: guest.Email, Role: domain.RoleEditor, Hash: "ih",
		InvitedBy: owner.ID, ExpiresAt: t0.Add(time.Hour), CreatedAt: t0}
	if err := s.CreateInvite(ctx, inv); err != nil {
		t.Fatal(err)
	}
	got, err := s.InviteByHash(ctx, "ih")
	if err != nil || got.ID != inv.ID || got.Role != domain.RoleEditor {
		t.Fatalf("invite by hash: %v %+v", err, got)
	}
	if err := s.AcceptInvite(ctx, inv.ID, guest.ID, t0); err != nil {
		t.Fatal(err)
	}
	if err := s.AcceptInvite(ctx, inv.ID, guest.ID, t0); !errors.Is(err, domain.ErrConflict) {
		t.Fatalf("second accept: want ErrConflict, got %v", err)
	}
	m, err := s.Membership(ctx, tm.ID, guest.ID)
	if err != nil || m.Role != domain.RoleEditor {
		t.Fatalf("guest membership: %v %+v", err, m)
	}
	// Two owners: one can step down, then the other is the last.
	if err := s.SetRole(ctx, tm.ID, guest.ID, domain.RoleOwner); err != nil {
		t.Fatal(err)
	}
	if err := s.SetRole(ctx, tm.ID, owner.ID, domain.RoleViewer); err != nil {
		t.Fatalf("demote one of two owners: %v", err)
	}
	if err := s.RemoveMember(ctx, tm.ID, guest.ID); !errors.Is(err, domain.ErrLastOwner) {
		t.Fatalf("remove remaining owner: %v", err)
	}
	if err := s.RemoveMember(ctx, tm.ID, owner.ID); err != nil {
		t.Fatalf("remove viewer: %v", err)
	}
	ms, _ := s.Members(ctx, tm.ID)
	if len(ms) != 1 {
		t.Fatalf("members after removal: %+v", ms)
	}
}

func testObjects(t *testing.T, s store.Store) {
	ctx := context.Background()
	u := mkUser(t, s, "obj@example.com")
	tm := mkTeam(t, s, u.ID)
	p := mkProject(t, s, tm.ID)
	q := mkProject(t, s, tm.ID)
	n, err := s.LinkObjects(ctx, p.ID, []domain.ObjectMeta{{ID: "aa", SizeBytes: 1}, {ID: "bb", SizeBytes: 2}}, t0)
	if err != nil || n != 2 {
		t.Fatalf("link: %v %d", err, n)
	}
	n, err = s.LinkObjects(ctx, p.ID, []domain.ObjectMeta{{ID: "bb", SizeBytes: 2}, {ID: "cc", SizeBytes: 3}}, t0)
	if err != nil || n != 1 {
		t.Fatalf("relink should add only cc: %v %d", err, n)
	}
	has, err := s.HasObjects(ctx, p.ID, []string{"aa", "cc", "zz"})
	if err != nil || !has["aa"] || !has["cc"] || has["zz"] {
		t.Fatalf("has: %v %+v", err, has)
	}
	has, _ = s.HasObjects(ctx, q.ID, []string{"aa"})
	if has["aa"] {
		t.Fatal("objects leaked across projects")
	}
	has, err = s.HasObjects(ctx, p.ID, nil)
	if err != nil || len(has) != 0 {
		t.Fatalf("empty has: %v %+v", err, has)
	}
}

func testRefs(t *testing.T, s store.Store) {
	ctx := context.Background()
	u := mkUser(t, s, "ref@example.com")
	tm := mkTeam(t, s, u.ID)
	p := mkProject(t, s, tm.ID)
	var conflict *domain.RefConflictError

	if err := s.CASRef(ctx, p.ID, "main", "", "c1", u.ID, t0); err != nil {
		t.Fatalf("create: %v", err)
	}
	if err := s.CASRef(ctx, p.ID, "main", "", "c9", u.ID, t0); !errors.As(err, &conflict) || conflict.Current != "c1" {
		t.Fatalf("create over existing: want conflict with c1, got %v", err)
	}
	if err := s.CASRef(ctx, p.ID, "main", "c0", "c2", u.ID, t0); !errors.As(err, &conflict) || conflict.Current != "c1" {
		t.Fatalf("stale old: want conflict with c1, got %v", err)
	}
	if err := s.CASRef(ctx, p.ID, "main", "c1", "c2", u.ID, t0); err != nil {
		t.Fatalf("advance: %v", err)
	}
	r, err := s.GetRef(ctx, p.ID, "main")
	if err != nil || r.Target != "c2" || r.UpdatedBy != u.ID {
		t.Fatalf("get: %v %+v", err, r)
	}
	if err := s.CASRef(ctx, p.ID, "heads/x", "c1", "c2", u.ID, t0); !errors.As(err, &conflict) || conflict.Current != "" {
		t.Fatalf("update missing ref: want conflict with empty, got %v", err)
	}
	if err := s.CASRef(ctx, p.ID, "main", "c1", "", u.ID, t0); !errors.As(err, &conflict) {
		t.Fatalf("stale delete: %v", err)
	}
	if err := s.CASRef(ctx, p.ID, "main", "c2", "", u.ID, t0); err != nil {
		t.Fatalf("delete: %v", err)
	}
	if _, err := s.GetRef(ctx, p.ID, "main"); !errors.Is(err, domain.ErrNotFound) {
		t.Fatalf("deleted ref still there: %v", err)
	}
	refs, err := s.ListRefs(ctx, p.ID)
	if err != nil || len(refs) != 0 {
		t.Fatalf("list: %v %+v", err, refs)
	}
}

// testRefsConcurrent races many writers from the same old value: exactly one
// must win.
func testRefsConcurrent(t *testing.T, s store.Store) {
	ctx := context.Background()
	u := mkUser(t, s, "race@example.com")
	tm := mkTeam(t, s, u.ID)
	p := mkProject(t, s, tm.ID)
	if err := s.CASRef(ctx, p.ID, "main", "", "base", u.ID, t0); err != nil {
		t.Fatal(err)
	}
	const n = 16
	var wg sync.WaitGroup
	wins := make(chan string, n)
	for i := range n {
		wg.Add(1)
		go func(i int) {
			defer wg.Done()
			next := "next-" + string(rune('a'+i))
			if err := s.CASRef(ctx, p.ID, "main", "base", next, u.ID, t0); err == nil {
				wins <- next
			}
		}(i)
	}
	wg.Wait()
	close(wins)
	var won []string
	for w := range wins {
		won = append(won, w)
	}
	if len(won) != 1 {
		t.Fatalf("want exactly one winner, got %v", won)
	}
	r, _ := s.GetRef(ctx, p.ID, "main")
	if r.Target != won[0] {
		t.Fatalf("ref %s, winner %s", r.Target, won[0])
	}
}

func testLearn(t *testing.T, s store.Store) {
	ctx := context.Background()
	u := mkUser(t, s, "learn@example.com")
	rec := func(id string) domain.LearnRecord {
		return domain.LearnRecord{UserID: u.ID, RecordID: id, Schema: "viaform.learn/1", ConsentVersion: "1",
			Payload: []byte(`{"id":"` + id + `"}`), ReceivedAt: t0}
	}
	n, err := s.InsertLearnRecords(ctx, []domain.LearnRecord{rec("a"), rec("b")})
	if err != nil || n != 2 {
		t.Fatalf("insert: %v %d", err, n)
	}
	n, err = s.InsertLearnRecords(ctx, []domain.LearnRecord{rec("b"), rec("c")})
	if err != nil || n != 1 {
		t.Fatalf("insert with duplicate: %v %d", err, n)
	}
}

func testMeasure(t *testing.T, s store.Store) {
	ctx := context.Background()
	u := mkUser(t, s, "measure@example.com")
	rec := func(id string) domain.MeasureRecord {
		return domain.MeasureRecord{UserID: u.ID, RecordID: id, Schema: "viaform.measure/1", Kind: "scan",
			ConsentVersion: "2026-11-27", Payload: []byte(`{"id":"` + id + `"}`), ReceivedAt: t0}
	}
	n, err := s.InsertMeasureRecords(ctx, []domain.MeasureRecord{rec("a"), rec("b")})
	if err != nil || n != 2 {
		t.Fatalf("insert: %v %d", err, n)
	}
	n, err = s.InsertMeasureRecords(ctx, []domain.MeasureRecord{rec("b"), rec("c")})
	if err != nil || n != 1 {
		t.Fatalf("insert with duplicate: %v %d", err, n)
	}
	// Learning and measurement ids live apart: the same id in both is fine.
	if n, err := s.InsertLearnRecords(ctx, []domain.LearnRecord{{UserID: u.ID, RecordID: "a", Schema: "viaform.learn/1",
		ConsentVersion: "1", Payload: []byte(`{}`), ReceivedAt: t0}}); err != nil || n != 1 {
		t.Fatalf("learn record with a measure id: %v %d", err, n)
	}
}
