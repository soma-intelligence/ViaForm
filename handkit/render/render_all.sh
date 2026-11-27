#!/bin/sh
# HandKit render pipeline: re-renders everything from the latest CAD, sim and assembly files.
#
#   handkit/render/render_all.sh [WHAT] [QUALITY]
#     WHAT     all (default) | stills | video | assembly | guide
#     QUALITY  final (default) | preview (small, few samples, written to a scratch folder)
#
# Outputs (final): docs/handkit/render/handkit_*.png, docs/handkit/render/handkit_catch.mp4,
# docs/handkit/assembly/images/*.png, docs/handkit/render/HandKit-assembly-guide.pdf.
# Episode: HK_EPISODE (default docs/handkit/sim/episodes/tennis_catch.json).
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
cd "$REPO"
BLENDER="${BLENDER:-/opt/homebrew/bin/blender}"
FFMPEG="${FFMPEG:-/opt/homebrew/bin/ffmpeg}"
PY="${PYTHON:-python3}"
WHAT="${1:-all}"
Q="${2:-final}"
EP="${HK_EPISODE:-docs/handkit/sim/episodes/tennis_catch.json}"
if [ "$Q" = "final" ]; then
  OUT="docs/handkit/render"
  IMG="docs/handkit/assembly/images"
else
  OUT="${HK_PREVIEW_DIR:-$HERE/.preview}"
  IMG="$OUT/assembly"
fi
FRAMES="$HERE/.frames/$Q"
mkdir -p "$OUT" "$IMG"

# The CAD workstream rewrites its exports in place: wait until they have been still for 60 s.
wait_stable() {
  for f in docs/handkit/cad/assembly_home.glb docs/handkit/cad/assembly.json docs/handkit/assembly/steps.json; do
    [ -e "$f" ] || continue
    while [ $(( $(date +%s) - $(stat -f %m "$f") )) -lt 60 ]; do
      echo "waiting for $f to settle"; sleep 15
    done
  done
}
wait_stable

stamp() { date +%s; }
# Shows the useful lines and keeps Blender's exit code: a failed geometry check stops the run.
run_blender() {
  log="$(mktemp -t hkrender)"
  rc=0
  "$BLENDER" -b -noaudio --python-exit-code 1 -P "$@" > "$log" 2>&1 || rc=$?
  grep -E "WROTE|TIME|DONE|FRAMES|CHECK|^  pin_|Error|Traceback|line [0-9]" "$log" || true
  rm -f "$log"
  if [ "$rc" -ne 0 ]; then echo "blender failed ($rc): $*"; exit "$rc"; fi
}

if [ "$WHAT" = all ] || [ "$WHAT" = stills ]; then
  t=$(stamp)
  run_blender handkit/render/shots.py -- all "$Q" "$OUT"
  echo "stills: $(( $(stamp) - t )) s"
fi

if [ "$WHAT" = all ] || [ "$WHAT" = video ]; then
  t=$(stamp)
  rm -rf "$FRAMES"
  run_blender handkit/render/anim.py -- "$EP" "$FRAMES" "$Q"
  FR=30
  [ "$Q" = preview ] && FR=5
  "$FFMPEG" -y -loglevel error -framerate "$FR" -pattern_type glob -i "$FRAMES/frame_*.png" \
    -c:v libx264 -pix_fmt yuv420p -crf 17 -preset slow -movflags +faststart \
    -vf "scale=trunc(iw/2)*2:trunc(ih/2)*2" "$OUT/handkit_catch.mp4"
  echo "video: $(( $(stamp) - t )) s -> $OUT/handkit_catch.mp4"
fi

if [ "$WHAT" = all ] || [ "$WHAT" = assembly ]; then
  t=$(stamp)
  run_blender handkit/render/assembly.py -- "$IMG" "$Q" all
  echo "assembly: $(( $(stamp) - t )) s"
fi

if [ "$WHAT" = all ] || [ "$WHAT" = guide ]; then
  if [ "$Q" = final ]; then
    "$PY" handkit/render/make_guide.py docs/handkit/render/HandKit-assembly-guide.pdf
  else
    echo "guide: built from final images only (run: render_all.sh guide)"
  fi
fi
