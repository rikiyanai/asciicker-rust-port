# Compiles the renderer and the map code of a C++ engine. Sourced by the record scripts.
#
# build_engine RUNTIME ENGINE OUT RECORDER [EXTRA_SOURCE...]
#   ENGINE  "top" for engine/ or "numabe" for numabe/engine/, which players install
#   Links RECORDER with them to OUT/record. Objects in OUT are used again.
build_engine() (
  local root=$1 engine=$2 out=$3 recorder=$4
  shift 4
  local flags=(-O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES
    -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver)
  local sources=(
    engine/{a3d_load_context,enemy_recolor_palette,enemygen,font1,physics,rgba8,sprite,sprite_registry,terrain}.cpp
    engine/{glyph_compositor,glyph_coverage_lookup,glyph_manifest,glyph_plane,glyph_sidecar}.cpp
    engine/{material_glyph_plane,material_sidecar}.cpp
    engine/world_{core,editor_ops,instance,mesh,minimap_markers,query,serialization_a3d,tick}.cpp
    engine/render/{render_core,render_debug_observation,render_hud_overlay}.cpp
    engine/render/{render_observation_builder,render_projection,render_resolve,render_scene}.cpp
    engine/render/{render_sprite_blit,render_stage_shadow,render_world_pass}.cpp
  )
  if [ "$engine" = numabe ]; then
    root=$root/numabe
    flags+=(-DNUMABE -DASCIICKER_RENDERER_CLASSIC_CP437=1)
    sources+=(engine/{classic_train,world_s3}.cpp engine/render/{render_s3,render_s3_gpu_terrain}.cpp
      apps/classic-runtime/classic_product_adapter.cpp)
  else
    sources+=(engine/render_glyph_sidecar_noop.cpp)
  fi
  mkdir -p "$out"
  cd "$root"
  local source
  for source in "${sources[@]}" "$@" engine/tinfl.c engine/third_party/cjson/cJSON.c "$recorder"; do
    local object="$out/$(basename "$source").o"
    if [ "$source" = "$recorder" ] || [ ! -e "$object" ]; then
      printf '%s\0' "$source"
    fi
  done | OUT="$out" xargs -0 -r -P 4 -I{} sh -c '
    case "$0" in
      *.c) gcc "$@" -c "$0" -o "$OUT/$(basename "$0").o" ;;
      *) g++ -std=gnu++17 "$@" -c "$0" -o "$OUT/$(basename "$0").o" ;;
    esac' {} "${flags[@]}"
  g++ "$out"/*.o -o "$out/record"
)
