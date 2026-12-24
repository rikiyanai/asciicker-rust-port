#!/usr/bin/env bash
# Records tests/golden/cp437_script/values.txt: what C++ answers to scripts. After that,
# record_script.mjs records what the scripts beside it do.
#
# Usage: record_script.sh RUNTIME_DIR    (see record.sh)
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
golden=$(cd "$here/../.." && pwd)/tests/golden/cp437_script
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

cd "$runtime"
flags=(-std=gnu++20 -O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES
  -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver)
for source in "$here/record_script.cpp" engine/game_api.cpp engine/scripting/*.cpp server/mp_move.cpp; do
  g++ "${flags[@]}" -c "$source" -o "$scratch/$(basename "$source").o"
done
link=(g++ "$scratch"/*.o -o "$scratch/record_script")
# The functions used need nothing of the rest of the game: replace it by traps.
{ "${link[@]}" -Wl,--no-demangle 2>&1 || true; } | sed -n 's/.*undefined references\{0,1\} to `\([^'"'"']*\).*/\1/p' |
  sort -u | sed 's/.*/.globl &\n&: ud2/' > "$scratch/rest.s"
gcc -c "$scratch/rest.s" -o "$scratch/rest.o"
"${link[@]}" "$scratch/rest.o"
"$scratch/record_script" | tr -d '\r' > "$golden/values.txt"
