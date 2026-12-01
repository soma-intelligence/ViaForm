// Package pack reads and writes history packs, the one binary format the
// history crate (history/src/sync.rs, Pack::encode and Pack::decode) and the
// cloud share. Media type application/x-viaform-pack.
//
// Layout:
//
//	header   "viaform.history/1 pack\n"
//	refs     u64 big-endian length, then a JSON object {"refs/heads/main": "<id>", ...}
//	count    u64 big-endian number of objects
//	objects  per object: u64 big-endian length, then the encoded object bytes
//	sum      32 bytes, SHA-256 of everything above
//
// An object id is the SHA-256 of its encoded bytes, as 64 lowercase hex
// digits (history/src/id.rs). The pack carries no ids: the reader computes
// them, so an object can never claim the wrong address. The cloud treats the
// object bytes as opaque.
package pack

import (
	"bufio"
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"hash"
	"io"
	"regexp"
	"strconv"
	"strings"
)

// Format and Version name the history format the header announces.
const (
	Format  = "viaform.history"
	Version = 1
)

// Header opens every pack this package writes.
const Header = "viaform.history/1 pack\n"

// MediaType is the Content-Type of a pack body.
const MediaType = "application/x-viaform-pack"

// MaxRefsBytes bounds the JSON refs block.
const MaxRefsBytes = 1 << 20

const maxHeaderBytes = 64

// Object is one entry of a pack. ID is computed from Data, never read.
type Object struct {
	ID   string
	Data []byte
}

