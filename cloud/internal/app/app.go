// Package app holds the business rules above the stores: who may do what in
// a team, how history objects are stored and deduplicated, how refs move,
// how learning records are accepted. Every method takes the acting user id,
// already authenticated by the HTTP layer.
package app

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/soma-intelligence/viaform/cloud/internal/auth"
	"github.com/soma-intelligence/viaform/cloud/internal/blob"
	"github.com/soma-intelligence/viaform/cloud/internal/domain"
	"github.com/soma-intelligence/viaform/cloud/internal/learn"
	"github.com/soma-intelligence/viaform/cloud/internal/pack"
	"github.com/soma-intelligence/viaform/cloud/internal/store"
)

// App is the service layer.
type App struct {
	store          store.Store
	blobs          blob.Store
	now            func() time.Time
	inviteTTL      time.Duration
	maxObjectBytes int64
}

// Config for New.
type Config struct {
	Now            func() time.Time
	InviteTTL      time.Duration
	MaxObjectBytes int64
}

// New builds the service layer.
func New(s store.Store, b blob.Store, c Config) *App {
	if c.Now == nil {
		c.Now = time.Now
	}
	if c.InviteTTL <= 0 {
		c.InviteTTL = 7 * 24 * time.Hour
	}
	if c.MaxObjectBytes <= 0 {
		c.MaxObjectBytes = 64 << 20
	}
	return &App{store: s, blobs: b, now: c.Now, inviteTTL: c.InviteTTL, maxObjectBytes: c.MaxObjectBytes}
}

// MaxObjectBytes is the per-object size limit.
func (a *App) MaxObjectBytes() int64 { return a.maxObjectBytes }

func (a *App) utcNow() time.Time { return a.now().UTC() }

func checkName(kind, name string) (string, error) {
	name = strings.TrimSpace(name)
	n := utf8.RuneCountInString(name)
	if n == 0 || n > 100 {
		return "", domain.Invalidf("%s name must be 1 to 100 characters", kind)
	}
	return name, nil
}

// requireRole returns the membership when userID holds at least min in the
// team. A non-member gets ErrNotFound, so team ids cannot be probed.
func (a *App) requireRole(ctx context.Context, teamID, userID string, min domain.Role) (domain.Membership, error) {
	m, err := a.store.Membership(ctx, teamID, userID)
	if err != nil {
		return domain.Membership{}, err
	}
	if !m.Role.AtLeast(min) {
		return domain.Membership{}, domain.ErrForbidden
	}
	return m, nil
}

// Teams

func (a *App) CreateTeam(ctx context.Context, userID, name string) (domain.Team, error) {
	name, err := checkName("team", name)
	if err != nil {
		return domain.Team{}, err
	}
	now := a.utcNow()
	t := domain.Team{ID: domain.NewID(), Name: name, CreatedAt: now}
	if err := a.store.CreateTeam(ctx, t, userID, now); err != nil {
		return domain.Team{}, err
	}
	return t, nil
}

func (a *App) Teams(ctx context.Context, userID string) ([]domain.TeamWithRole, error) {
	return a.store.TeamsForUser(ctx, userID)
}

func (a *App) Team(ctx context.Context, userID, teamID string) (domain.TeamWithRole, error) {
	m, err := a.requireRole(ctx, teamID, userID, domain.RoleViewer)
	if err != nil {
		return domain.TeamWithRole{}, err
	}
	t, err := a.store.TeamByID(ctx, teamID)
	if err != nil {
		return domain.TeamWithRole{}, err
	}
	return domain.TeamWithRole{Team: t, Role: m.Role}, nil
}

func (a *App) Members(ctx context.Context, userID, teamID string) ([]domain.Membership, error) {
	if _, err := a.requireRole(ctx, teamID, userID, domain.RoleViewer); err != nil {
		return nil, err
	}
	return a.store.Members(ctx, teamID)
}

