// Package migrations embeds the versioned SQL files. Each file NNNN_name.sql
// runs once, in name order, inside its own transaction.
package migrations

import "embed"

// FS holds every *.sql file of this directory.
//
//go:embed *.sql
var FS embed.FS
