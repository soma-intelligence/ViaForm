#!/bin/sh
# Copies the repository files the apps read at run time (the generative sample projects, the
# generated drone frame, the component files) into the app bundle, under SourceData/ with the
# repository's own layout. The app then reads its bundle and never the checkout, which lives on
# the Desktop where macOS asks for folder access.
#
# Run by Xcode as a build phase of ViaForm-macOS and ViaForm-iOS (apple/project.yml). Files are
# APFS clones (cp -c), so the copy costs no disk space and no time.
#
# What goes in, per sample (hand, drone): assembly.json, studies/*.json, results/*.json and the
# mesh files the assembly places (with the STL or 3MF sibling the BOM lists when it is there).
set -e
REPO="${SRCROOT:-$(dirname "$0")/../apple}/.."
DEST="${TARGET_BUILD_DIR:?}/${UNLOCALIZED_RESOURCES_FOLDER_PATH:?}/SourceData"
rm -rf "$DEST"
mkdir -p "$DEST/docs/generative" "$DEST/bom/tests"

put() { # put <path relative to the repo>
    [ -e "$REPO/$1" ] || return 0
    mkdir -p "$DEST/$(dirname "$1")"
    cp -cR "$REPO/$1" "$DEST/$1" 2>/dev/null || cp -R "$REPO/$1" "$DEST/$1"
}

put docs/generative/drone-frame.json
put docs/components
put bom/tests/fixtures
# VF-49: the prop5 study's two propellers, the Fluid workspace's ready example (generated meshes,
# skipped when absent: cargo run --release -p viaform-generative --example prop5).
put docs/generative/prop5/prop5.stl
put docs/generative/prop5/baseline51466.stl
for name in hand drone; do
    dir="docs/generative/$name"
    [ -f "$REPO/$dir/assembly.json" ] || continue
    put "$dir/assembly.json"
    put "$dir/studies"
    put "$dir/results"
    /usr/bin/python3 - "$REPO/$dir/assembly.json" <<'EOF' | while IFS= read -r f; do put "$dir/$f"; done
import json, os, sys
asm = json.load(open(sys.argv[1]))
seen = set()
for p in asm.get("parts", []):
    f = p.get("file")
    if not isinstance(f, str) or os.path.isabs(f) or f in seen:
        continue
    seen.add(f)
    print(f)
    stem, ext = os.path.splitext(f)
    for other in (".stl", ".3mf"):
        if other != ext.lower():
            print(stem + other)
EOF
done
echo "SourceData: $(du -sh "$DEST" | cut -f1) in $DEST"