// Invite creates an invite bound to email and returns its secret, shown once.
// Only owners invite. Sending the email is not done here.
func (a *App) Invite(ctx context.Context, userID, teamID, email string, role domain.Role) (domain.Invite, string, error) {
	if _, err := a.requireRole(ctx, teamID, userID, domain.RoleOwner); err != nil {
		return domain.Invite{}, "", err
	}
	e, err := auth.NormalizeEmail(email)
	if err != nil {
		return domain.Invite{}, "", err
	}
	now := a.utcNow()
	secret, hash := auth.NewSecret("vfi_")
	inv := domain.Invite{ID: domain.NewID(), TeamID: teamID, Email: e, Role: role, Hash: hash, InvitedBy: userID, ExpiresAt: now.Add(a.inviteTTL), CreatedAt: now}
	if err := a.store.CreateInvite(ctx, inv); err != nil {
		return domain.Invite{}, "", err
	}
	return inv, secret, nil
}

// AcceptInvite joins the team of the invite. The signed-in user's email must
// be the invited one.
func (a *App) AcceptInvite(ctx context.Context, userID, secret string) (domain.TeamWithRole, error) {
	inv, err := a.store.InviteByHash(ctx, auth.HashSecret(secret))
	if errors.Is(err, domain.ErrNotFound) {
		return domain.TeamWithRole{}, domain.ErrNotFound
	}
	if err != nil {
		return domain.TeamWithRole{}, err
	}
	now := a.utcNow()
	if inv.AcceptedAt != nil || !now.Before(inv.ExpiresAt) {
		return domain.TeamWithRole{}, domain.ErrNotFound
	}
	u, err := a.store.UserByID(ctx, userID)
	if err != nil {
		return domain.TeamWithRole{}, err
	}
	if !strings.EqualFold(u.Email, inv.Email) {
		return domain.TeamWithRole{}, domain.ErrForbidden
	}
	if err := a.store.AcceptInvite(ctx, inv.ID, userID, now); err != nil {
		return domain.TeamWithRole{}, err
	}
	t, err := a.store.TeamByID(ctx, inv.TeamID)
	if err != nil {
		return domain.TeamWithRole{}, err
	}
	return domain.TeamWithRole{Team: t, Role: inv.Role}, nil
}

// SetRole changes a member's role. Owners only; the last owner stays owner.
func (a *App) SetRole(ctx context.Context, userID, teamID, memberID string, role domain.Role) error {
	if _, err := a.requireRole(ctx, teamID, userID, domain.RoleOwner); err != nil {
		return err
	}
	return a.store.SetRole(ctx, teamID, memberID, role)
}

// RemoveMember removes a member. Owners may remove anyone; anyone may leave.
func (a *App) RemoveMember(ctx context.Context, userID, teamID, memberID string) error {
	min := domain.RoleOwner
	if memberID == userID {
		min = domain.RoleViewer
	}
	if _, err := a.requireRole(ctx, teamID, userID, min); err != nil {
		return err
	}
	return a.store.RemoveMember(ctx, teamID, memberID)
}

// Projects

func (a *App) CreateProject(ctx context.Context, userID, teamID, name string) (domain.Project, error) {
	if _, err := a.requireRole(ctx, teamID, userID, domain.RoleEditor); err != nil {
		return domain.Project{}, err
	}
	name, err := checkName("project", name)
	if err != nil {
		return domain.Project{}, err
	}
	p := domain.Project{ID: domain.NewID(), TeamID: teamID, Name: name, CreatedAt: a.utcNow()}
	if err := a.store.CreateProject(ctx, p); err != nil {
		return domain.Project{}, err
	}
	return p, nil
}

func (a *App) Projects(ctx context.Context, userID, teamID string) ([]domain.Project, error) {
	if _, err := a.requireRole(ctx, teamID, userID, domain.RoleViewer); err != nil {
		return nil, err
	}
	return a.store.ProjectsForTeam(ctx, teamID)
}

// Project returns the project when userID holds at least min in its team.
// A non-member gets ErrNotFound.
func (a *App) Project(ctx context.Context, userID, projectID string, min domain.Role) (domain.Project, domain.Role, error) {
	p, err := a.store.ProjectByID(ctx, projectID)
	if err != nil {
		return domain.Project{}, "", err
	}
	m, err := a.requireRole(ctx, p.TeamID, userID, min)
	if err != nil {
		return domain.Project{}, "", err
	}
	return p, m.Role, nil
}

// History objects

