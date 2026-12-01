package pack

import (
	"bytes"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func encode(t *testing.T, refs map[string]string, objs ...[]byte) []byte {
	t.Helper()
	var buf bytes.Buffer
	w, err := NewWriter(&buf, refs, len(objs))
	if err != nil {
		t.Fatal(err)
	}
	for _, o := range objs {
		if err := w.Write(o); err != nil {
			t.Fatal(err)
		}
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

// readAll decodes a whole pack.
func readAll(t *testing.T, b []byte, max int64) (map[string]string, []Object, error) {
	t.Helper()
	r := NewReader(bytes.NewReader(b), max)
	var objs []Object
	for {
		o, err := r.Next()
		if errors.Is(err, io.EOF) {
			refs, _ := r.Refs()
			return refs, objs, nil
		}
		if err != nil {
			return nil, objs, err
		}
		objs = append(objs, o)
	}
}

func TestRoundTrip(t *testing.T) {
	in := [][]byte{[]byte("blob 5\x00hello"), nil, bytes.Repeat([]byte{7}, 1000)}
	main := IDOf(in[0])
	b := encode(t, map[string]string{"refs/heads/main": main, "refs/tags/v1": main}, in...)
	if !bytes.HasPrefix(b, []byte(Header)) {
		t.Fatal("missing header")
	}
	refs, objs, err := readAll(t, b, 1<<20)
	if err != nil {
		t.Fatal(err)
	}
	if len(refs) != 2 || refs["refs/heads/main"] != main {
		t.Fatalf("refs: %v", refs)
	}
	if len(objs) != len(in) {
		t.Fatalf("want %d objects, got %d", len(in), len(objs))
	}
	for i, o := range objs {
		if o.ID != IDOf(in[i]) || !bytes.Equal(o.Data, in[i]) {
			t.Fatalf("object %d differs", i)
		}
	}
}

func TestEmptyPack(t *testing.T) {
	b := encode(t, nil)
	refs, objs, err := readAll(t, b, 10)
	if err != nil || len(objs) != 0 || len(refs) != 0 {
		t.Fatalf("empty pack: %v %v %v", refs, objs, err)
	}
	if !bytes.Contains(b, []byte("{}")) {
		t.Fatal("nil refs must be written as {}")
	}
}

func TestLimitsAndCorruption(t *testing.T) {
	b := encode(t, nil, make([]byte, 100))
	if _, _, err := readAll(t, b, 10); !errors.Is(err, ErrTooLarge) {
		t.Fatalf("want ErrTooLarge, got %v", err)
	}
	if _, _, err := readAll(t, b[:len(b)-40], 1000); !errors.Is(err, io.ErrUnexpectedEOF) {
		t.Fatalf("want unexpected EOF, got %v", err)
	}
	// A pack without its checksum is truncated, not complete.
	if _, _, err := readAll(t, b[:len(b)-32], 1000); !errors.Is(err, io.ErrUnexpectedEOF) {
		t.Fatalf("want unexpected EOF, got %v", err)
	}
	if _, _, err := readAll(t, []byte("NOTAPACK"), 10); err == nil {
		t.Fatal("want bad header")
	}
	damaged := bytes.Clone(b)
	damaged[len(damaged)-50] ^= 1
	if _, _, err := readAll(t, damaged, 1000); !errors.Is(err, ErrChecksum) {
		t.Fatalf("want checksum error, got %v", err)
	}
	if _, _, err := readAll(t, append(bytes.Clone(b), 0), 1000); err == nil {
		t.Fatal("want trailing bytes refused")
	}
	newer := bytes.Replace(b, []byte("viaform.history/1 pack"), []byte("viaform.history/2 pack"), 1)
	if _, _, err := readAll(t, newer, 1000); err == nil || !strings.Contains(err.Error(), "newer ViaForm") {
		t.Fatalf("want newer format refused, got %v", err)
	}
}

func TestBadRefsAndCounts(t *testing.T) {
	id := IDOf([]byte("x"))
	for _, refs := range []map[string]string{
		{"main": id},
		{"refs/heads/../x": id},
		{"refs/heads/a": "sha256:" + id},
		{"refs/heads/a": strings.ToUpper(id)},
	} {
		if _, err := NewWriter(io.Discard, refs, 0); err == nil {
			t.Errorf("refs %v accepted", refs)
		}
	}
	w, _ := NewWriter(io.Discard, nil, 1)
	if err := w.Close(); err == nil {
		t.Fatal("close before every announced object must fail")
	}
	_ = w.Write([]byte("a"))
	if err := w.Write([]byte("b")); err == nil {
		t.Fatal("more objects than announced must fail")
	}
}

// testdata is the folder shared with the Rust crates (cloud/testdata).
func testdata(name string) string { return filepath.Join("..", "..", "testdata", name) }

// TestReadsHistoryCratePack reads a pack the history crate encoded
// (history/tests/cloud_interop.rs) and re-encodes it to the same bytes.
func TestReadsHistoryCratePack(t *testing.T) {
	b, err := os.ReadFile(testdata("history-push.vfpack"))
	if err != nil {
		t.Fatalf("read the history crate pack (run VIAFORM_WRITE_TESTDATA=1 cargo test in history/): %v", err)
	}
	refs, objs, err := readAll(t, b, 1<<20)
	if err != nil {
		t.Fatalf("the history crate pack is refused: %v", err)
	}
	if refs["refs/heads/main"] == "" || refs["refs/tags/v1"] == "" || len(objs) == 0 {
		t.Fatalf("unexpected pack: %d refs, %d objects", len(refs), len(objs))
	}
	held := map[string]bool{}
	data := make([][]byte, len(objs))
	for i, o := range objs {
		held[o.ID] = true
		data[i] = o.Data
	}
	for name, id := range refs {
		if !held[id] {
			t.Fatalf("ref %s points outside the pack", name)
		}
	}
	if again := encode(t, refs, data...); !bytes.Equal(again, b) {
		t.Fatal("re-encoding the history crate pack changed its bytes")
	}
}
