#!/usr/bin/env bash
# Records tests/golden/cp437_terminal with the C++ CP437 runtime: what it sends to a
# terminal for a frame of tests/golden/cp437_frames and for all characters.
#
# Usage: record_terminal.sh RUNTIME_DIR     (see record.sh)
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
source="$1/numabe/engine/game_app.cpp"
golden=$(cd "$here/../../tests/golden" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

{
  sed -n '/^template <uint16_t C> static int UTF8/,/^};/p' "$source"
  sed -n '/^#define FLUSH()/,/^bool running = false;/p' "$source" | sed '$d'
} > "$scratch/print_excerpt.inc"
# `Print` keeps 2.3 MB on the stack, more than Windows programs have.
stack=()
[[ $(uname) == MINGW* ]] && stack=(-Wl,--stack,16777216)
g++ -std=gnu++17 -O2 -w -I"$scratch" "$here/record_terminal.cpp" -o "$scratch/record" "${stack[@]}"

gzip -dc "$golden/cp437_frames/spawn.cells.gz" > "$scratch/spawn"
for glyph in $(seq 0 255); do
  printf "\\x$(printf %x "$glyph")\\x$(printf %x $((16 + glyph * 7 / 5 % 216)))\\x$(printf %x $((16 + glyph / 3)))"
done > "$scratch/glyphs"

mkdir -p "$golden/cp437_terminal"
gzip -9nc "$scratch/glyphs" > "$golden/cp437_terminal/glyphs.cells.gz"
for colors in xterm console; do
  "$scratch/record" "$scratch/spawn" 240 $colors | gzip -9nc > "$golden/cp437_terminal/spawn.$colors.gz"
  "$scratch/record" "$scratch/glyphs" 16 $colors | gzip -9nc > "$golden/cp437_terminal/glyphs.$colors.gz"
done
