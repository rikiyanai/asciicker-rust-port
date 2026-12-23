#!/usr/bin/env bash
# Records the reference data in tests/golden/numabe_sphere_frames with the renderer in numabe.
#
# Usage: record_sphere_frames.sh RUNTIME_DIR [BUILD_DIR]
#   RUNTIME_DIR  see record.sh; with the meshes and numabe/assets/a3d
#   BUILD_DIR    keeps the compiled engine for the next time
#
# Without a graphics card the engine draws the terrain with the processor. sphere_terrain.sh
# corrects that, and blended_cells.sh lets the cells of meshes look as in the flat world of
# engine/. Everything else is compiled as it is.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
port=$(cd "$here/../.." && pwd)
golden="$port/tests/golden/numabe_sphere_frames"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
build=${2:-$scratch/build}
mkdir -p "$build" "$scratch/cells"
build=$(cd "$build" && pwd)

if [ ! -e "$build/render_s3.cpp.o" ]; then
  bash "$here/sphere_terrain.sh" "$runtime/numabe/engine/render" "$scratch"
  bash "$here/blended_cells.sh" "$runtime" "$scratch"
  (
    cd "$runtime/numabe"
    for file in classic_product_adapter.cpp render_world_pass.cpp render_s3.cpp; do
      g++ -std=gnu++17 -O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES -DNUMABE \
        -DASCIICKER_RENDERER_CLASSIC_CP437=1 \
        -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver \
        -c "$scratch/$file" -o "$build/$file.o"
    done
  )
fi
source "$here/engines.sh"
build_engine "$runtime" numabe "$build" "$here/record_sphere_frames.cpp" \
  engine/render/minimap_renderer.cpp

cd "$runtime"
"$build/record" "$golden/views.txt" "$golden/actors.txt" "$scratch/cells" >&2
for file in "$scratch"/cells/*.cells; do
  gzip -9nc "$file" > "$golden/$(basename "$file").gz"
done