func checkIDs(ids []string, max int) error {
	if len(ids) > max {
		return domain.Invalidf("at most %d ids per request", max)
	}
	for _, id := range ids {
		if !domain.ValidObjectID(id) {
			return domain.Invalidf("malformed object id")
		}
	}
	return nil
}

// MaxIDsPerRequest bounds the id lists of have and fetch.
const MaxIDsPerRequest = 10000

// Missing returns the ids, among those given, the project does not hold yet.
// A client calls it before a push to send only what is needed.
func (a *App) Missing(ctx context.Context, userID, projectID string, ids []string) ([]string, error) {
	if _, _, err := a.Project(ctx, userID, projectID, domain.RoleViewer); err != nil {
		return nil, err
	}
	if err := checkIDs(ids, MaxIDsPerRequest); err != nil {
		return nil, err
	}
	has, err := a.store.HasObjects(ctx, projectID, ids)
	if err != nil {
		return nil, err
	}
	out := []string{}
	seen := map[string]bool{}
	for _, id := range ids {
		if !has[id] && !seen[id] {
			out = append(out, id)
			seen[id] = true
		}
	}
	return out, nil
}

// PushResult counts what a push did.
type PushResult struct {
	Received     int // objects in the pack
	Stored       int // bytes written to blob storage
	Deduplicated int // already held by the project or the team
	Linked       int // newly linked to the project
}

// verify checks the bytes against the id when the algorithm is one the
// service knows. Other ids stay opaque: they are scoped to the team, so a
// wrong claim can only hurt the team that made it.
func verify(id string, data []byte) error {
	if hexPart, ok := strings.CutPrefix(id, "sha256:"); ok {
		sum := sha256.Sum256(data)
		if hex.EncodeToString(sum[:]) != hexPart {
			return domain.Invalidf("object %s does not match its sha256", id)
		}
	}
	return nil
}

// Push reads a pack and stores each object once per team. Objects are linked
// to the project only after their bytes are safely stored, so a failed push
// never leaves an index entry without its bytes.
func (a *App) Push(ctx context.Context, userID, projectID string, r io.Reader) (PushResult, error) {
	p, _, err := a.Project(ctx, userID, projectID, domain.RoleEditor)
	if err != nil {
		return PushResult{}, err
	}
	var res PushResult
	pr := pack.NewReader(r, a.maxObjectBytes)
	const linkBatch = 500
	var pending []domain.ObjectMeta
	inPack := map[string]bool{}
	flush := func() error {
		if len(pending) == 0 {
			return nil
		}
		n, err := a.store.LinkObjects(ctx, projectID, pending, a.utcNow())
		if err != nil {
			return err
		}
		res.Linked += n
		pending = pending[:0]
		return nil
	}
	for {
		o, err := pr.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if errors.Is(err, pack.ErrTooLarge) {
			return res, domain.Invalidf("object larger than %d bytes", a.maxObjectBytes)
		}
		if err != nil {
			// Both wrapped: the HTTP layer tells a body over the size limit
			// (413) from a malformed pack (400).
			return res, fmt.Errorf("%w: %w", domain.ErrInvalid, err)
		}
		res.Received++
		if !domain.ValidObjectID(o.ID) {
			return res, domain.Invalidf("malformed object id")
		}
		if err := verify(o.ID, o.Data); err != nil {
			return res, err
		}
		if inPack[o.ID] {
			res.Deduplicated++
			continue
		}
		inPack[o.ID] = true
		wrote, err := a.blobs.Put(ctx, blob.ObjectKey(p.TeamID, o.ID), o.Data)
		if err != nil {
			return res, fmt.Errorf("store object: %w", err)
		}
		if wrote {
			res.Stored++
		} else {
			res.Deduplicated++
		}
		pending = append(pending, domain.ObjectMeta{ID: o.ID, SizeBytes: int64(len(o.Data))})
		if len(pending) >= linkBatch {
			if err := flush(); err != nil {
				return res, err
			}
		}
	}
	if err := flush(); err != nil {
		return res, err
	}
	return res, nil
}

