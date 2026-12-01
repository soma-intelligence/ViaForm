// Package memstore is an in-memory store.Store for tests and a dev run
// without Postgres. One mutex guards everything, which keeps every method
// trivially atomic.
package memstore

import (
	"context"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/store"
)

type memberKey struct{ team, user string }
type refKey struct{ project, name string }
type objKey struct{ project, id string }
type learnKey struct{ user, record string }
type measureKey struct{ user, record string }

// Store is the in-memory implementation.
type Store struct {
	mu        sync.Mutex
	users     map[string]domain.User
	byEmail   map[string]string
	passwords map[string]string
	refresh   map[string]domain.RefreshToken
	teams     map[string]domain.Team
	members   map[memberKey]domain.Membership
	invites   map[string]domain.Invite
	projects  map[string]domain.Project
	objects   map[objKey]domain.ObjectMeta
	refs      map[refKey]domain.Ref
	learn     map[learnKey]domain.LearnRecord
	measure   map[measureKey]domain.MeasureRecord
}

var _ store.Store = (*Store)(nil)

// New returns an empty store.
func New() *Store {
	return &Store{
		users:     map[string]domain.User{},
		byEmail:   map[string]string{},
		passwords: map[string]string{},
		refresh:   map[string]domain.RefreshToken{},
		teams:     map[string]domain.Team{},
		members:   map[memberKey]domain.Membership{},
		invites:   map[string]domain.Invite{},
		projects:  map[string]domain.Project{},
		objects:   map[objKey]domain.ObjectMeta{},
		refs:      map[refKey]domain.Ref{},
		learn:     map[learnKey]domain.LearnRecord{},
		measure:   map[measureKey]domain.MeasureRecord{},
	}
}

func (s *Store) Ping(context.Context) error { return nil }
func (s *Store) Close()                     {}

func normEmail(e string) string { return strings.ToLower(strings.TrimSpace(e)) }

func (s *Store) CreateUser(_ context.Context, u domain.User, hash string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	k := normEmail(u.Email)
	if _, ok := s.byEmail[k]; ok {
		return domain.ErrConflict
	}
	s.users[u.ID] = u
	s.byEmail[k] = u.ID
	s.passwords[u.ID] = hash
	return nil
}

func (s *Store) UserByEmail(_ context.Context, email string) (domain.User, string, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	id, ok := s.byEmail[normEmail(email)]
	if !ok {
		return domain.User{}, "", domain.ErrNotFound
	}
	return s.users[id], s.passwords[id], nil
}

func (s *Store) UserByID(_ context.Context, id string) (domain.User, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	u, ok := s.users[id]
	if !ok {
		return domain.User{}, domain.ErrNotFound
	}
	return u, nil
}

func (s *Store) CreateRefresh(_ context.Context, t domain.RefreshToken) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.refresh[t.ID] = t
	return nil
}

func (s *Store) RefreshByHash(_ context.Context, hash string) (domain.RefreshToken, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, t := range s.refresh {
		if t.Hash == hash {
			return t, nil
		}
	}
	return domain.RefreshToken{}, domain.ErrNotFound
}

func (s *Store) RotateRefresh(_ context.Context, oldID string, next domain.RefreshToken, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	old, ok := s.refresh[oldID]
	if !ok {
		return domain.ErrNotFound
	}
	if old.RevokedAt != nil {
		return domain.ErrConflict
	}
	old.RevokedAt = &now
	s.refresh[oldID] = old
	s.refresh[next.ID] = next
	return nil
}

func (s *Store) RevokeRefresh(_ context.Context, id string, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if t, ok := s.refresh[id]; ok && t.RevokedAt == nil {
		t.RevokedAt = &now
		s.refresh[id] = t
	}
	return nil
}

func (s *Store) RevokeFamily(_ context.Context, family string, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	for id, t := range s.refresh {
		if t.FamilyID == family && t.RevokedAt == nil {
			t.RevokedAt = &now
			s.refresh[id] = t
		}
	}
	return nil
}

func (s *Store) CreateTeam(_ context.Context, t domain.Team, ownerID string, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	u, ok := s.users[ownerID]
	if !ok {
		return domain.ErrNotFound
	}
	s.teams[t.ID] = t
	s.members[memberKey{t.ID, ownerID}] = domain.Membership{
		TeamID: t.ID, UserID: ownerID, Email: u.Email, Name: u.Name, Role: domain.RoleOwner, JoinedAt: now,
	}
	return nil
}

func (s *Store) TeamByID(_ context.Context, id string) (domain.Team, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	t, ok := s.teams[id]
	if !ok {
		return domain.Team{}, domain.ErrNotFound
	}
	return t, nil
}

func (s *Store) TeamsForUser(_ context.Context, userID string) ([]domain.TeamWithRole, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := []domain.TeamWithRole{}
	for k, m := range s.members {
		if k.user == userID {
			out = append(out, domain.TeamWithRole{Team: s.teams[k.team], Role: m.Role})
		}
	}
	sort.Slice(out, func(i, j int) bool {
		return out[i].CreatedAt.Before(out[j].CreatedAt) || (out[i].CreatedAt.Equal(out[j].CreatedAt) && out[i].ID < out[j].ID)
	})
	return out, nil
}

func (s *Store) Membership(_ context.Context, teamID, userID string) (domain.Membership, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	m, ok := s.members[memberKey{teamID, userID}]
	if !ok {
		return domain.Membership{}, domain.ErrNotFound
	}
	return m, nil
}

