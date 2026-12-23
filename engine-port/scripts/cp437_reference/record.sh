#!/usr/bin/env bash
# Records the reference data in tests/golden (cp437_frames, cp437_movement and
# sprite_atlases.txt) with the C++ CP437 runtime.
#
# Usage: record.sh RUNTIME_DIR
#   RUNTIME_DIR  checkout of https://github.com/rikiyanai/AsciickerY92-CP437-runtime,
#                recorded so far from commit 9d4048936edffb1facb9cdfb33e20f1e452f21ba
#
# Needs g++ and all meshes of the map in assets/meshes. The order in which objects at the
# same distance are drawn, and with it a few cells, depends on the C library.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
port=$(cd "$here/../.." && pwd)
map="$port/../ORIGINALGAMEgame_map_y8.a3d"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

cd "$runtime"
sources=(
  engine/{a3d_load_context,enemy_recolor_palette,enemygen,font1,physics,rgba8,sprite,sprite_registry,terrain}.cpp
  engine/{glyph_compositor,glyph_coverage_lookup,glyph_manifest,glyph_plane,glyph_sidecar,render_glyph_sidecar_noop}.cpp
  engine/{material_glyph_plane,material_sidecar}.cpp
  engine/world_{core,editor_ops,instance,mesh,minimap_markers,query,serialization_a3d,tick}.cpp
  engine/render/{render_core,render_debug_observation,render_hud_overlay}.cpp
  engine/render/{render_observation_builder,render_projection,render_resolve,render_scene}.cpp
  engine/render/{render_sprite_blit,render_stage_shadow,render_world_pass}.cpp
)
flags=(-O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES
  -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver)
for source in "${sources[@]}" "$here/record.cpp"; do
  printf '%s\0' "$source"
done | xargs -0 -P 4 -I{} sh -c \
  'g++ -std=gnu++17 "$@" -c "$0" -o "'"$scratch"'/$(basename "$0").o"' {} "${flags[@]}"
gcc "${flags[@]}" -c engine/tinfl.c -o "$scratch/tinfl.o"
gcc "${flags[@]}" -c engine/third_party/cjson/cJSON.c -o "$scratch/cJSON.o"
g++ "$scratch"/*.o -o "$scratch/record"

"$scratch/record" "$map" "$port" "$scratch"
for file in "$scratch"/*.cells "$scratch/shadows.bin"; do
  gzip -9nc "$file" > "$port/tests/golden/cp437_frames/$(basename "$file").gz"
done
