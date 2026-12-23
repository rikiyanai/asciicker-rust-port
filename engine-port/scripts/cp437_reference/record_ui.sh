#!/usr/bin/env bash
# Records the reference data in tests/golden/cp437_ui with the interface of the C++
# "Classic CP437" runtime (numabe/engine), the one that players install.
#
# Usage: record_ui.sh RUNTIME_DIR
#   RUNTIME_DIR  checkout as for record.sh. Files outside its sparse checkout are read
#                from the commit.
#
# Needs g++.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
port=$(cd "$here/../.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

commit=9d4048936edffb1facb9cdfb33e20f1e452f21ba
git -C "$runtime" archive "$commit" numabe/{engine,platform,server} | tar -x -C "$scratch"
cd "$scratch/numabe"

sources=(
  engine/{font1,rgba8,sprite}.cpp
  engine/{glyph_compositor,glyph_coverage_lookup,glyph_manifest,glyph_plane,glyph_sidecar}.cpp
)
flags=(-O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES
  -I. -Iengine -Iengine/render -Iplatform -Iserver)
for source in "${sources[@]}" "$here/record_ui.cpp"; do
  printf '%s\0' "$source"
done | xargs -0 -P 4 -I{} sh -c \
  'g++ -std=gnu++17 "$@" -c "$0" -o "'"$scratch"'/$(basename "$0").o"' {} "${flags[@]}"
gcc "${flags[@]}" -c engine/tinfl.c -o "$scratch/tinfl.o"
gcc "${flags[@]}" -c engine/third_party/cjson/cJSON.c -o "$scratch/cJSON.o"
g++ "$scratch"/*.o -o "$scratch/record_ui"

mkdir -p "$port/tests/golden/cp437_ui"
"$scratch/record_ui" "$runtime/assets" "$scratch"
for file in "$scratch"/*.cells; do
  gzip -9nc "$file" > "$port/tests/golden/cp437_ui/$(basename "$file").gz"
done
