#!/usr/bin/env bash
# Runs the tests of a firmware item's crate and records the outcome as compat evidence on the
# versions of the firmware item and the board item it ran against.
#
#   scripts/fw-evidence.sh <project.viaform> <firmware item> <board item>
#
# The evidence names the firmware version imported in the project, so the crate tested must be
# that copy: the crate folder the item was imported from (its `origin`) is compared with the
# project's `firmware/<item>/` files before and after the run, and any difference refuses with
# "firmware changed since import: re-import first".
#
# Prints the id of the history commit that holds the evidence. Exits with the test run's status
# (the evidence is recorded either way: a failing run is evidence too), or 2 when the evidence
# could not be recorded. Set VIAFORM_COMPAT to a built viaform-compat binary to skip the build,
# and VIAFORM_FW_TEST to a command that replaces `cargo test` (run in the crate folder).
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

item_json=$(unzip -p "$project" "items/$fw_item.json" 2>/dev/null) || item_json=""
if [ -z "$item_json" ]; then
  echo "$fw_item is not an item of $project: save it with its compat stage first" >&2
  exit 2
fi
crate=$(printf '%s' "$item_json" | tr -d '\n' | sed -n 's/.*"origin"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')
if [ -z "$crate" ] || [ ! -d "$crate" ]; then
  echo "$fw_item has no imported crate folder (origin ${crate:-none}): import the firmware first" >&2
  exit 2
fi

# Same files, same bytes: every imported entry matches the crate, and the crate holds no other
# source file (the import takes *.rs and *.toml outside target/ and hidden folders).
same_as_import() {
  local prefix="firmware/$fw_item/" entry rel want have imported
  imported=$(unzip -Z1 "$project" "${prefix}*" 2>/dev/null | sort)
  [ -n "$imported" ] || return 1
  while IFS= read -r entry; do
    rel=${entry#"$prefix"}
    [ -f "$crate/$rel" ] || return 1
    want=$(unzip -p "$project" "$entry" | shasum -a 256 | cut -d' ' -f1)
    have=$(shasum -a 256 < "$crate/$rel" | cut -d' ' -f1)
    [ "$want" = "$have" ] || return 1
  done <<< "$imported"
  local on_disk
  on_disk=$(cd "$crate" && find . \( -name target -o -name '.*' ! -name . \) -prune -o -type f \( -name '*.rs' -o -name '*.toml' \) -print \
    | sed "s|^\./|$prefix|" | sort)
  [ "$on_disk" = "$imported" ]
}

if ! same_as_import; then
  echo "firmware changed since import: re-import first ($crate)" >&2
  exit 2
fi

if [ -n "${VIAFORM_FW_TEST:-}" ]; then
  (cd "$crate" && sh -c "$VIAFORM_FW_TEST") 2>&1 | tee "$log"
else
  (cd "$crate" && cargo test --release --features std) 2>&1 | tee "$log"
fi
status=${PIPESTATUS[0]}

# A crate edited while the tests ran was not the imported copy either.
if ! same_as_import; then
  echo "firmware changed since import: re-import first ($crate)" >&2
  exit 2
fi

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
