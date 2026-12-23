#!/usr/bin/env bash
# Builds the authoritative server of the C++ CP437 runtime as a Windows program, unchanged except for
# the POSIX calls (windows_server/).
#
# Usage: build_server.sh RUNTIME_DIR SCRATCH_DIR [numabe|root]
#   Makes SCRATCH_DIR/<product>/server.exe with the assets it reads beside it.
#   Run it there: ./server.exe MAP.a3d --port N --max-players N < pipe
#   It listens on 127.0.0.1 and stops when its standard input is closed.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
product=${3:-numabe}
runtime=$(cd "$1" && pwd)
mkdir -p "$2/$product/o"
out=$(cd "$2/$product" && pwd)
[ "$product" = root ] || runtime=$runtime/$product
cd "$runtime"

# The root runtime has lost its makefile; numabe's list fits, less the files that only it has.
makefile=makefile_server
[ -f "$makefile" ] || makefile=numabe/$makefile
mapfile -t sources < <(sed -n '/^SRCS :=/,/^\t*$/p' "$makefile" | grep -oE '[A-Za-z0-9_/.-]+\.(cpp|c)\b' |
  grep -vE 'engine/(audio|stb_vorbis)\.cpp' | while read -r file; do [ ! -f "$file" ] || echo "$file"; done)
flags=(-O2 -w -DSERVER -DASCIICKER_RENDERER_CLASSIC_CP437=1 -D_USE_MATH_DEFINES -DWIN32_LEAN_AND_MEAN -DNOMINMAX
  "-I$here/windows_server/include" -include shim.h
  -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver)
export out
compile() {
  source=$1; shift
  object=$out/o/$(tr / _ <<< "$source").o
  [ "$object" -nt "$source" ] && [ "$object" -nt "$shim" ] && return
  case $source in
    *.c) gcc "$@" -c "$source" -o "$object" ;;
    *) g++ -std=gnu++20 "$@" -c "$source" -o "$object" ;;
  esac
}
export -f compile
export shim=$here/windows_server/include/shim.h
printf '%s\0' "${sources[@]}" "$here/windows_server/platform.cpp" |
  xargs -0 -P 4 -I{} bash -c 'compile "$@"' _ {} "${flags[@]}"
g++ "$out"/o/*.o -Wl,--stack,16777216 -lws2_32 -o "$out/server.exe"
mkdir -p "$out/assets/a3d"
cp -ru assets/sprites assets/meshes "$out/assets/"
# The maps of numabe have more in them, and the other server reads them, too.
maps=$runtime/assets/a3d
[ "$product" = numabe ] || maps=$runtime/numabe/assets/a3d
cp -u "$maps/game_map_y8.a3d" "$out/assets/a3d/town.a3d"
# No map has blocks to pick up. This one gets them (420) in place of its helmets (410).
LC_ALL=C sed 's/\xfe\xff\xff\xff\x9a\x01\x00\x00/\xfe\xff\xff\xff\xa4\x01\x00\x00/g' \
  "$maps/sandbox_20x20.a3d" > "$out/assets/a3d/blocks.a3d"
