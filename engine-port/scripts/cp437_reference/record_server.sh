#!/usr/bin/env bash
# Records what the authoritative server of the C++ CP437 runtime sends: on level ground for the
# crate asciicker-sim, on the map of the port for tests/server_on_map.rs. Needs all meshes of the map
# in assets/meshes of the runtime.
#
# Usage: record_server.sh RUNTIME_DIR [SCRATCH_DIR]
#   RUNTIME_DIR  as in record.sh; numabe/server is used, the version that players install
#   SCRATCH_DIR  keeps the object files for the next run
#
# server_tick.cpp is compiled up to its socket code, with five of its bugs fixed as in the port, so
# that everything that follows from them can be compared:
#   - hostile NPCs and the companion push in the direction they want to go instead of a rotated one
#   - blocks are placed in front of the player instead of 90 degrees beside
#   - an NPC that turned while standing begins to walk from there, not from where it looked before
#   - a companion that is brought back to its owner is not shown walking for a tick
#   - swords break the blocks in front of the player instead of those 90 degrees beside
# The mesh of the blocks is loaded for every scene, because each has its own world.
# Scenes say whether swords break blocks at all; in C++ ASCIICKER_DEBUG_BLOCK_BREAK does.
# Works with MinGW and needs winsock.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1/numabe" && pwd)
port=$(cd "$here/../.." && pwd)
if [ $# -gt 1 ]; then
  mkdir -p "$2"
  scratch=$(cd "$2" && pwd)
else
  scratch=$(mktemp -d)
  trap 'rm -rf -- "$scratch"' EXIT
fi

cd "$runtime"
sed -e '/^#include <poll.h>/,$d' -e 's|"../engine/|"engine/|' \
  -e 's|npc->intent_force\[0\] = \(.*\)dx \* inv;|PushAhead(\1dx, \1dy, inv, npc->intent_force);|' \
  -e 's|npc->intent_force\[1\] = .*dy \* inv;||' \
  -e 's|const float yaw_rad = ps->dir \* |const float yaw_rad = (ps->dir - 90.0f) * |' \
  -e 's|dist = 5.0f;|& npc->vel[0] = npc->vel[1] = npc->vel[2] = 0;|' \
  -e 's|npc->dir = npc->intent_dir;|& SetPhysicsDir(npc->physics, npc->dir);|' \
  -e '/^static bool SvrTryBreakPlacedBlocksFromSwing/,/^}/{s|= attacker_dir \*|= (attacker_dir - 90.0f) *|;s|if (!s_cached)|if (!scene_breaks_blocks)|}' \
  -e '/^static Mesh\* SvrPlacedBlockCubeMesh/,/^}/s|static bool tried = false;|& ForgetInOtherWorld(state, mesh, tried);|' \
  server/server_tick.cpp > "$scratch/server_rules.inc"
[ "$(grep -c 'PushAhead(.*dx, .*dy, inv, npc' "$scratch/server_rules.inc")" = 2 ]
[ "$(grep -c 'dist = 5.0f; npc->vel' "$scratch/server_rules.inc")" = 1 ]
[ "$(grep -c 'SetPhysicsDir(npc->physics, npc->dir)' "$scratch/server_rules.inc")" = 1 ]
[ "$(grep -c 'ps->dir - 90.0f' "$scratch/server_rules.inc")" = 1 ]
[ "$(grep -c '(attacker_dir - 90.0f)' "$scratch/server_rules.inc")" = 2 ]
[ "$(grep -c 'ForgetInOtherWorld(state, mesh, tried)' "$scratch/server_rules.inc")" = 1 ]
[ "$(grep -c 'if (!scene_breaks_blocks)' "$scratch/server_rules.inc")" = 1 ]

sources=(
  engine/{a3d_load_context,physics,rgba8,sprite,sprite_registry,terrain,enemy_recolor_palette,font1,physics_commands}.cpp
  engine/{glyph_compositor,glyph_coverage_lookup,glyph_manifest,glyph_plane,glyph_sidecar}.cpp
  engine/world_{core,editor_ops,instance,mesh,minimap_markers,query,s3,serialization_a3d,tick}.cpp
  server/{actor_visual_key_derivation,appearance_contract_state,multiplayer_session}.cpp
  server/{rate_limit_disconnect_witness,mp_step,mp_step_s3}.cpp
)
flags=(-O2 -w -DGAME -DPURE_TERM -DSERVER -D_USE_MATH_DEFINES -DWIN32_LEAN_AND_MEAN -DNOMINMAX
  -I. -Iengine -Iengine/render -Ieditor -Iplatform -Iserver "-I$scratch")
for source in "${sources[@]}"; do
  object="$scratch/$(basename "$source").o"
  [ "$object" -nt "$source" ] || printf '%s\0' "$source"
done | xargs -0 -r -P 4 -I{} sh -c \
  'g++ -std=gnu++17 "$@" -c "$0" -o "'"$scratch"'/$(basename "$0").o"' {} "${flags[@]}"
gcc "${flags[@]}" -c engine/tinfl.c -o "$scratch/tinfl.o"
gcc "${flags[@]}" -c engine/third_party/cjson/cJSON.c -o "$scratch/cJSON.o"
g++ -std=gnu++17 "${flags[@]}" "-I$here" -c "$here/record_server.cpp" -o "$scratch/record_server.o"
g++ "$scratch"/*.o -lws2_32 -o "$scratch/record_server"

rm -f "$scratch"/*.scene
"$scratch/record_server" "$scratch" "$port/../ORIGINALGAMEgame_map_y8.a3d"
for file in "$scratch"/*.scene; do
  name=$(basename "$file")
  case $name in
    map_*) golden=$port/tests/golden/cp437_server ;;
    *) golden=$port/crates/sim/tests/golden/server ;;
  esac
  mkdir -p "$golden"
  gzip -9nc "$file" > "$golden/$name.gz"
done
