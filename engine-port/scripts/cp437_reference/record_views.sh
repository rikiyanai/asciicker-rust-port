#!/usr/bin/env bash
# Records the pictures in tests/golden/classic_views, for tests/classic_view.rs.
#
# Usage: record_views.sh RUNTIME_DIR [BUILD_DIR], see record_maps.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
golden=$(cd "$here/../../tests/golden/classic_views" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
build=${2:-$scratch/build}
mkdir -p "$build"
build=$(cd "$build" && pwd)
source "$here/engines.sh"
build_engine "$runtime" top "$build" "$here/record_views.cpp"
gzip -dc "$golden/sprites.a3d.gz" > "$scratch/sprites.a3d"
cd "$runtime"
"$build/record" "$golden/views.txt" "$scratch/sprites.a3d" "$scratch/views.cells" > "$scratch/log"
gzip -9nc "$scratch/views.cells" > "$golden/views.cells.gz"
