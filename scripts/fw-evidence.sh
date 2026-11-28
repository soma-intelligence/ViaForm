#!/usr/bin/env bash
# Runs the HandKit firmware core tests and records the outcome as compat evidence on the
# versions of the firmware item and the board item it ran against.
#
#   scripts/fw-evidence.sh <project.viaform> <firmware item> <board item>
#
# Prints the id of the history commit that holds the evidence. Exits with the test run's status
# (the evidence is recorded either way: a failing run is evidence too), or 2 when the evidence
# could not be recorded. Set VIAFORM_COMPAT to a built viaform-compat binary to skip the build.
set -u

if [ $# -ne 3 ]; then
  echo "usage: $0 <project.viaform> <firmware item> <board item>" >&2
  exit 2
fi
project=$1
fw_item=$2
board_item=$3
root=$(cd "$(dirname "$0")/.." && pwd)
history="${project}-data/history"
log=$(mktemp)
trap 'rm -f "$log"' EXIT

# handkit-fw-core is a member of this workspace.
(cd "$root" && cargo test --release -p handkit-fw-core --features std) 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
result=pass
[ "$status" -eq 0 ] || result=fail
tests=$(awk '/^test result:/ { for (i = 1; i <= NF; i++) if ($i == "passed;") n += $(i - 1) } END { print n + 0 }' "$log")

if [ -n "${VIAFORM_COMPAT:-}" ]; then
  cli=("$VIAFORM_COMPAT")
else
  (cd "$root" && cargo build --release -q -p viaform-core --bin viaform-compat) || exit 2
  cli=("$root/target/release/viaform-compat")
fi
"${cli[@]}" evidence --project "$project" --history "$history" --check fw.test \
  --items "$fw_item,$board_item" --result "$result" --number "tests=$tests" || exit 2
exit "$status"
