package learn

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
)

const (
	noticeID  = "learn-notice-2026-11-27"
	noticeSum = "c0a9f038c9eca66a415ac0bb164959f527786d26633cac4ef3c09c8fc81eafed"
	good      = `{"schema":"viaform.learn/1","id":"r1","consent":{"granted":true,"notice_id":"learn-notice-2026-11-27","notice_sha256":"c0a9f038c9eca66a415ac0bb164959f527786d26633cac4ef3c09c8fc81eafed"},"part":{"mass_kg":1.2}}`
)

func TestParseAccepts(t *testing.T) {
	body := `{"schema":"viaform.learn/1","records":[` + good + `,` + strings.Replace(good, `"r1"`, `"r2"`, 1) + `]}`
	recs, err := Parse([]byte(body), "u1", time.Unix(0, 0))
	if err != nil {
		t.Fatal(err)
	}
	if len(recs) != 2 || recs[0].RecordID != "r1" || recs[1].ConsentVersion != noticeID || recs[0].UserID != "u1" {
		t.Fatalf("unexpected %+v", recs)
	}
	if !strings.Contains(string(recs[0].Payload), `"mass_kg":1.2`) {
		t.Fatal("payload lost free fields")
	}
}

func TestParseRefuses(t *testing.T) {
	cases := map[string]string{
		"bad json":       `{`,
		"batch schema":   `{"schema":"viaform.learn/2","records":[` + good + `]}`,
		"empty":          `{"schema":"viaform.learn/1","records":[]}`,
		"record schema":  `{"schema":"viaform.learn/1","records":[` + strings.Replace(good, `"schema":"viaform.learn/1"`, `"schema":"x"`, 1) + `]}`,
		"no consent":     `{"schema":"viaform.learn/1","records":[{"schema":"viaform.learn/1","id":"a"}]}`,
		"consent false":  `{"schema":"viaform.learn/1","records":[` + strings.Replace(good, `"granted":true`, `"granted":false`, 1) + `]}`,
		"no id":          `{"schema":"viaform.learn/1","records":[` + strings.Replace(good, `"id":"r1",`, "", 1) + `]}`,
		"bad id":         `{"schema":"viaform.learn/1","records":[` + strings.Replace(good, `"r1"`, `"has space"`, 1) + `]}`,
		"duplicate":      `{"schema":"viaform.learn/1","records":[` + good + `,` + good + `]}`,
		"record not obj": `{"schema":"viaform.learn/1","records":[42]}`,
	}
	for name, body := range cases {
		if _, err := Parse([]byte(body), "u1", time.Now()); !errors.Is(err, domain.ErrInvalid) {
			t.Errorf("%s: want ErrInvalid, got %v", name, err)
		}
	}
}

// TestAcceptsLearnCrateExport reads the export the Rust learn crate writes
// (learn/src/export.rs, test cloud_testdata_matches_the_export): the two sides
// share one envelope, and this fails the day they drift apart.
func TestAcceptsLearnCrateExport(t *testing.T) {
	body, err := os.ReadFile(filepath.Join("..", "..", "testdata", "learn-export.json"))
	if err != nil {
		t.Fatalf("read the learn crate export (run VIAFORM_WRITE_TESTDATA=1 cargo test in learn/): %v", err)
	}
	recs, err := Parse(body, "u1", time.Unix(0, 0))
	if err != nil {
		t.Fatalf("the learn crate export is refused: %v", err)
	}
	if len(recs) != 2 {
		t.Fatalf("want the 2 pooled records (the local one stays out), got %d", len(recs))
	}
	for i, r := range recs {
		if r.Schema != Schema || r.ConsentVersion != noticeID || len(r.RecordID) != 32 {
			t.Fatalf("record %d: unexpected envelope %+v", i, r)
		}
		var fields map[string]json.RawMessage
		if err := json.Unmarshal(r.Payload, &fields); err != nil {
			t.Fatal(err)
		}
		for _, k := range []string{"brief", "settings", "geometry", "notes", "verdict"} {
			if _, ok := fields[k]; !ok {
				t.Fatalf("record %d: payload lost %q", i, k)
			}
		}
		for _, k := range []string{"label", "mesh_path", "notice", "version"} {
			if strings.Contains(string(r.Payload), `"`+k+`"`) {
				t.Fatalf("record %d: payload carries %q", i, k)
			}
		}
	}
}

