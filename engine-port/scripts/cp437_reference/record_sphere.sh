#!/usr/bin/env bash
# Records the reference data in tests/golden/numabe_sphere with the server of numabe, which
# also moves characters on maps that cover a sphere.
#
# Usage: record_sphere.sh RUNTIME_DIR
#   RUNTIME_DIR  see record_step.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
port=$(cd "$here/../.." && pwd)
golden="$port/tests/golden/numabe_sphere"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

cd "$runtime/numabe"
sed -n '/^struct SvrCurvatureExtentScan/,/^void SvrSetWorldGeometryMode/p
        /^void SvrSetWorldGeometryMode/,/^}/{//!p}' server/server_tick.cpp > "$scratch/geometry_mode.inc"
echo '}' >> "$scratch/geometry_mode.inc"

flags=(-O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES -DNUMABE
  -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver -I"$scratch")
for source in server/mp_step.cpp server/mp_step_s3.cpp engine/terrain.cpp "$here/record_sphere.cpp"; do
  g++ -std=gnu++17 "${flags[@]}" -c "$source" -o "$scratch/$(basename "$source").o"
done
gcc "${flags[@]}" -c engine/tinfl.c -o "$scratch/tinfl.o"
g++ "$scratch"/*.o -o "$scratch/record_sphere"

"$scratch/record_sphere" "$port/../ORIGINALGAMEgame_map_y8.a3d" "$golden/moves.txt" | tr -d '\r' > "$scratch/trace.txt"
gzip -9nc "$scratch/trace.txt" > "$golden/trace.txt.gz"
