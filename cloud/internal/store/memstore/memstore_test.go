package memstore

import (
	"testing"

	"github.com/soma-intelligence/viaform/cloud/internal/store"
	"github.com/soma-intelligence/viaform/cloud/internal/store/storetest"
)

func TestContract(t *testing.T) {
	storetest.Run(t, func(*testing.T) store.Store { return New() })
}
