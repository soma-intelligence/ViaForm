#!/bin/sh
# HandKit dossier: a thin caller of viaform-report (report/, docs/report/README.md).
# Every sheet, image, film and the PDF come from the generic tool; this folder only holds the
# HandKit settings (handkit.report.json).
#
#   handkit/render/render_all.sh [final|preview] [extra viaform-report flags]
#
# final   (default) writes docs/handkit/render/dossier/
# preview writes handkit/render/.preview/ (small, few samples)
# Exit code: the tool's (0 ok, 1 a check failed, 2 bad input, 3 a render backend failed).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
cd "$REPO"
Q="${1:-final}"
[ $# -gt 0 ] && shift
if [ "$Q" = final ]; then
  OUT="docs/handkit/render/dossier"
  FLAGS=""
else
  OUT="${HK_PREVIEW_DIR:-$HERE/.preview}"
  FLAGS="--preview"
fi
# The CAD workstream rewrites its exports in place: wait until they have been still for 60 s.
for f in docs/handkit/cad/assembly.json docs/handkit/cad/assembly_home.glb; do
  [ -e "$f" ] || continue
  while [ $(( $(date +%s) - $(stat -f %m "$f") )) -lt 60 ]; do
    echo "waiting for $f to settle"; sleep 15
  done
done
cargo build -j 4 --offline --release -q -p viaform-report
rm -rf "$OUT"
# shellcheck disable=SC2086
exec target/release/viaform-report handkit/render/handkit.report.json --out "$OUT" $FLAGS "$@"