// IDOf is the id of encoded object bytes: SHA-256, 64 lowercase hex digits.
func IDOf(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

var (
	// ErrTooLarge is returned when an object exceeds the reader's limit.
	ErrTooLarge = errors.New("pack: object too large")
	// ErrChecksum is returned when the trailing SHA-256 does not match.
	ErrChecksum = errors.New("pack: checksum mismatch (damaged in transit?)")
)

var (
	idRe      = regexp.MustCompile(`^[0-9a-f]{64}$`)
	refPartRe = regexp.MustCompile(`^[A-Za-z0-9_-][A-Za-z0-9._-]*$`)
)

// ValidRefName reports whether name is a full history ref name: refs/heads/
// or refs/tags/ followed by at most 200 characters of letters, digits, '-',
// '_', '.' and '/', no empty part, no part starting with a dot, not ending in
// ".lock" (the rules of history/src/store.rs).
func ValidRefName(name string) bool {
	short, ok := strings.CutPrefix(name, "refs/heads/")
	if !ok {
		short, ok = strings.CutPrefix(name, "refs/tags/")
	}
	if !ok || short == "" || len(short) > 200 || short == "HEAD" || strings.HasSuffix(short, ".lock") {
		return false
	}
	for _, part := range strings.Split(short, "/") {
		if !refPartRe.MatchString(part) {
			return false
		}
	}
	return true
}

// Reader decodes a pack one object at a time. Next verifies the checksum
// when it reaches the end, so a caller must treat objects as provisional
// until Next returns io.EOF.
type Reader struct {
	r         *bufio.Reader
	h         hash.Hash
	maxBytes  int64
	started   bool
	refs      map[string]string
	remaining uint64
	done      bool
}

// NewReader reads a pack from r, refusing objects larger than maxObjectBytes.
func NewReader(r io.Reader, maxObjectBytes int64) *Reader {
	return &Reader{r: bufio.NewReader(r), h: sha256.New(), maxBytes: maxObjectBytes}
}

// read fills buf and hashes it.
func (p *Reader) read(buf []byte) error {
	if _, err := io.ReadFull(p.r, buf); err != nil {
		return unexpected(err)
	}
	p.h.Write(buf)
	return nil
}

func (p *Reader) u64() (uint64, error) {
	var b [8]byte
	if err := p.read(b[:]); err != nil {
		return 0, err
	}
	return binary.BigEndian.Uint64(b[:]), nil
}

func (p *Reader) start() error {
	if p.started {
		return nil
	}
	p.started = true
	line, err := p.r.ReadSlice('\n')
	if err != nil {
		if errors.Is(err, bufio.ErrBufferFull) || len(line) >= maxHeaderBytes {
			return errors.New("pack: no header")
		}
		return fmt.Errorf("pack: read header: %w", unexpected(err))
	}
	if len(line) > maxHeaderBytes {
		return errors.New("pack: no header")
	}
	p.h.Write(line)
	tag, ok := strings.CutSuffix(string(line), " pack\n")
	if !ok {
		return errors.New("pack: bad header")
	}
	v, ok := strings.CutPrefix(tag, Format+"/")
	n, err := strconv.ParseUint(v, 10, 64)
	if !ok || err != nil {
		return errors.New("pack: bad header")
	}
	if n > Version {
		return fmt.Errorf("pack: written by a newer ViaForm (%s); update to read it", tag)
	}
	if n != Version {
		return fmt.Errorf("pack: unsupported version %s", tag)
	}
	size, err := p.u64()
	if err != nil {
		return fmt.Errorf("pack: read refs length: %w", err)
	}
	if size > MaxRefsBytes {
		return errors.New("pack: refs block too large")
	}
	raw := make([]byte, size)
	if err := p.read(raw); err != nil {
		return fmt.Errorf("pack: read refs: %w", err)
	}
	refs := map[string]string{}
	dec := json.NewDecoder(bytes.NewReader(raw))
	if err := dec.Decode(&refs); err != nil || dec.More() || refs == nil {
		return errors.New("pack: refs are not a JSON object of strings")
	}
	for name, id := range refs {
		if !ValidRefName(name) {
			return fmt.Errorf("pack: bad ref name %q", name)
		}
		if !idRe.MatchString(id) {
			return fmt.Errorf("pack: ref %q: bad object id", name)
		}
	}
	p.refs = refs
	if p.remaining, err = p.u64(); err != nil {
		return fmt.Errorf("pack: read object count: %w", err)
	}
	return nil
}

// Refs returns the sender's refs (full history names to object ids). The
// cloud does not apply them: refs move through the refs API.
func (p *Reader) Refs() (map[string]string, error) {
	if err := p.start(); err != nil {
		return nil, err
	}
	return p.refs, nil
}

// Count is the number of objects the pack announces.
func (p *Reader) Count() (uint64, error) {
	if _, err := p.Refs(); err != nil {
		return 0, err
	}
	return p.remaining, nil
}

// Next returns the next object, or io.EOF once the checksum is verified and
// nothing follows it.
func (p *Reader) Next() (Object, error) {
	if p.done {
		return Object{}, io.EOF
	}
	if err := p.start(); err != nil {
		return Object{}, err
	}
	if p.remaining == 0 {
		var sum [sha256.Size]byte
		if _, err := io.ReadFull(p.r, sum[:]); err != nil {
			return Object{}, fmt.Errorf("pack: read checksum: %w", unexpected(err))
		}
		if !bytes.Equal(sum[:], p.h.Sum(nil)) {
			return Object{}, ErrChecksum
		}
		if _, err := p.r.ReadByte(); !errors.Is(err, io.EOF) {
			if err != nil {
				return Object{}, fmt.Errorf("pack: after checksum: %w", err)
			}
			return Object{}, errors.New("pack: trailing bytes")
		}
		p.done = true
		return Object{}, io.EOF
	}
	size, err := p.u64()
	if err != nil {
		return Object{}, fmt.Errorf("pack: read object length: %w", err)
	}
	if size > uint64(p.maxBytes) {
		return Object{}, ErrTooLarge
	}
	data := make([]byte, size)
	if err := p.read(data); err != nil {
		return Object{}, fmt.Errorf("pack: read object: %w", err)
	}
	p.remaining--
	return Object{ID: IDOf(data), Data: data}, nil
}

func unexpected(err error) error {
	if errors.Is(err, io.EOF) {
		return io.ErrUnexpectedEOF
	}
	return err
}

// Writer encodes a pack whose object count is known up front.
type Writer struct {
	out    io.Writer // the destination
	w      io.Writer // the destination and the hash
	h      hash.Hash
	left   uint64
	closed bool
}

// NewWriter writes the header, refs and count to w. refs may be nil (sent as
// {}). Write exactly count objects, then Close to append the checksum.
func NewWriter(w io.Writer, refs map[string]string, count int) (*Writer, error) {
	if count < 0 {
		return nil, errors.New("pack: negative count")
	}
	for name, id := range refs {
		if !ValidRefName(name) || !idRe.MatchString(id) {
			return nil, fmt.Errorf("pack: bad ref %q", name)
		}
	}
	if refs == nil {
		refs = map[string]string{}
	}
	// Sorted keys, no HTML escaping, no spaces: the bytes serde_json writes
	// for the history crate's BTreeMap, so a pack re-encodes identically.
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(refs); err != nil {
		return nil, err
	}
	raw := bytes.TrimSuffix(buf.Bytes(), []byte("\n"))
	p := &Writer{out: w, h: sha256.New(), left: uint64(count)}
	p.w = io.MultiWriter(w, p.h)
	var n [8]byte
	head := []byte(Header)
	binary.BigEndian.PutUint64(n[:], uint64(len(raw)))
	head = append(head, n[:]...)
	head = append(head, raw...)
	binary.BigEndian.PutUint64(n[:], uint64(count))
	head = append(head, n[:]...)
	if _, err := p.w.Write(head); err != nil {
		return nil, err
	}
	return p, nil
}

// Write appends one object.
func (p *Writer) Write(data []byte) error {
	if p.closed || p.left == 0 {
		return errors.New("pack: more objects than announced")
	}
	var n [8]byte
	binary.BigEndian.PutUint64(n[:], uint64(len(data)))
	if _, err := p.w.Write(n[:]); err != nil {
		return err
	}
	if _, err := p.w.Write(data); err != nil {
		return err
	}
	p.left--
	return nil
}

// Close appends the checksum. It fails, writing nothing, when fewer objects
// than announced were written: the reader then sees a truncated pack.
func (p *Writer) Close() error {
	if p.closed {
		return nil
	}
	if p.left != 0 {
		return fmt.Errorf("pack: %d announced objects not written", p.left)
	}
	p.closed = true
	_, err := p.out.Write(p.h.Sum(nil))
	return err
}
