#!/usr/bin/env bash
# Records the reference data in tests/golden/cp437_ui with the interface of the C++
# "Classic CP437" runtime (numabe/engine), the one that players install.
#
# Usage: record_ui.sh RUNTIME_DIR
#   RUNTIME_DIR  checkout as for record.sh. Files outside its sparse checkout are read
#                from the commit.
#
# Needs g++.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
port=$(cd "$here/../.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

commit=9d4048936edffb1facb9cdfb33e20f1e452f21ba
git -C "$runtime" archive "$commit" numabe/{engine,platform,server,shared} | tar -x -C "$scratch"
cd "$scratch/numabe"

# The widgets have no functions of their own. Cut them out of the function that draws
# the frame: cut NAME FIRST LAST [FILE], from the first line with FIRST to the next with
# LAST.
cut() {
  awk -v first="$2" -v last="$3" '
    !on && !done && index($0, first) { on = 1 }
    on { print }
    on && index($0, last) { on = 0; done = 1 }
    END { exit !done }' "${4-engine/game_render_bridge.cpp}" > "$scratch/$1.inc" ||
    { echo "record_ui.sh: $1 was not found" >&2; exit 1; }
}
cut status 'if (RendererGetTermPerformanceHudVisible())' '(uint32_t)(a3dGetTime() - status_bar_begin_us);'
cut name 'const char* nm = (draw_h == &player)' 'if (is_remote0) { if (label_drawn)'
cut damage 'uint64_t now = stamp;' 'int contact_items = 0;'
cut max_hp 'MP_MAX_HP =' 'MP_MAX_HP ='
cut bars 'HPBar bar;' 'BlitSprite(ptr, width, height, SpriteRegistry::character_button->atlas + 1'
cut ping 'char ping_text[16];' '// Player list overlay'
cut players '// Count connected players' 'if (ui.show_gamepad)'
cut frame 'bool auth_inventory_only = (server);' 'layout_reps[2], clip);'
cut focus 'if (input.pad_item)' 'ac = ptr + x1 + y * width; ac->fg = yellow; ac->gl = 179;'
cut list 'ClampAuthoritativeInventoryFocus(this);' '"OWNED ITEMS ARE AUTHORITATIVE"'
cut hint 'char auth_hint[80];' 'DrawMiniText(ptr, width, height, 1, 1, auth_hint'
cut layout 'void Inventory::UpdateLayout' 'layout_frame[3] =' engine/inventory.cpp
cut copy_map '// Copy the map to `copy`' 'return sprites;' "$here/record.cpp"

sources=(
  engine/{a3d_load_context,enemy_recolor_palette,enemygen,font1,rgba8,sprite,sprite_registry,terrain}.cpp
  engine/{glyph_compositor,glyph_coverage_lookup,glyph_manifest,glyph_plane,glyph_sidecar}.cpp
  engine/{material_glyph_plane,material_sidecar}.cpp
  engine/world_{core,editor_ops,instance,mesh,minimap_markers,query,s3,serialization_a3d,tick}.cpp
  engine/render/*.cpp
  engine/authoritative_{item_query_surface,world_item_pickup_strip}.cpp
)
flags=(-O2 -w -DGAME -DPURE_TERM -D_USE_MATH_DEFINES
  -I. -Iengine -Iengine/render -Iplatform -Iserver "-I$here" "-I$scratch")
for source in "${sources[@]}" "$here"/record_{hud,items,minimap,ui}.cpp; do
  printf '%s\0' "$source"
done | xargs -0 -P 4 -I{} sh -c \
  'g++ -std=gnu++17 "$@" -c "$0" -o "'"$scratch"'/$(basename "$0").o"' {} "${flags[@]}"
gcc "${flags[@]}" -c engine/tinfl.c -o "$scratch/tinfl.o"
gcc "${flags[@]}" -c engine/third_party/cjson/cJSON.c -o "$scratch/cJSON.o"
g++ "$scratch"/*.o -o "$scratch/record_ui"

mkdir -p "$port/tests/golden/cp437_ui"
"$scratch/record_ui" "$runtime/assets" "$scratch" "$port/../ORIGINALGAMEgame_map_y8.a3d"
for file in "$scratch"/*.cells; do
  gzip -9nc "$file" > "$port/tests/golden/cp437_ui/$(basename "$file").gz"
done
