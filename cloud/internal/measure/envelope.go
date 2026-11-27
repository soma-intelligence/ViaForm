// Package measure checks the envelope of shareable measurement records.
// Records follow schema viaform.measure/1, defined by the measure crate
// (measure/src/lib.rs); each one is the exact output of
// MeasureRecord::shareable() and a batch is what measure's share_batches
// emits. The cloud reads only the envelope fields below and keeps the rest of
// each record as sent.
//
// Batch:
//
//	{"schema": "viaform.measure/1", "records": [ <record>, ... ]}
//
// Record envelope (other fields are free):
//
//	{"schema": "viaform.measure/1",
//	 "id": "<record id, unique per user, 1..128 chars>",
//	 "kind": "scan" | "modal_test" | ...,
//	 "consent": {"shared_model": true, "notice_version": "<notice shown>",
//	             "accepted_utc": "<RFC 3339>", ...},
//	 ...}
//
// A record that still carries "operator" or "notes" did not go through
// shareable() and is refused: those fields never leave the device.
package measure

import (
	"bytes"
	"encoding/json"
	"fmt"
	"regexp"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
)

// Schema is the only accepted schema id.
const Schema = "viaform.measure/1"

// MaxRecords bounds one batch.
const MaxRecords = 1000

var (
	recordIDRe = regexp.MustCompile(`^[A-Za-z0-9._:-]{1,128}$`)
	kindRe     = regexp.MustCompile(`^[a-z][a-z0-9_]{0,63}$`)
)

// private lists the top-level fields shareable() always removes.
var private = []string{"operator", "notes"}

type batch struct {
	Schema  string            `json:"schema"`
	Records []json.RawMessage `json:"records"`
}

type envelope struct {
	Schema  *string `json:"schema"`
	ID      *string `json:"id"`
	Kind    *string `json:"kind"`
	Consent *struct {
		SharedModel   *bool   `json:"shared_model"`
		NoticeVersion *string `json:"notice_version"`
		AcceptedUTC   *string `json:"accepted_utc"`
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
func Parse(body []byte, userID string, now time.Time) ([]domain.MeasureRecord, error) {
	var b batch
	if err := json.Unmarshal(body, &b); err != nil {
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
	out := make([]domain.MeasureRecord, 0, len(b.Records))
	for i, raw := range b.Records {
		var e envelope
		var fields map[string]json.RawMessage
		if json.Unmarshal(raw, &e) != nil || json.Unmarshal(raw, &fields) != nil {
			return nil, &RecordError{i, "not a JSON object"}
		}
		switch {
		case e.Schema == nil || *e.Schema != Schema:
			return nil, &RecordError{i, "schema must be " + Schema}
		case e.ID == nil || !recordIDRe.MatchString(*e.ID):
			return nil, &RecordError{i, "id is missing or malformed"}
		case e.Kind == nil || !kindRe.MatchString(*e.Kind):
			return nil, &RecordError{i, "kind is missing or malformed"}
		case e.Consent == nil:
			return nil, &RecordError{i, "consent is missing"}
		case e.Consent.SharedModel == nil || !*e.Consent.SharedModel:
			return nil, &RecordError{i, "consent.shared_model must be true"}
		case e.Consent.NoticeVersion == nil || *e.Consent.NoticeVersion == "" || len(*e.Consent.NoticeVersion) > 64:
			return nil, &RecordError{i, "consent.notice_version is missing or malformed"}
		case e.Consent.AcceptedUTC == nil || !validTime(*e.Consent.AcceptedUTC):
			return nil, &RecordError{i, "consent.accepted_utc is missing or not RFC 3339"}
		}
		for _, k := range private {
			if _, ok := fields[k]; ok {
				return nil, &RecordError{i, k + " must not be shared (send MeasureRecord::shareable())"}
			}
		}
		if seen[*e.ID] {
			return nil, &RecordError{i, "duplicate id in batch"}
		}
		seen[*e.ID] = true
		var compact bytes.Buffer
		if err := json.Compact(&compact, raw); err != nil {
			return nil, &RecordError{i, "not valid JSON"}
		}
		out = append(out, domain.MeasureRecord{
			UserID: userID, RecordID: *e.ID, Schema: Schema, Kind: *e.Kind,
			ConsentVersion: *e.Consent.NoticeVersion, Payload: compact.Bytes(), ReceivedAt: now,
		})
	}
	return out, nil
}

func validTime(s string) bool {
	_, err := time.Parse(time.RFC3339, s)
	return err == nil
}
