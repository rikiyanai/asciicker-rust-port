#!/usr/bin/env bash
# Records tests/golden/trains.txt.gz, the places of the trains of the town of Numabe.
#
# Usage: record_trains.sh RUNTIME_DIR [BUILD_DIR], see record_maps.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
golden=$(cd "$here/../../tests/golden" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
build=${2:-$scratch/build}
mkdir -p "$build"
build=$(cd "$build" && pwd)
source "$here/engines.sh"
cd "$runtime"
build_engine "$runtime" numabe "$build/trains" "$here/record_trains.cpp"
"$build/trains/record" numabe/.run/fl4876_builds/live_numabe | tr -d '\r' | grep '^#\|^place ' |
  sed 's/^place //' | gzip -9n > "$golden/trains.txt.gz"
