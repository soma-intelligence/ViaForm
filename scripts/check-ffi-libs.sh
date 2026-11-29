#!/usr/bin/env bash
# Fails when a static bridge library the Xcode build links is older than the Rust sources it was
# built from: xcodebuild only links target/<triple>/release/libviaform_ffi.a and never rebuilds it,
# so an app self test would run an old engine. Rebuild with scripts/build-bridge.sh.
#
# Usage: scripts/check-ffi-libs.sh [triple...]   (default: aarch64-apple-darwin aarch64-apple-ios-sim)
set -u
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
triples=("$@")
[ ${#triples[@]} -gt 0 ] || triples=(aarch64-apple-darwin aarch64-apple-ios-sim)
status=0
for t in "${triples[@]}"; do
  lib="target/$t/release/libviaform_ffi.a"
  if [ ! -f "$lib" ]; then
    echo "missing $lib: run scripts/build-bridge.sh" >&2
    status=1
    continue
  fi
  newer=$(find bridge core compat pcb history asm* drawing make -name '*.rs' -newer "$lib" -not -path '*/target/*' 2>/dev/null | head -1)
  if [ -n "$newer" ]; then
    echo "$lib is older than $newer: run scripts/build-bridge.sh before the app self tests" >&2
    status=1
  fi
done
exit $status
