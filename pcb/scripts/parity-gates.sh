#!/bin/sh
# External parity gates for viaform-pcb's outputs, on the routed drone sample.
# Usage: pcb/scripts/parity-gates.sh <out-dir>
# Prints one PASS or FAIL line per gate and exits non-zero on the first failing gate. A gate whose
# tool is not installed prints SKIP with the install command and does not stop the run.
#   gerbv:      brew install gerbv
#   tracespace: npm install -g @tracespace/cli
#   KiCad 10:   brew install --cask kicad   (kicad-cli version must print 10.x)
# Nothing leaves this machine: every tool reads the files locally.
set -u
OUT="${1:?usage: parity-gates.sh <out-dir>}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
rm -f "$OUT"/*.gbr "$OUT"/*.drl "$OUT"/*.kicad_pcb "$OUT"/*.gbrjob "$OUT"/drc.json

echo "== writing the drone board into $OUT"
(cd "$ROOT" && cargo run -q -p viaform-pcb --release --example drone_fab -- "$OUT") || { echo "FAIL drone_fab"; exit 1; }
GBR=$(ls "$OUT"/*.gbr 2>/dev/null)
DRL=$(ls "$OUT"/*.drl 2>/dev/null)
[ -n "$GBR" ] || { echo "FAIL no Gerber file written"; exit 1; }
[ -n "$DRL" ] || { echo "FAIL no drill file written"; exit 1; }

# 1. gerbv renders every layer without complaint.
if command -v gerbv >/dev/null 2>&1; then
    # shellcheck disable=SC2086
    gerbv --export=png --output="$OUT/gerbv.png" $GBR $DRL 2>"$OUT/gerbv.err"
    code=$?
    if [ $code -eq 0 ] && ! grep -Eiq 'error|unknown|invalid' "$OUT/gerbv.err"; then
        echo "PASS gerbv $(gerbv --version 2>/dev/null | head -1)"
    else
        echo "FAIL gerbv (exit $code): $(grep -Ei 'error|unknown|invalid' "$OUT/gerbv.err" | head -3)"; exit 1
    fi
else
    echo "SKIP gerbv not installed (brew install gerbv)"
fi

# 2. tracespace turns every layer into an SVG.
if command -v tracespace >/dev/null 2>&1; then
    rm -rf "$OUT/tracespace"
    # shellcheck disable=SC2086
    if tracespace --out="$OUT/tracespace" $GBR $DRL >"$OUT/tracespace.log" 2>&1; then
        missing=""
        for f in $GBR $DRL; do
            b=$(basename "$f")
            ls "$OUT/tracespace" | grep -q "^${b%.*}" || missing="$missing $b"
        done
        if [ -z "$missing" ]; then echo "PASS tracespace $(tracespace --version 2>/dev/null)"; else echo "FAIL tracespace: no SVG for$missing"; exit 1; fi
    else
        echo "FAIL tracespace: $(tail -3 "$OUT/tracespace.log")"; exit 1
    fi
else
    echo "SKIP tracespace not installed (npm install -g @tracespace/cli)"
fi

# 3. KiCad 10 opens the board and runs its DRC.
KICAD_CLI=$(command -v kicad-cli || ls /Applications/KiCad/KiCad.app/Contents/MacOS/kicad-cli 2>/dev/null)
if [ -n "$KICAD_CLI" ]; then
    ver=$("$KICAD_CLI" version 2>/dev/null)
    case "$ver" in 10.*) ;; *) echo "FAIL kicad-cli is $ver, not 10.x"; exit 1 ;; esac
    "$KICAD_CLI" pcb drc --format json --output "$OUT/drc.json" "$OUT"/*.kicad_pcb >"$OUT/drc.log" 2>&1
    code=$?
    if python3 -c "import json,sys; d=json.load(open(sys.argv[1])); print(len(d.get('violations', [])))" "$OUT/drc.json" >"$OUT/drc.count" 2>/dev/null; then
        echo "PASS kicad-cli $ver opened the board (exit $code, $(cat "$OUT/drc.count") DRC violations)"
    else
        echo "FAIL kicad-cli $ver: $(tail -3 "$OUT/drc.log")"; exit 1
    fi
else
    echo "SKIP KiCad 10 not installed (brew install --cask kicad)"
fi
exit 0
