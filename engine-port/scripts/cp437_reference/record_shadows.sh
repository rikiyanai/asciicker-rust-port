#!/usr/bin/env bash
# Records the shadows that C++ computes for the whole town of Numabe, for tests/numabe_town.rs.
#
# Usage: record_shadows.sh RUNTIME_DIR SCRATCH_DIR
#   RUNTIME_DIR  as in record_maps.sh, with the town as in views.txt
#   SCRATCH_DIR  keeps the objects and what is done, so that another run goes on from there
#
# It takes about three hours of one processor. PARTS=N shares that among N processes (4), each with
# about 0.5 GB of memory, which run only when nothing else needs the processor. SECONDS_EACH=N stops
# them earlier; the shadows done by then are spread over the whole town, and nothing is written to
# tests/golden before all are done.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
mkdir -p "$2"
scratch=$(cd "$2" && pwd)
golden=$(cd "$here/../../tests/golden/cp437_maps" && pwd)
map=numabe/.run/fl4876_builds/live_numabe/output.a3d
parts=${PARTS:-4}
source "$here/engines.sh"

# Another number of parts would begin with other patches.
[ -e "$scratch/parts" ] || echo "$parts" > "$scratch/parts"
[ "$(cat "$scratch/parts")" = "$parts" ] || { echo "$scratch was begun with $(cat "$scratch/parts") parts" >&2; exit 1; }

build_engine "$runtime" top "$scratch/engine" "$here/record_map_frames.cpp"
cd "$runtime"
processes=()
for ((part = 0; part < parts; part++)); do
  nice -n 19 "$scratch/engine/record" shadows "$map" "$scratch/$part.shadows" "$part" "$parts" \
    "${SECONDS_EACH:-1000000}" > "$scratch/$part.log" 2>&1 &
  processes+=($!)
done
for process in "${processes[@]}"; do wait "$process"; done
grep -h '^part' "$scratch"/*.log
if grep -h '^part' "$scratch"/*.log | awk '$(NF-3) != $(NF-1) { exit 1 }'; then
  # Sorted, so that the file is small and always the same.
  cat "$scratch"/*.shadows | xxd -p -c 16 | LC_ALL=C sort | xxd -r -p | gzip -9n > "$golden/town_all.shadows.gz"
fi