// Fetch writes a pack of the requested objects to w. Every id must be held
// by the project; the check runs before the first byte is written.
func (a *App) Fetch(ctx context.Context, userID, projectID string, ids []string, w io.Writer) error {
	p, _, err := a.Project(ctx, userID, projectID, domain.RoleViewer)
	if err != nil {
		return err
	}
	if err := checkIDs(ids, MaxIDsPerRequest); err != nil {
		return err
	}
	has, err := a.store.HasObjects(ctx, projectID, ids)
	if err != nil {
		return err
	}
	for _, id := range ids {
		if !has[id] {
			return fmt.Errorf("object %s: %w", id, domain.ErrNotFound)
		}
	}
	pw := pack.NewWriter(w)
	sent := map[string]bool{}
	for _, id := range ids {
		if sent[id] {
			continue
		}
		sent[id] = true
		data, err := a.blobs.Get(ctx, blob.ObjectKey(p.TeamID, id))
		if err != nil {
			return fmt.Errorf("read object: %w", err)
		}
		if err := pw.Write(pack.Object{ID: id, Data: data}); err != nil {
			return fmt.Errorf("write pack: %w", err)
		}
	}
	return pw.Close()
}

// Object returns the bytes of one object.
func (a *App) Object(ctx context.Context, userID, projectID, id string) ([]byte, error) {
	p, _, err := a.Project(ctx, userID, projectID, domain.RoleViewer)
	if err != nil {
		return nil, err
	}
	if !domain.ValidObjectID(id) {
		return nil, domain.Invalidf("malformed object id")
	}
	has, err := a.store.HasObjects(ctx, projectID, []string{id})
	if err != nil {
		return nil, err
	}
	if !has[id] {
		return nil, domain.ErrNotFound
	}
	data, err := a.blobs.Get(ctx, blob.ObjectKey(p.TeamID, id))
	if err != nil {
		return nil, fmt.Errorf("read object: %w", err)
	}
	return data, nil
}

// Refs

func (a *App) Refs(ctx context.Context, userID, projectID string) ([]domain.Ref, error) {
	if _, _, err := a.Project(ctx, userID, projectID, domain.RoleViewer); err != nil {
		return nil, err
	}
	return a.store.ListRefs(ctx, projectID)
}

func (a *App) Ref(ctx context.Context, userID, projectID, name string) (domain.Ref, error) {
	if _, _, err := a.Project(ctx, userID, projectID, domain.RoleViewer); err != nil {
		return domain.Ref{}, err
	}
	if !domain.ValidRefName(name) {
		return domain.Ref{}, domain.Invalidf("malformed ref name")
	}
	return a.store.GetRef(ctx, projectID, name)
}

// UpdateRef moves name from old to next (compare-and-swap). old "" means the
// ref must not exist yet; next "" deletes it. next must be an object the
// project holds, so a ref never points at bytes the cloud does not have.
func (a *App) UpdateRef(ctx context.Context, userID, projectID, name, old, next string) error {
	if _, _, err := a.Project(ctx, userID, projectID, domain.RoleEditor); err != nil {
		return err
	}
	if !domain.ValidRefName(name) {
		return domain.Invalidf("malformed ref name")
	}
	for _, id := range []string{old, next} {
		if id != "" && !domain.ValidObjectID(id) {
			return domain.Invalidf("malformed object id")
		}
	}
	if old == "" && next == "" {
		return domain.Invalidf("old and new cannot both be empty")
	}
	if next != "" {
		has, err := a.store.HasObjects(ctx, projectID, []string{next})
		if err != nil {
			return err
		}
		if !has[next] {
			return domain.Invalidf("target object is not in the project, push it first")
		}
	}
	return a.store.CASRef(ctx, projectID, name, old, next, userID, a.utcNow())
}

// Learning records

// LearnResult counts what an upload did.
type LearnResult struct {
	Received   int
	Stored     int
	Duplicates int
}

// SubmitLearn validates a batch envelope and stores its records for the
// common model (P-D9). Any signed-in user may contribute.
func (a *App) SubmitLearn(ctx context.Context, userID string, body []byte) (LearnResult, error) {
	recs, err := learn.Parse(body, userID, a.utcNow())
	if err != nil {
		return LearnResult{}, err
	}
	n, err := a.store.InsertLearnRecords(ctx, recs)
	if err != nil {
		return LearnResult{}, err
	}
	return LearnResult{Received: len(recs), Stored: n, Duplicates: len(recs) - n}, nil
}
