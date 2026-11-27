package learn

import (
	"errors"
	"strings"
	"testing"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
)

const good = `{"schema":"viaform.learn/1","id":"r1","consent":{"granted":true,"version":"2026-11"},"part":{"mass_kg":1.2}}`

func TestParseAccepts(t *testing.T) {
	body := `{"schema":"viaform.learn/1","records":[` + good + `,` + strings.Replace(good, `"r1"`, `"r2"`, 1) + `]}`
	recs, err := Parse([]byte(body), "u1", time.Unix(0, 0))
	if err != nil {
		t.Fatal(err)
	}
	if len(recs) != 2 || recs[0].RecordID != "r1" || recs[1].ConsentVersion != "2026-11" || recs[0].UserID != "u1" {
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
		"no version":     `{"schema":"viaform.learn/1","records":[{"schema":"viaform.learn/1","id":"a","consent":{"granted":true}}]}`,
		"no id":          `{"schema":"viaform.learn/1","records":[{"schema":"viaform.learn/1","consent":{"granted":true,"version":"1"}}]}`,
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
