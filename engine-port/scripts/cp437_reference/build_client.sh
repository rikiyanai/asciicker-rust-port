#!/usr/bin/env bash
# Builds the game of the C++ CP437 runtime as a client without a window (windows/client.cpp).
#
# Usage: build_client.sh RUNTIME_DIR SCRATCH_DIR [numabe|root]
#   Makes SCRATCH_DIR/<product>/client.exe beside the server of build_server.sh, whose assets it
#   shares; build that first.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
product=${3:-numabe}
runtime=$(cd "$1" && pwd)
out=$(cd "$2/$product" && pwd)/client
mkdir -p "$out"
term=$runtime/makefile_game_term
server=$runtime/numabe/makefile_server
[ "$product" = root ] || runtime=$runtime/$product
cd "$runtime"

# The list of the terminal client is that of the root runtime. What only numabe has is in the list of
# its server. Without V8 there are no scripts, and nobody listens.
mapfile -t sources < <(sed -n '/^SRCS :=/,/^\t*$/p' "$term" "$server" | grep -oE '[A-Za-z0-9_/.-]+\.(cpp|c)\b' |
  sort -u | grep -vE '^engine/(audio|stb_vorbis|game_app|game_api)\.cpp|^platform/backend/' |
  grep -vE '^server/(game_svr|server_tick|authority/|connection/|appearance_contract_state|multiplayer_session|actor_visual_key)' |
  while read -r file; do [ ! -f "$file" ] || echo "$file"; done)

sed -e '/^int main(/,$d' -e '/^#include <\(libplatform\/libplatform\|v8\)\.h>/d' engine/game_app.cpp > "$out/game_app_part.inc"

flags=(-O2 -w -DGAME -DPURE_TERM -DASCIICKER_RENDERER_CLASSIC_CP437=1 -DNDEBUG -D_USE_MATH_DEFINES
  -DWIN32_LEAN_AND_MEAN -DNOMINMAX "-I$here/windows/include" -include shim.h "-I$out"
  -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver)
export out shim=$here/windows/include/shim.h
compile() {
  source=$1; shift
  object=$out/$(tr / _ <<< "$source").o
  [ "$object" -nt "$source" ] && [ "$object" -nt "$shim" ] && return
  case $source in
    *.c) gcc "$@" -c "$source" -o "$object" ;;
    *) g++ -std=gnu++20 "$@" -c "$source" -o "$object" ;;
  esac
}
export -f compile
printf '%s\0' "${sources[@]}" "$here"/windows/{client,silence}.cpp |
  xargs -0 -P 4 -I{} bash -c 'compile "$@"' _ {} "${flags[@]}"
g++ "$out"/*.o -Wl,--stack,67108864 -lws2_32 -o "$out/../client.exe"
