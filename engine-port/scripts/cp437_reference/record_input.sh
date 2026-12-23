#!/usr/bin/env bash
# Records the reference data in tests/golden/cp437_input with the sources of the Classic
# runtime: movement from input, gamepad mapping, sounds and weather.
#
# Usage: record_input.sh RUNTIME_DIR
#   RUNTIME_DIR  checkout of https://github.com/rikiyanai/AsciickerY92-CP437-runtime with
#                numabe/, recorded so far from commit 9d4048936edffb1facb9cdfb33e20f1e452f21ba
#
# Needs what record.sh needs.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
golden=$(cd "$here/../.." && pwd)/tests/golden/cp437_input
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$golden"

cd "$runtime/numabe"
flags=(-O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES
  -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver)
g++ -std=gnu++20 "${flags[@]}" -c "$here/record_input.cpp" -o "$scratch/record_input.o"
g++ -std=gnu++20 "${flags[@]}" -c engine/local_player_authority.cpp -o "$scratch/authority.o"
# Only for the volume by distance, the recorder has functions of its own for the sounds.
g++ -std=gnu++20 "${flags[@]}" -DAudioWalk=PlayWalk -DAudioJump=PlayJump -DAudioAttack=PlayAttack \
  -DAudioHurt=PlayHurt -DAudioDie=PlayDie -c engine/audio.cpp -o "$scratch/audio.o"
link=(g++ "$scratch"/*.o -o "$scratch/record_input")
# The functions used need nothing of the rest of the game: replace it by traps.
{ "${link[@]}" -Wl,--no-demangle 2>&1 || true; } | sed -n 's/.*undefined references\{0,1\} to `\([^'"'"']*\).*/\1/p' |
  sort -u | sed 's/.*/.globl &\n&: ud2/' > "$scratch/rest.s"
gcc -c "$scratch/rest.s" -o "$scratch/rest.o"
"${link[@]}" "$scratch/rest.o"
"$scratch/record_input" "$golden"
