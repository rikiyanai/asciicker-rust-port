#!/usr/bin/env bash
# Records the shadows that C++ computes for the ground of every map of the runtime but the town of
# Numabe (see record_shadows.sh), for tests/map_shadows.rs.
#
# Usage: record_map_shadows.sh RUNTIME_DIR SCRATCH_DIR [MAP...]
#   RUNTIME_DIR  as in record_maps.sh
#   SCRATCH_DIR  keeps the objects and what is done, so that another run goes on from there
#   MAP          only these, like numabe/assets/a3d/work.a3d
#
# The items of two maps are too old for C++, which refuses their worlds. They are recorded without
# items, as NAME.without_items.gz.
#
# SECONDS_EACH=N stops each process that long after it has loaded its map. Only maps with the
# shadows of all patches are written to tests/golden.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
mkdir -p "$2/shadows"
scratch=$(cd "$2" && pwd)
golden=$here/../../tests/golden/cp437_shadows
mkdir -p "$golden"
golden=$(cd "$golden" && pwd)
shift 2
source "$here/engines.sh"

build_engine "$runtime" top "$scratch/engine" "$here/record_map_frames.cpp"
cd "$runtime"
# Git on Windows writes links as small files.
[ $# -gt 0 ] || set -- $(find assets/a3d numabe/assets/a3d -maxdepth 1 -name '*.a3d' -size +1k | LC_ALL=C sort)

# The place of a map in the golden files: top/NAME or numabe/NAME.
name_of() {
  local engine=top
  [[ $1 != numabe/* ]] || engine=numabe
  echo "$engine/$(basename "$1" .a3d)"
}

without_items=(assets/a3d/game_map_y8_original_game_map.a3d numabe/assets/a3d/game_map_y7.a3d)
is_without_items() { [[ " ${without_items[*]} " = *" $1 "* ]]; }

for map in "$@"; do
  mode=shadows
  ! is_without_items "$map" || mode=shadows_without_items
  parts=1
  [ "$(stat -c %s "$map")" -lt 3000000 ] || parts=4
  for ((part = 0; part < parts; part++)); do
    printf '%s\0' "$map" "$scratch/shadows/$(name_of "$map" | tr / _).$part" "$part" "$parts" "$mode"
  done
done | RECORD="$scratch/engine/record" xargs -0 -r -P 4 -n 5 sh -c '
  nice -n 19 "$RECORD" "$5" "$1" "$2.shadows" "$3" "$4" "${SECONDS_EACH:-1000000}" 2> "$2.log" > /dev/null ||
    { echo "$1 failed:"; tail -n 2 "$2.log"; }' record

for map in "$@"; do
  name=$(name_of "$map")
  files=$scratch/shadows/${name/\//_}
  # "part 0 of 1: 9 patches in 1 s, 9 of 9 done"
  grep -h '^part' "$files".*.log | awk -v map="$map" '
    { done += $(NF-3); all += $(NF-1); seconds += $8 }
    END { print map ": " done + 0 " of " all + 0 " patches, " seconds + 0 " s"; exit !all || done != all }' || continue
  mkdir -p "$golden/$(dirname "$name")"
  ! is_without_items "$map" || name+=.without_items
  # Sorted, so that the file is small and always the same.
  cat "$files".*.shadows | xxd -p -c 16 | LC_ALL=C sort | xxd -r -p | gzip -9n > "$golden/$name.gz"
done
