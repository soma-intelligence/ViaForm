// Package pack is the transport framing for history objects between a client
// and the cloud. It carries opaque (id, bytes) pairs and knows nothing of what
// an object means; the history crate keeps its own on-disk format.
//
// Layout (media type application/x-viaform-pack):
//
//	magic   "VFPACK1\n"  (8 bytes)
//	repeat:
//	  id_len   uvarint, 1..256
//	  id       id_len bytes, ASCII
//	  size     uvarint
//	  data     size bytes
//	end     id_len 0
package pack

import (
	"bufio"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
)

// Magic opens every pack.
const Magic = "VFPACK1\n"

// MediaType is the Content-Type of a pack body.
const MediaType = "application/x-viaform-pack"

const maxIDLen = 256

// Object is one entry of a pack.
type Object struct {
	ID   string
	Data []byte
}

// ErrTooLarge is returned when an object exceeds the reader's limit.
var ErrTooLarge = errors.New("pack: object too large")

// Reader decodes a pack one object at a time.
type Reader struct {
	r        *bufio.Reader
	maxBytes int64
	started  bool
	done     bool
}

// NewReader reads a pack from r, refusing objects larger than maxObjectBytes.
func NewReader(r io.Reader, maxObjectBytes int64) *Reader {
	return &Reader{r: bufio.NewReader(r), maxBytes: maxObjectBytes}
}

// Next returns the next object, or io.EOF after the end marker.
func (p *Reader) Next() (Object, error) {
	if p.done {
		return Object{}, io.EOF
	}
	if !p.started {
		var m [len(Magic)]byte
		if _, err := io.ReadFull(p.r, m[:]); err != nil {
			return Object{}, fmt.Errorf("pack: read magic: %w", unexpected(err))
		}
		if string(m[:]) != Magic {
			return Object{}, errors.New("pack: bad magic")
		}
		p.started = true
	}
	idLen, err := binary.ReadUvarint(p.r)
	if err != nil {
		return Object{}, fmt.Errorf("pack: read id length: %w", unexpected(err))
	}
	if idLen == 0 {
		p.done = true
		return Object{}, io.EOF
	}
	if idLen > maxIDLen {
		return Object{}, errors.New("pack: id too long")
	}
	id := make([]byte, idLen)
	if _, err := io.ReadFull(p.r, id); err != nil {
		return Object{}, fmt.Errorf("pack: read id: %w", unexpected(err))
	}
	size, err := binary.ReadUvarint(p.r)
	if err != nil {
		return Object{}, fmt.Errorf("pack: read size: %w", unexpected(err))
	}
	if size > uint64(p.maxBytes) {
		return Object{}, ErrTooLarge
	}
	data := make([]byte, size)
	if _, err := io.ReadFull(p.r, data); err != nil {
		return Object{}, fmt.Errorf("pack: read data: %w", unexpected(err))
	}
	return Object{ID: string(id), Data: data}, nil
}

func unexpected(err error) error {
	if errors.Is(err, io.EOF) {
		return io.ErrUnexpectedEOF
	}
	return err
}

// Writer encodes a pack.
type Writer struct {
	w       io.Writer
	started bool
}

// NewWriter writes a pack to w. Call Close to write the end marker.
func NewWriter(w io.Writer) *Writer { return &Writer{w: w} }

func (p *Writer) start() error {
	if p.started {
		return nil
	}
	p.started = true
	_, err := io.WriteString(p.w, Magic)
	return err
}

// Write appends one object.
func (p *Writer) Write(o Object) error {
	if len(o.ID) == 0 || len(o.ID) > maxIDLen {
		return errors.New("pack: bad id length")
	}
	if err := p.start(); err != nil {
		return err
	}
	var buf [binary.MaxVarintLen64]byte
	n := binary.PutUvarint(buf[:], uint64(len(o.ID)))
	if _, err := p.w.Write(buf[:n]); err != nil {
		return err
	}
	if _, err := io.WriteString(p.w, o.ID); err != nil {
		return err
	}
	n = binary.PutUvarint(buf[:], uint64(len(o.Data)))
	if _, err := p.w.Write(buf[:n]); err != nil {
		return err
	}
	_, err := p.w.Write(o.Data)
	return err
}

// Close writes the end marker (and the magic, for an empty pack).
func (p *Writer) Close() error {
	if err := p.start(); err != nil {
		return err
	}
	_, err := p.w.Write([]byte{0})
	return err
}
