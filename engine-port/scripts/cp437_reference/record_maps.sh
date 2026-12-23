#!/usr/bin/env bash
# Records what the C++ map loaders read, for crates/sim/tests/a3d_maps.rs.
#
# Usage: record_maps.sh RUNTIME_DIR [BUILD_DIR]
#   RUNTIME_DIR  see record.sh; with the maps in assets/a3d and numabe/assets/a3d
#   BUILD_DIR    keeps the compiled engines for the next time
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
golden=$here/../../crates/sim/tests/golden
if [ $# -gt 1 ]; then
  mkdir -p "$2"
  build=$(cd "$2" && pwd)
else
  build=$(mktemp -d)
  trap 'rm -rf -- "$build"' EXIT
fi
source "$here/engines.sh"
build_engine "$runtime" top "$build/top" "$here/record_maps.cpp"
build_engine "$runtime" numabe "$build/numabe" "$here/record_maps.cpp"

cd "$runtime"
# Only the numabe engine knows versions after 4.
new=(numabe/assets/a3d/frog_pieta_{1x1,4x4}.a3d)
old=()
for map in assets/a3d/*.a3d numabe/assets/a3d/*.a3d; do
  [[ " ${new[*]} " = *" $map "* ]] || old+=("$map")
done
mkdir -p "$golden"
{
  "$build/top/record" "${old[@]}"
  "$build/numabe/record" "${new[@]}"
} | tr -d '\r' | gzip -9n > "$golden/a3d_maps.txt.gz"
