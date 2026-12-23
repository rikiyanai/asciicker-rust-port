#!/usr/bin/env bash
# Records the menus, the talk box, the on-screen keyboard and the gamepad screen of the
# C++ "Classic CP437" runtime (numabe/engine) in tests/golden/cp437_ui.
#
# Usage: record_menu.sh RUNTIME_DIR
#   RUNTIME_DIR  checkout as for record_ui.sh.
#
# Needs g++.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
port=$(cd "$here/../.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

commit=9d4048936edffb1facb9cdfb33e20f1e452f21ba
git -C "$runtime" archive "$commit" numabe/{engine,net,platform,server,shared} | tar -x -C "$scratch"
cd "$scratch/numabe"

sources=(
  engine/{font1,game,game_input,game_inventory_actions,game_menu_ui,game_render_bridge,rgba8,sprite}.cpp
  engine/{glyph_compositor,glyph_coverage_lookup,glyph_manifest,glyph_plane,glyph_sidecar}.cpp
  "$here/record_menu.cpp"
)
flags=(-O2 -w -DGAME -DPURE_TERM -DNDEBUG -D_USE_MATH_DEFINES
  -I. -Iengine -Iengine/render -Iplatform -Iserver)
printf '%s\0' "${sources[@]}" | xargs -0 -P 4 -I{} sh -c \
  'g++ -std=gnu++17 "$@" -c "$0" -o "'"$scratch"'/$(basename "$0").o"' {} "${flags[@]}"
for source in tinfl upng third_party/cjson/cJSON; do
  gcc "${flags[@]}" -c "engine/$source.c" -o "$scratch/$(basename "$source").o"
done

# The rest of the game is not needed: C++ functions that are missing return 0, other
# names become 64 zero bytes.
: > "$scratch/missing.s"
while ! g++ "$scratch"/*.o "$scratch/missing.s" -Wl,--no-demangle -o "$scratch/record_menu" \
  2> "$scratch/errors"; do
  sed -n "s/.*undefined reference to \`\(.*\)'.*/\1/p" "$scratch/errors" | sort -u > "$scratch/names"
  [ -s "$scratch/names" ] || { cat "$scratch/errors" >&2; exit 1; }
  sed -n -e '/^_Z/{s/.*/.text\n.globl "&"\n"&": xor %eax, %eax\nret/p;d}' \
    -e 's/.*/.data\n.globl "&"\n"&": .zero 64/p' "$scratch/names" >> "$scratch/missing.s"
done

mkdir -p "$port/tests/golden/cp437_ui"
"$scratch/record_menu" "$runtime/assets" "$scratch"
for file in "$scratch"/*.{cells,txt}; do
  gzip -9nc "$file" > "$port/tests/golden/cp437_ui/$(basename "$file").gz"
done
