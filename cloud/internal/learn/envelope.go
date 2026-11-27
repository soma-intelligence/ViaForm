// Package learn checks the envelope of shareable learning records. Records
// follow schema viaform.learn/1, emitted by the learn crate (learn/src/export.rs,
// ExportBatch): one wire form for both sides. The cloud reads only the
// envelope fields below and keeps the rest of each record as sent.
//
// Batch (other fields, such as learn_version and created_at_ms, are ignored):
//
//	{"schema": "viaform.learn/1", "records": [ <record>, ... ]}
//
// Record envelope (other fields are free):
//
//	{"schema": "viaform.learn/1",
//	 "id": "<client id, unique per user, 1..128 chars>",
//	 "consent": {"granted": true, "version": "<notice the user was shown>"},
//	 ...}
package learn

import (
	"bytes"
	"encoding/json"
	"fmt"
	"regexp"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
)

// Schema is the only accepted schema id.
const Schema = "viaform.learn/1"

// MaxRecords bounds one batch.
const MaxRecords = 1000

var recordIDRe = regexp.MustCompile(`^[A-Za-z0-9._:-]{1,128}$`)

type batch struct {
	Schema  string            `json:"schema"`
	Records []json.RawMessage `json:"records"`
}

type envelope struct {
	Schema  *string `json:"schema"`
	ID      *string `json:"id"`
	Consent *struct {
		Granted *bool   `json:"granted"`
		Version *string `json:"version"`
	} `json:"consent"`
}

// RecordError says which record of a batch was refused and why.
type RecordError struct {
	Index  int
	Reason string
}

func (e *RecordError) Error() string { return fmt.Sprintf("record %d: %s", e.Index, e.Reason) }
func (e *RecordError) Unwrap() error { return domain.ErrInvalid }

// Parse validates a batch and returns the records ready to store. The whole
// batch is refused at the first bad record, so a client never half-uploads.
func Parse(body []byte, userID string, now time.Time) ([]domain.LearnRecord, error) {
	var b batch
	dec := json.NewDecoder(bytes.NewReader(body))
	if err := dec.Decode(&b); err != nil {
		return nil, domain.Invalidf("batch is not valid JSON")
	}
	if b.Schema != Schema {
		return nil, domain.Invalidf("batch schema must be %s", Schema)
	}
	if len(b.Records) == 0 {
		return nil, domain.Invalidf("batch has no records")
	}
	if len(b.Records) > MaxRecords {
		return nil, domain.Invalidf("batch has more than %d records", MaxRecords)
	}
	seen := make(map[string]bool, len(b.Records))
	out := make([]domain.LearnRecord, 0, len(b.Records))
	for i, raw := range b.Records {
		var e envelope
		if err := json.Unmarshal(raw, &e); err != nil {
			return nil, &RecordError{i, "not a JSON object"}
		}
		switch {
		case e.Schema == nil || *e.Schema != Schema:
			return nil, &RecordError{i, "schema must be " + Schema}
		case e.ID == nil || !recordIDRe.MatchString(*e.ID):
			return nil, &RecordError{i, "id is missing or malformed"}
		case e.Consent == nil:
			return nil, &RecordError{i, "consent is missing"}
		case e.Consent.Granted == nil || !*e.Consent.Granted:
			return nil, &RecordError{i, "consent.granted must be true"}
		case e.Consent.Version == nil || *e.Consent.Version == "" || len(*e.Consent.Version) > 64:
			return nil, &RecordError{i, "consent.version is missing or malformed"}
		}
		if seen[*e.ID] {
			return nil, &RecordError{i, "duplicate id in batch"}
		}
		seen[*e.ID] = true
		var compact bytes.Buffer
		if err := json.Compact(&compact, raw); err != nil {
			return nil, &RecordError{i, "not valid JSON"}
		}
		out = append(out, domain.LearnRecord{
			UserID: userID, RecordID: *e.ID, Schema: Schema, ConsentVersion: *e.Consent.Version,
			Payload: compact.Bytes(), ReceivedAt: now,
		})
	}
	return out, nil
}
