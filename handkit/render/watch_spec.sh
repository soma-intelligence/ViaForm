#!/bin/sh
# Re-renders the hero still, the assembly images and the PDF guide each time the CAD workstream
# writes a newer spec.json (docs/handkit/cad/spec.json if present, else handkit/spec.json).
#
#   handkit/render/watch_spec.sh          # loop until stopped (Ctrl-C)
#   handkit/render/watch_spec.sh once     # one check: render only if spec.json is newer than the last run
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
cd "$REPO"
STAMP="$HERE/.frames/spec.stamp"
mkdir -p "$HERE/.frames"
[ -e "$STAMP" ] || touch -t 197001010000 "$STAMP"

spec() {
  if [ -e docs/handkit/cad/spec.json ]; then echo docs/handkit/cad/spec.json; else echo handkit/spec.json; fi
}

render() {
  echo "spec.json changed: $(spec), rendering hero, assembly images and guide"
  "${BLENDER:-/opt/homebrew/bin/blender}" -b -noaudio --python-exit-code 1 -P handkit/render/shots.py -- hero final docs/handkit/render 2>&1 \
    | grep -E "WROTE|TIME|Error|Traceback" || true
  "$HERE/render_all.sh" assembly final
  "${PYTHON:-python3}" handkit/render/make_guide.py
  touch "$STAMP"
}

while :; do
  S="$(spec)"
  if [ -e "$S" ] && [ "$S" -nt "$STAMP" ]; then
    # Let the CAD finish writing (render_all.sh also waits for the GLB to settle).
    sleep 60
    render
  fi
  [ "${1:-}" = once ] && break
  sleep 60
done
