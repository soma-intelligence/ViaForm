package blob

import (
	"context"
	"errors"
	"sync"
	"testing"
)

func TestFSWriteOnce(t *testing.T) {
	ctx := context.Background()
	f, err := NewFS(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	key := ObjectKey("team1", "sha256:abcd")
	wrote, err := f.Put(ctx, key, []byte("first"))
	if err != nil || !wrote {
		t.Fatalf("first put: %v %v", wrote, err)
	}
	wrote, err = f.Put(ctx, key, []byte("second"))
	if err != nil || wrote {
		t.Fatalf("second put should be a no-op: %v %v", wrote, err)
	}
	got, err := f.Get(ctx, key)
	if err != nil || string(got) != "first" {
		t.Fatalf("get: %q %v", got, err)
	}
	if ok, _ := f.Exists(ctx, key); !ok {
		t.Fatal("exists")
	}
	if _, err := f.Get(ctx, ObjectKey("team1", "nope")); !errors.Is(err, ErrNotFound) {
		t.Fatalf("missing: %v", err)
	}
	if ok, _ := f.Exists(ctx, ObjectKey("team2", "sha256:abcd")); ok {
		t.Fatal("object visible from another team")
	}
	for _, bad := range []string{"../x", "/abs", "a/../b", ""} {
		if _, err := f.Put(ctx, bad, nil); err == nil {
			t.Errorf("bad key %q accepted", bad)
		}
	}
}

func TestFSConcurrentPut(t *testing.T) {
	ctx := context.Background()
	f, _ := NewFS(t.TempDir())
	var wg sync.WaitGroup
	var mu sync.Mutex
	writes := 0
	for range 20 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			w, err := f.Put(ctx, "k/same", []byte("x"))
			if err != nil {
				t.Error(err)
			}
			if w {
				mu.Lock()
				writes++
				mu.Unlock()
			}
		}()
	}
	wg.Wait()
	if writes != 1 {
		t.Fatalf("want one write, got %d", writes)
	}
}
