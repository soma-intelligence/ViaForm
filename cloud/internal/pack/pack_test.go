package pack

import (
	"bytes"
	"errors"
	"io"
	"testing"
)

func TestRoundTrip(t *testing.T) {
	var buf bytes.Buffer
	w := NewWriter(&buf)
	in := []Object{{ID: "sha256:aa", Data: []byte("hello")}, {ID: "b", Data: nil}, {ID: "c", Data: bytes.Repeat([]byte{7}, 1000)}}
	for _, o := range in {
		if err := w.Write(o); err != nil {
			t.Fatal(err)
		}
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	r := NewReader(&buf, 1<<20)
	for i := range in {
		o, err := r.Next()
		if err != nil {
			t.Fatalf("object %d: %v", i, err)
		}
		if o.ID != in[i].ID || !bytes.Equal(o.Data, in[i].Data) {
			t.Fatalf("object %d differs", i)
		}
	}
	if _, err := r.Next(); err != io.EOF {
		t.Fatalf("want EOF, got %v", err)
	}
}

func TestEmptyPack(t *testing.T) {
	var buf bytes.Buffer
	if err := NewWriter(&buf).Close(); err != nil {
		t.Fatal(err)
	}
	if _, err := NewReader(&buf, 10).Next(); err != io.EOF {
		t.Fatalf("want EOF, got %v", err)
	}
}

func TestLimitsAndCorruption(t *testing.T) {
	var buf bytes.Buffer
	w := NewWriter(&buf)
	_ = w.Write(Object{ID: "x", Data: make([]byte, 100)})
	_ = w.Close()
	if _, err := NewReader(bytes.NewReader(buf.Bytes()), 10).Next(); !errors.Is(err, ErrTooLarge) {
		t.Fatalf("want ErrTooLarge, got %v", err)
	}
	if _, err := NewReader(bytes.NewReader(buf.Bytes()[:20]), 1000).Next(); !errors.Is(err, io.ErrUnexpectedEOF) {
		t.Fatalf("want unexpected EOF, got %v", err)
	}
	if _, err := NewReader(bytes.NewReader([]byte("NOTAPACK")), 10).Next(); err == nil {
		t.Fatal("want bad magic")
	}
	// A pack without the end marker is truncated, not complete.
	trunc := buf.Bytes()[:buf.Len()-1]
	r := NewReader(bytes.NewReader(trunc), 1000)
	if _, err := r.Next(); err != nil {
		t.Fatal(err)
	}
	if _, err := r.Next(); !errors.Is(err, io.ErrUnexpectedEOF) {
		t.Fatalf("want unexpected EOF, got %v", err)
	}
}
