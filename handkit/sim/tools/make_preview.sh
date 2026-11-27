#!/bin/sh
# Renders the recorded episodes with the real CAD geometry and joins them into
# docs/handkit/sim/preview.mp4 (25 fps, 4x slow motion, H.264, yuv420p).
#   handkit/sim/tools/make_preview.sh [work_dir]
# Renders docs/handkit/sim/episodes/{tennis_catch,foam_catch,tennis_miss}.json, those that
# exist. An episode that fails to render (for example an old format file) is skipped with
# its log path; preview.mp4 is only replaced when at least one clip rendered.
# BLENDER, FFMPEG, SLOWDOWN, EPISODES (input dir) and PREVIEW_OUT override the defaults; HK_ENGINE=WORKBENCH for a fast draft.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
work=${1:-$(mktemp -d -t hk_preview)}
blender=${BLENDER:-/Applications/Blender.app/Contents/MacOS/Blender}
ffmpeg=${FFMPEG:-$(command -v ffmpeg || echo /opt/homebrew/bin/ffmpeg)}
slowdown=${SLOWDOWN:-4}
episodes=${EPISODES:-$repo/docs/handkit/sim/episodes}
out=${PREVIEW_OUT:-$repo/docs/handkit/sim/preview.mp4}
mkdir -p "$work"
list="$work/list.txt"
: > "$list"
n=0
for ep in tennis_catch foam_catch tennis_miss; do
  src="$episodes/$ep.json"
  [ -f "$src" ] || continue
  rm -rf "$work/$ep"
  mkdir -p "$work/$ep"
  echo "rendering $ep"
  if ! "$blender" -b --factory-startup -P "$here/render_episode.py" -- "$src" "$work/$ep" "$slowdown" > "$work/$ep.log" 2>&1 \
     || [ ! -f "$work/$ep/frame_0001.png" ]; then
    echo "  skipped $ep: render failed, see $work/$ep.log" >&2
    grep -E 'old episode format|Error' "$work/$ep.log" | head -3 >&2 || true
    continue
  fi
  grep RENDERED "$work/$ep.log" || true
  "$ffmpeg" -y -loglevel error -framerate 25 -i "$work/$ep/frame_%04d.png" \
    -c:v libx264 -pix_fmt yuv420p -crf 20 -r 25 "$work/$ep.mp4"
  echo "file '$work/$ep.mp4'" >> "$list"
  n=$((n + 1))
done
if [ "$n" -eq 0 ]; then
  echo "no episode rendered; $out left as it was" >&2
  exit 1
fi
"$ffmpeg" -y -loglevel error -f concat -safe 0 -i "$list" -c copy "$out"
echo "wrote $out ($n clips, work dir $work)"
