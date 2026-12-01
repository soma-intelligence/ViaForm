#!/bin/sh
# Reruns the whole HandKit FEA on one CAD export and rewrites results.json, candidate/,
# candidate/table.md, candidate/requests.md and cad_requests.md.
#
#   docs/handkit/fea/tools/run.sh [CAD_DIR] [THREADS_PER_GROUP] [FIRST_MD]
#
# CAD_DIR (default docs/handkit/cad) holds assembly.json and parts/. It is copied to a
# snapshot first (another session may rewrite the export during the run) and the copy's
# sha256 must equal the source's before and after the copy. The long entries (forearm_frame
# and the frame joint) run in their own groups beside FEA_GROUPS (env, default 4) groups of the
# other parts, so the run takes about as long as the frame. FIRST_MD (optional) is the hand-written "First, in order" list of
# cad_requests.md; without it the list is the five weakest stiff parts.
# STEP (env, default all): solve runs the parts only (the snapshot's out/ folder), report
# rebuilds the docs from an existing out/ folder, all does both.
set -eu
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
FEA="$ROOT/docs/handkit/fea"
CAD=${1:-"$ROOT/docs/handkit/cad"}
THREADS=${2:-4}
FIRST=${3:-}
cd "$ROOT"
sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
SHA=$(sha "$CAD/assembly.json")
SNAP="${TMPDIR:-/tmp}/viaform-fea-$(echo "$SHA" | cut -c1-8)"
if [ ! -f "$SNAP/assembly.json" ] || [ "$(sha "$SNAP/assembly.json")" != "$SHA" ]; then
    rm -rf "$SNAP" && mkdir -p "$SNAP"
    cp -R "$CAD/." "$SNAP/"
fi
STEP=${STEP:-all}
[ "$STEP" = report ] || rm -rf "$SNAP/out"
[ "$(sha "$SNAP/assembly.json")" = "$SHA" ] && [ "$(sha "$CAD/assembly.json")" = "$SHA" ] || { echo "the export changed during the copy, run again" >&2; exit 2; }
echo "CAD $SHA, snapshot $SNAP"
[ "$STEP" = report ] || cargo build --release -p viaform-generative --bin viaform-fea
BIN="$ROOT/target/release/viaform-fea"
OUT="$SNAP/out"
LONG1=forearm_frame
LONG2=joint_forearm_frame_on_forearm_frame_elbow
run() { g=$1; shift; mkdir -p "$OUT/$g"; "$BIN" "$SNAP/assembly.json" --auto --json --params "$FEA/handkit_params.json" --out "$OUT/$g" --threads "$THREADS" "$@" > "$OUT/$g.log" 2>&1 || true; }
# The other parts in FEA_GROUPS groups dealt round-robin from the assembly's part list.
FEA_GROUPS=${FEA_GROUPS:-4}
if [ "$STEP" != report ]; then
i=0
while [ "$i" -lt "$FEA_GROUPS" ]; do
    set --
    for n in $(python3 -c "import json,sys; a=json.load(open(sys.argv[1])); ns=[p['name'] for p in a['parts'] if p['name'] != sys.argv[2]]; print(' '.join(ns[int(sys.argv[3])::int(sys.argv[4])]))" "$SNAP/assembly.json" "$LONG1" "$i" "$FEA_GROUPS"); do
        set -- "$@" --part "$n"
    done
    [ $# -gt 0 ] && run "c$i" "$@" &
    i=$((i + 1))
done
run a --part "$LONG1" &
run b --part "$LONG2" &
wait
fi
[ "$STEP" = solve ] && { echo "solved: $OUT"; exit 0; }
rm -f "$FEA"/candidate/*.json "$FEA"/candidate/*.png
python3 "$FEA/tools/merge.py" "$FEA/candidate" "$OUT"/c*/ "$OUT/a" "$OUT/b"
python3 "$FEA/tools/summary.py" "$FEA" "CANDIDATE $(echo "$SHA" | cut -c1-8)" "$SHA"
python3 "$FEA/tools/requests.py" "$FEA/candidate" "$SNAP/parts" "$OUT/requests.json"
python3 "$FEA/tools/report.py" "$FEA" "$OUT/requests.json" "$SHA" ${FIRST:+"$FIRST"}
echo "done: $FEA/results.json"
