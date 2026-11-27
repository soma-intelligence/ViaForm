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
//	 "consent": {"granted": true,
//	             "notice_id": "<id of the notice the user was shown>",
//	             "notice_sha256": "<SHA-256 of that notice's text, 64 hex>"},
//	 ...}
//
// The notice text stays on the client (learn/src/notice.rs). The cloud knows
// each notice by id and text hash (KnownNotices) and refuses the whole batch
// when a record's notice id is missing, too long, malformed or unknown, or its
// hash does not match: a record is never dropped silently.
package learn

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"regexp"
	"time"

	"github.com/soma-intelligence/viaform/cloud/internal/domain"
)

// Schema is the only accepted schema id.
const Schema = "viaform.learn/1"

// MaxRecords bounds one batch.
const MaxRecords = 1000

// MaxNoticeIDLen bounds consent.notice_id, in bytes.
const MaxNoticeIDLen = 64

// KnownNotices maps each collection notice id to the SHA-256 of its text, as
// the learn crate registers them (learn/src/notice.rs, NOTICES). Add a line
// when the app ships a new notice; never remove one while records under it
// may still be uploaded.
var KnownNotices = map[string]string{
	"learn-notice-2026-11-27": "c0a9f038c9eca66a415ac0bb164959f527786d26633cac4ef3c09c8fc81eafed",
}

var (
	recordIDRe = regexp.MustCompile(`^[A-Za-z0-9._:-]{1,128}$`)
	noticeIDRe = regexp.MustCompile(`^[a-z0-9._-]+$`)
)

type batch struct {
	Schema  string            `json:"schema"`
	Records []json.RawMessage `json:"records"`
}

type envelope struct {
	Schema  *string `json:"schema"`
	ID      *string `json:"id"`
	Consent *struct {
		Granted      *bool   `json:"granted"`
		NoticeID     *string `json:"notice_id"`
		NoticeSHA256 *string `json:"notice_sha256"`
	} `json:"consent"`
}

// RecordError says which record of a batch was refused and why. Code is a
// stable snake_case tag for logs; it is set only for consent refusals.
type RecordError struct {
	Index  int
	Reason string
	Code   string
}

func (e *RecordError) Error() string { return fmt.Sprintf("record %d: %s", e.Index, e.Reason) }
func (e *RecordError) Unwrap() error { return domain.ErrInvalid }

// ConsentError returns the refusal when err refused a record for its consent.
func ConsentError(err error) (*RecordError, bool) {
	var re *RecordError
	if errors.As(err, &re) && re.Code != "" {
		return re, true
	}
	return nil, false
}

// checkNotice validates the notice id and hash of a granted consent. The
// returned reason never echoes a value that failed the id format.
func checkNotice(id, sum *string) (code, reason string) {
	switch {
	case id == nil || *id == "":
		return "notice_id_missing", "consent.notice_id is missing"
	case len(*id) > MaxNoticeIDLen:
		return "notice_id_too_long", fmt.Sprintf("consent.notice_id is longer than %d bytes (send the notice id, not its text)", MaxNoticeIDLen)
	case !noticeIDRe.MatchString(*id):
		return "notice_id_malformed", "consent.notice_id must match [a-z0-9._-]{1,64}"
	}
	want, ok := KnownNotices[*id]
	switch {
	case !ok:
		return "notice_id_unknown", fmt.Sprintf("consent.notice_id %q is not a known notice", *id)
	case sum == nil || *sum != want:
		return "notice_sha256_mismatch", fmt.Sprintf("consent.notice_sha256 does not match notice %q", *id)
	}
	return "", ""
}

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
			return nil, &RecordError{i, "not a JSON object", ""}
		}
		switch {
		case e.Schema == nil || *e.Schema != Schema:
			return nil, &RecordError{i, "schema must be " + Schema, ""}
		case e.ID == nil || !recordIDRe.MatchString(*e.ID):
			return nil, &RecordError{i, "id is missing or malformed", ""}
		case e.Consent == nil:
			return nil, &RecordError{i, "consent is missing", "consent_missing"}
		case e.Consent.Granted == nil || !*e.Consent.Granted:
			return nil, &RecordError{i, "consent.granted must be true", "consent_not_granted"}
		}
		if code, reason := checkNotice(e.Consent.NoticeID, e.Consent.NoticeSHA256); code != "" {
			return nil, &RecordError{i, reason, code}
		}
		if seen[*e.ID] {
			return nil, &RecordError{i, "duplicate id in batch", ""}
		}
		seen[*e.ID] = true
		var compact bytes.Buffer
		if err := json.Compact(&compact, raw); err != nil {
			return nil, &RecordError{i, "not valid JSON", ""}
		}
		out = append(out, domain.LearnRecord{
			UserID: userID, RecordID: *e.ID, Schema: Schema, ConsentVersion: *e.Consent.NoticeID,
			Payload: compact.Bytes(), ReceivedAt: now,
		})
	}
	return out, nil
}
