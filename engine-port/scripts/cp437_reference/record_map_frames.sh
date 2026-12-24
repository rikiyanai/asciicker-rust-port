#!/usr/bin/env bash
# Records the frames in tests/golden/cp437_maps, listed in views.txt there, and says
# whether both C++ engines draw the same.
#
# Usage: record_map_frames.sh RUNTIME_DIR [BUILD_DIR], see record_maps.sh
#   With KEEP=FOLDER the frames of both engines stay there.
#   With ONLY=REGEX it records only the views whose line matches and leaves items.txt alone.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
golden=$here/../../tests/golden/cp437_maps
golden=$(cd "$golden" && pwd)
scratch=${KEEP:-$(mktemp -d)}
[ -n "${KEEP:-}" ] || trap 'rm -rf -- "$scratch"' EXIT
build=${2:-$scratch/build}
mkdir -p "$build" "$scratch"/{top,numabe}
build=$(cd "$build" && pwd)
source "$here/engines.sh"
cd "$runtime"
grep -v '^#' "$golden/views.txt" | grep -E "${ONLY:-.}" > "$scratch/views.txt"
gzip -dc "$golden/../trains.txt.gz" > "$scratch/trains.txt"
cells() { cmp -l "$1" "$2" | awk '{ cells[int(($1 - 1) / 3)] } END { print length(cells) }' || true; }
for engine in top numabe; do
  build_engine "$runtime" $engine "$build/frames_$engine" "$here/record_map_frames.cpp"
  "$build/frames_$engine/record" "$scratch/views.txt" "$scratch/trains.txt" "$scratch/$engine" | tr -d '\r' |
    grep -E '^(map|item) ' > "$scratch/$engine/items.txt"
done

# The port draws like the renderer of engine/. That of numabe/ is a later version.
cut -d' ' -f1 "$scratch/views.txt" | while read -r view; do ls "$scratch/top/$view".*; done |
while read -r file; do
  name=$(basename "$file")
  if [ ! -e "$scratch/numabe/$name" ]; then
    echo "$name: only one engine has it"
  elif cmp -s "$file" "$scratch/numabe/$name"; then
    echo "$name: both engines agree"
  else
    echo "$name: the engines differ in $(cells "$file" "$scratch/numabe/$name") cells"
  fi
  gzip -9nc "$file" > "$golden/$name.gz"
done
[ -n "${ONLY:-}" ] || cp "$scratch/top/items.txt" "$golden/items.txt"