// TestParseRefusesBadConsent: a record whose notice the cloud cannot trace
// fails the whole batch with a clear reason and a log code, never a silent drop.
func TestParseRefusesBadConsent(t *testing.T) {
	rec := func(consent string) string {
		return `{"schema":"viaform.learn/1","records":[{"schema":"viaform.learn/1","id":"a","consent":` + consent + `}]}`
	}
	longText := strings.Repeat("ViaForm learns from the parts it generates. ", 3)
	cases := []struct{ name, consent, code, says string }{
		{"no consent", "", "consent_missing", "consent is missing"},
		{"not granted", `{"granted":false,"notice_id":"` + noticeID + `","notice_sha256":"` + noticeSum + `"}`, "consent_not_granted", "granted"},
		{"no notice id", `{"granted":true,"notice_sha256":"` + noticeSum + `"}`, "notice_id_missing", "notice_id is missing"},
		{"empty notice id", `{"granted":true,"notice_id":"","notice_sha256":"` + noticeSum + `"}`, "notice_id_missing", "notice_id is missing"},
		{"old version field", `{"granted":true,"version":"2026-11"}`, "notice_id_missing", "notice_id is missing"},
		{"notice text as id", `{"granted":true,"notice_id":"` + longText + `","notice_sha256":"` + noticeSum + `"}`, "notice_id_too_long", "longer than 64 bytes"},
		{"malformed id", `{"granted":true,"notice_id":"Has Space","notice_sha256":"` + noticeSum + `"}`, "notice_id_malformed", "must match"},
		{"unknown id", `{"granted":true,"notice_id":"learn-notice-1999-01-01","notice_sha256":"` + noticeSum + `"}`, "notice_id_unknown", "not a known notice"},
		{"no hash", `{"granted":true,"notice_id":"` + noticeID + `"}`, "notice_sha256_mismatch", "notice_sha256 does not match"},
		{"wrong hash", `{"granted":true,"notice_id":"` + noticeID + `","notice_sha256":"` + strings.Repeat("0", 64) + `"}`, "notice_sha256_mismatch", "notice_sha256 does not match"},
	}
	for _, c := range cases {
		body := rec(c.consent)
		if c.consent == "" {
			body = `{"schema":"viaform.learn/1","records":[{"schema":"viaform.learn/1","id":"a"}]}`
		}
		_, err := Parse([]byte(body), "u1", time.Now())
		if !errors.Is(err, domain.ErrInvalid) {
			t.Errorf("%s: want ErrInvalid, got %v", c.name, err)
			continue
		}
		ce, ok := ConsentError(err)
		if !ok || ce.Code != c.code || ce.Index != 0 || !strings.Contains(err.Error(), c.says) {
			t.Errorf("%s: want code %s saying %q, got %v (%+v)", c.name, c.code, c.says, err, ce)
		}
		if strings.Contains(err.Error(), longText) {
			t.Errorf("%s: the reason echoes the notice text", c.name)
		}
	}
	// A refusal for another reason carries no consent code.
	if _, ok := ConsentError(&RecordError{Index: 0, Reason: "duplicate id in batch"}); ok {
		t.Fatal("a non-consent refusal reads as a consent one")
	}
}

func TestKnownNoticesAreWellFormed(t *testing.T) {
	for id, sum := range KnownNotices {
		if len(id) > MaxNoticeIDLen || !noticeIDRe.MatchString(id) || len(sum) != 64 || strings.Trim(sum, "0123456789abcdef") != "" {
			t.Errorf("notice %q: malformed entry %q", id, sum)
		}
	}
}
