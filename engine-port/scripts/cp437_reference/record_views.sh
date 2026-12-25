#!/usr/bin/env bash
# Records the pictures in tests/golden/classic_views, for tests/classic_view.rs, and those in
# tests/golden/waterfalls, for tests/waterfalls.rs.
#
# Usage: record_views.sh RUNTIME_DIR [BUILD_DIR], see record_maps.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
golden=$(cd "$here/../../tests/golden" && pwd)
original=$(cd "$here/../../.." && pwd)/ORIGINALGAMEgame_map_y8.a3d
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
build=${2:-$scratch/build}
mkdir -p "$build"
build=$(cd "$build" && pwd)
source "$here/engines.sh"
build_engine "$runtime" top "$build" "$here/record_views.cpp"
gzip -dc "$golden/classic_views/sprites.a3d.gz" > "$scratch/sprites.a3d"
cd "$runtime"
record() {
  "$build/record" "$golden/$1/views.txt" "$2" "$scratch/$1" > "$scratch/log"
  gzip -9nc "$scratch/$1" > "$golden/$1/views.cells.gz"
}
record classic_views "$scratch/sprites.a3d"
record waterfalls "$original"