func (s *Store) Members(_ context.Context, teamID string) ([]domain.Membership, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := []domain.Membership{}
	for k, m := range s.members {
		if k.team == teamID {
			out = append(out, m)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Email < out[j].Email })
	return out, nil
}

func (s *Store) ownersLocked(teamID string) int {
	n := 0
	for k, m := range s.members {
		if k.team == teamID && m.Role == domain.RoleOwner {
			n++
		}
	}
	return n
}

func (s *Store) SetRole(_ context.Context, teamID, userID string, role domain.Role) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	k := memberKey{teamID, userID}
	m, ok := s.members[k]
	if !ok {
		return domain.ErrNotFound
	}
	if m.Role == domain.RoleOwner && role != domain.RoleOwner && s.ownersLocked(teamID) <= 1 {
		return domain.ErrLastOwner
	}
	m.Role = role
	s.members[k] = m
	return nil
}

func (s *Store) RemoveMember(_ context.Context, teamID, userID string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	k := memberKey{teamID, userID}
	m, ok := s.members[k]
	if !ok {
		return domain.ErrNotFound
	}
	if m.Role == domain.RoleOwner && s.ownersLocked(teamID) <= 1 {
		return domain.ErrLastOwner
	}
	delete(s.members, k)
	return nil
}

func (s *Store) CreateInvite(_ context.Context, inv domain.Invite) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.invites[inv.ID] = inv
	return nil
}

func (s *Store) InviteByHash(_ context.Context, hash string) (domain.Invite, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, inv := range s.invites {
		if inv.Hash == hash {
			return inv, nil
		}
	}
	return domain.Invite{}, domain.ErrNotFound
}

func (s *Store) AcceptInvite(_ context.Context, inviteID, userID string, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	inv, ok := s.invites[inviteID]
	if !ok {
		return domain.ErrNotFound
	}
	if inv.AcceptedAt != nil {
		return domain.ErrConflict
	}
	k := memberKey{inv.TeamID, userID}
	if _, ok := s.members[k]; ok {
		return domain.ErrConflict
	}
	u := s.users[userID]
	inv.AcceptedAt = &now
	s.invites[inviteID] = inv
	s.members[k] = domain.Membership{TeamID: inv.TeamID, UserID: userID, Email: u.Email, Name: u.Name, Role: inv.Role, JoinedAt: now}
	return nil
}

func (s *Store) CreateProject(_ context.Context, p domain.Project) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if _, ok := s.teams[p.TeamID]; !ok {
		return domain.ErrNotFound
	}
	for _, q := range s.projects {
		if q.TeamID == p.TeamID && strings.EqualFold(q.Name, p.Name) {
			return domain.ErrConflict
		}
	}
	s.projects[p.ID] = p
	return nil
}

func (s *Store) ProjectByID(_ context.Context, id string) (domain.Project, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	p, ok := s.projects[id]
	if !ok {
		return domain.Project{}, domain.ErrNotFound
	}
	return p, nil
}

func (s *Store) ProjectsForTeam(_ context.Context, teamID string) ([]domain.Project, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := []domain.Project{}
	for _, p := range s.projects {
		if p.TeamID == teamID {
			out = append(out, p)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Name < out[j].Name })
	return out, nil
}

func (s *Store) HasObjects(_ context.Context, projectID string, ids []string) (map[string]bool, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := map[string]bool{}
	for _, id := range ids {
		if _, ok := s.objects[objKey{projectID, id}]; ok {
			out[id] = true
		}
	}
	return out, nil
}

func (s *Store) LinkObjects(_ context.Context, projectID string, objs []domain.ObjectMeta, _ time.Time) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	n := 0
	for _, o := range objs {
		k := objKey{projectID, o.ID}
		if _, ok := s.objects[k]; ok {
			continue
		}
		s.objects[k] = o
		n++
	}
	return n, nil
}

func (s *Store) ListRefs(_ context.Context, projectID string) ([]domain.Ref, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := []domain.Ref{}
	for k, r := range s.refs {
		if k.project == projectID {
			out = append(out, r)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Name < out[j].Name })
	return out, nil
}

func (s *Store) GetRef(_ context.Context, projectID, name string) (domain.Ref, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	r, ok := s.refs[refKey{projectID, name}]
	if !ok {
		return domain.Ref{}, domain.ErrNotFound
	}
	return r, nil
}

func (s *Store) CASRef(_ context.Context, projectID, name, old, next, userID string, now time.Time) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	k := refKey{projectID, name}
	cur, exists := s.refs[k]
	current := ""
	if exists {
		current = cur.Target
	}
	if current != old {
		return &domain.RefConflictError{Current: current}
	}
	if next == "" {
		delete(s.refs, k)
		return nil
	}
	s.refs[k] = domain.Ref{Name: name, Target: next, UpdatedAt: now, UpdatedBy: userID}
	return nil
}

func (s *Store) InsertLearnRecords(_ context.Context, recs []domain.LearnRecord) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	n := 0
	for _, r := range recs {
		k := learnKey{r.UserID, r.RecordID}
		if _, ok := s.learn[k]; ok {
			continue
		}
		s.learn[k] = r
		n++
	}
	return n, nil
}

func (s *Store) InsertMeasureRecords(_ context.Context, recs []domain.MeasureRecord) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	n := 0
	for _, r := range recs {
		k := measureKey{r.UserID, r.RecordID}
		if _, ok := s.measure[k]; ok {
			continue
		}
		s.measure[k] = r
		n++
	}
	return n, nil
}
