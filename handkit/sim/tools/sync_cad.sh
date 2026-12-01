#!/bin/sh
# Regenerates the simulator's CAD geometry after a CAD change, in one command:
#   handkit/sim/tools/sync_cad.sh [--force] [--no-render]
# 1. cad_sync.py: part STLs -> link-frame visual meshes and collision hulls
#    (docs/handkit/sim/cad_model, cached per part by STL sha256);
# 2. handkit-sim pose: checks the simulator FK against the CAD poses and writes the pose files;
# 3. handkit-sim export: MJCF of the hand and of the stand scene;
# 4. the CAD vs simulator compare renders (unless --no-render).
# Then rerun `handkit-sim validate` (and train/eval when the geometry moved).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
force=""
render=1
for a in "$@"; do
  case "$a" in
    --force) force="--force" ;;
    --no-render) render=0 ;;
  esac
done
cd "$repo"
python3 handkit/sim/tools/cad_sync.py $force --no-render
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target/hk-sim}"
cargo build --release -p handkit-sim
sim="$CARGO_TARGET_DIR/release/handkit-sim"
"$sim" pose
"$sim" export
if [ "$render" = 1 ]; then
  blender=${BLENDER:-/Applications/Blender.app/Contents/MacOS/Blender}
  for p in home power_grasp; do
    "$blender" -b --factory-startup -P handkit/sim/tools/render_cad_compare.py -- \
      docs/handkit/sim/cad_compare/sim_$p.json docs/handkit/sim/cad_compare/compare_$p.png $p
  done
fi
echo "CAD sync done: docs/handkit/sim/cad_model, cad_compare"
