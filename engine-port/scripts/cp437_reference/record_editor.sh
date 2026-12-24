#!/usr/bin/env bash
# Records what the C++ map editor does with the scripts in crates/editor/tests/scripts and
# crates/editor-window/tests/scripts, for the tests there: the maps it saves and what it answers.
#
# Usage: record_editor.sh RUNTIME_DIR [BUILD_DIR]
#   RUNTIME_DIR  see record.sh; with editor/, assets/ and numabe/vendor/imgui
#   BUILD_DIR    keeps the compiled editor for the next time
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
crates=$here/../../crates
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
build=${2:-$scratch/build}
mkdir -p "$build"
build=$(cd "$build" && pwd)

cd "$runtime"
# The editor asks for an older version of the manifest of extended glyphs than the one in the
# repository, so that it can use none of them. RENDER turns the view by radians, but the renderer
# wants degrees.
manifest=$(sed -n 's/.*GLYPH_MANIFEST_SHA256 = "\(.*\)";/\1/p' engine/actor_visual_profile_table.generated.h)
sed -e "/kAsciiidExtendedGlyphManifestHash = /s/\"[0-9a-f]*\"/\"$manifest\"/" \
  -e "s/float sw_yaw = rot_yaw \* (M_PI \/ 180.0f);/float sw_yaw = rot_yaw;/" \
  editor/asciiid.cpp > "$build/asciiid.inc"
# The part of the big function for the mouse that calculates where a mesh or sprite goes.
sed -n '/^\t*\/\/ pretranslate and scale$/,/MatProduct(tm1, tm2, inst_tm);/p' \
  editor/asciiid.cpp > "$build/mesh_matrix.inc"
sed -n '/float pos\[3\] = { (float)hit\[0\], (float)hit\[1\], (float)hit\[2\] + sp->height };/,/URDO_Create(world, active_sprite/p' \
  editor/asciiid.cpp > "$build/sprite_place.inc"

# The light of RENDER is so bright that the shade of slopes does not fit into a byte.
sed 's/diffuse = df <= 0 ? 0 : (int)(df \* 0xFF);/diffuse = df <= 0 ? 0 : df >= 1 ? 0xFF : (int)(df * 0xFF);/' \
  engine/render/render_world_pass.cpp > "$build/render_world_pass.cpp"

# Without the last flags GCC takes sin and cos from one function that rounds differently.
flags=(-O2 -w -fpermissive -DEDITOR -D_USE_MATH_DEFINES -include "$here/editor_platform.h"
  -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver -Inumabe "-I$build" "-I$here"
  -fno-builtin-sin -fno-builtin-cos)
sources=(
  editor/urdo.cpp
  engine/{a3d_load_context,enemy_recolor_palette,enemygen,font1,physics,rgba8,sprite,sprite_registry,terrain}.cpp
  engine/{glyph_compositor,glyph_coverage_lookup,glyph_manifest,glyph_plane,glyph_sidecar}.cpp
  engine/{material_glyph_plane,material_sidecar,render_glyph_sidecar_noop,weather}.cpp
  engine/render/{render_core,render_debug_observation,render_hud_overlay}.cpp
  engine/render/{render_observation_builder,render_projection,render_resolve,render_scene}.cpp
  engine/render/{render_sprite_blit,render_stage_shadow}.cpp
  engine/world_{core,editor_ops,instance,mesh,minimap_markers,query,serialization_a3d,tick}.cpp
  engine/tinfl.c engine/third_party/cjson/cJSON.c
  numabe/vendor/imgui/imgui{,_draw,_widgets}.cpp
  "$build/render_world_pass.cpp" "$here/record_editor.cpp"
)
for source in "${sources[@]}"; do
  object=$build/$(basename "$source").o
  if [ "$source" -nt "$object" ] || [[ $source = */record_editor.cpp ]]; then
    printf '%s\0' "$source"
  fi
done | OUT="$build" xargs -0 -r -P 4 -I{} sh -c '
  case "$0" in
    *.c) gcc "$@" -c "$0" -o "$OUT/$(basename "$0").o" ;;
    *) g++ -std=gnu++17 "$@" -c "$0" -o "$OUT/$(basename "$0").o" ;;
  esac' {} "${flags[@]}"

# Everything else, such as OpenGL, is a function that does nothing and returns 0.
rm -f "$build"/{record_editor.exe,nothing.o}
nm --undefined-only "$build"/*.o | awk 'NF == 2 { print $2 }' | sort -u > "$build/wanted.txt"
nm --defined-only "$build"/*.o | awk 'NF == 3 { print $3 }' | sort -u > "$build/given.txt"
comm -23 "$build/wanted.txt" "$build/given.txt" |
  grep -E '^_glptr_|gl3|a3d|TexHeap|TexAlloc|ImGui_ImplOpenGL3|ImGuiTestEngine|Term|Game|Render|ProjectCoords|GamePad|Audio|DumpLeak' |
  grep -v '__imp_' |
  awk 'BEGIN { print ".text\nnothing: xorl %eax, %eax\nret" }
    /^_glptr_/ { print ".data\n.globl " $0 "\n" $0 ": .quad nothing\n.text"; next }
    { print ".globl " $0 "\n" $0 ": jmp nothing" }' > "$build/nothing.s"
gcc -c "$build/nothing.s" -o "$build/nothing.o"
g++ "$build"/*.o -o "$build/record_editor"

rm -rf -- "$build/out"
for tests in "$crates"/{editor,editor-window}/tests; do
  golden=$tests/golden
  mkdir -p "$golden"
  : > "$golden/maps.txt"
  for script in "$tests"/scripts/*.txt; do
    name=$(basename "$script" .txt)
    mkdir -p "$build/out/$name"
    out=$(cd "$build/out/$name" && (cygpath -am . 2>/dev/null || pwd))
    out=${out%/}
    "$build/record_editor" "$out" "$script" 2> /dev/null
    sed "s|$out|\$OUT|g; s|\./assets|\$ASSETS|g" "$out/out.txt" | tr -d '\r' | gzip -9n > "$golden/$name.txt.gz"
    cat "$out/maps.txt" >> "$golden/maps.txt"
  done
done
[ -s "$golden/maps.txt" ] || rm "$golden/maps.txt"
