package measure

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

const good = `{"schema":"viaform.measure/1","id":"m1","kind":"scan","created_utc":"2026-11-27T10:00:00Z",` +
	`"consent":{"shared_model":true,"notice_version":"2026-11-27","accepted_utc":"2026-11-20T09:12:00Z"},"content":{"points":3}}`

func wrap(records ...string) string {
	return `{"schema":"viaform.measure/1","records":[` + strings.Join(records, ",") + `]}`
}

func TestParseAccepts(t *testing.T) {
	recs, err := Parse([]byte(wrap(good, strings.Replace(good, `"m1"`, `"m2"`, 1))), "u1", time.Unix(0, 0))
	if err != nil {
		t.Fatal(err)
	}
	if len(recs) != 2 || recs[0].RecordID != "m1" || recs[1].ConsentVersion != "2026-11-27" || recs[0].Kind != "scan" || recs[0].UserID != "u1" {
		t.Fatalf("unexpected %+v", recs)
	}
	if !strings.Contains(string(recs[0].Payload), `"points":3`) {
		t.Fatal("payload lost free fields")
	}
}

func TestParseRefuses(t *testing.T) {
	cases := map[string]string{
		"bad json":       `{`,
		"batch schema":   `{"schema":"viaform.measure/2","records":[` + good + `]}`,
		"empty":          wrap(),
		"record schema":  wrap(strings.Replace(good, `"schema":"viaform.measure/1"`, `"schema":"viaform.learn/1"`, 1)),
		"no id":          wrap(strings.Replace(good, `"id":"m1",`, ``, 1)),
		"bad id":         wrap(strings.Replace(good, `"m1"`, `"has space"`, 1)),
		"no kind":        wrap(strings.Replace(good, `"kind":"scan",`, ``, 1)),
		"no consent":     wrap(`{"schema":"viaform.measure/1","id":"a","kind":"scan"}`),
		"not shared":     wrap(strings.Replace(good, `"shared_model":true`, `"shared_model":false`, 1)),
		"no notice":      wrap(strings.Replace(good, `"notice_version":"2026-11-27"`, `"notice_version":""`, 1)),
		"not accepted":   wrap(strings.Replace(good, `,"accepted_utc":"2026-11-20T09:12:00Z"`, ``, 1)),
		"bad time":       wrap(strings.Replace(good, `2026-11-20T09:12:00Z`, `yesterday`, 1)),
		"operator":       wrap(strings.Replace(good, `"kind":"scan",`, `"kind":"scan","operator":"op-7",`, 1)),
		"notes":          wrap(strings.Replace(good, `"kind":"scan",`, `"kind":"scan","notes":"free text",`, 1)),
		"duplicate":      wrap(good, good),
		"record not obj": wrap(`42`),
	}
	for name, body := range cases {
		if _, err := Parse([]byte(body), "u1", time.Now()); !errors.Is(err, domain.ErrInvalid) {
			t.Errorf("%s: want ErrInvalid, got %v", name, err)
		}
	}
}

// TestAcceptsMeasureCrateBatch reads the batch the Rust measure crate writes
// with share_batches (measure/tests/records.rs, test
// cloud_testdata_matches_the_share_batch): one wire form for both sides.
func TestAcceptsMeasureCrateBatch(t *testing.T) {
	body, err := os.ReadFile(filepath.Join("..", "..", "testdata", "measure-share.json"))
	if err != nil {
		t.Fatalf("read the measure crate batch (run VIAFORM_WRITE_TESTDATA=1 cargo test in measure/): %v", err)
	}
	recs, err := Parse(body, "u1", time.Unix(0, 0))
	if err != nil {
		t.Fatalf("the measure crate batch is refused: %v", err)
	}
	if len(recs) < 4 {
		t.Fatalf("want every shared example, got %d", len(recs))
	}
	kinds := map[string]bool{}
	for i, r := range recs {
		kinds[r.Kind] = true
		if r.Schema != Schema || r.ConsentVersion == "" {
			t.Fatalf("record %d: unexpected envelope %+v", i, r)
		}
		var fields map[string]json.RawMessage
		if err := json.Unmarshal(r.Payload, &fields); err != nil {
			t.Fatal(err)
		}
		if _, ok := fields["created_utc"]; !ok {
			t.Fatalf("record %d: payload lost created_utc", i)
		}
	}
	for _, k := range []string{"scan", "inspection", "sensor_stream"} {
		if !kinds[k] {
			t.Errorf("kind %s missing from the batch", k)
		}
	}
}
