#!/bin/bash
# Checks the list of sources of build_game.sh without Emscripten: compiles them with g++ and says
# which functions are missing. What it makes cannot run.
#   check_game.sh NUMABE_FOLDER_OF_THE_CPP_RUNTIME SCRATCH_FOLDER
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
mkdir -p "$2"
export out=$(cd "$2" && pwd)
mapfile -t sources < <("$here/build_game.sh" "$runtime" --sources)
"$here/build_game.sh" "$runtime" --assets > "$out/assets.txt"
cd "$runtime"
compile() {
  source=$1; shift
  object=$out/$(tr / _ <<< "$source").o
  [ "$object" -nt "$source" ] && return
  case $source in
    *.c) nice gcc "$@" -c "$source" -o "$object" ;;
    *) nice g++ -std=gnu++17 -fno-exceptions -fpermissive "$@" -c "$source" -o "$object" ;;
  esac 2> "$object.log" || echo "does not compile: $source"
}
export -f compile
# Addresses have 32 bits in the browser, which is why some casts only warn here.
printf '%s\0' "${sources[@]}" | xargs -0 -P "${JOBS:-2}" -I{} bash -c 'compile "$@"' _ {} \
  -O0 -w -D_USE_MATH_DEFINES -D__EMSCRIPTEN__=1 -DEMSCRIPTEN \
  -DASCIICKER_RENDERER_CLASSIC_CP437=1 -DASCIICKER_DEBUG_SPRITE_SCALE "-I$here/include" -include not_windows.h \
  -I. -Iengine -Iengine/render -Iplatform -Iserver -Iweb
compiled=$(ls "$out"/*.o | wc -l)
echo "$compiled of ${#sources[@]} sources compile"

# What only the browser has is no fault: WebGL and the functions of Emscripten itself.
g++ "$out"/*.o -o "$out/game.exe" 2> "$out/link.log" || true
missing=$(sed -n "s/.*undefined reference to [\`']\(.*\)'.*/missing: \1/p; s/.*multiple definition of [\`']\([^']*\)'.*/twice: \1/p" \
  "$out/link.log" | sort -u | grep -vE '^missing: (gl[A-Z]|emscripten_)' || true)
nm "$out"/*.o | awk '$2 == "T" { print $3 }' | sort -u > "$out/functions.txt"
unknown=$("$here/build_game.sh" "$runtime" --exports | sort | grep -vxE 'malloc|free' | comm -23 - "$out/functions.txt" |
  sed 's/^/not exported by the sources: /')
printf '%s' "$missing${missing:+$'\n'}$unknown${unknown:+$'\n'}"
[ "$compiled" = ${#sources[@]} ] && [ -z "$missing$unknown" ] && echo "all functions are there"
