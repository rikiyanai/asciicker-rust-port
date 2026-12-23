#!/usr/bin/env bash
# Records tests/golden/server/*.scene.gz with the authoritative server of the C++ CP437 runtime.
#
# Usage: record_server.sh RUNTIME_DIR [SCRATCH_DIR]
#   RUNTIME_DIR  as in record.sh; numabe/server is used, the version that players install
#   SCRATCH_DIR  keeps the object files for the next run
#
# server_tick.cpp is compiled up to its socket code, with four of its bugs fixed as in the port, so
# that everything that follows from them can be compared:
#   - hostile NPCs and the companion push in the direction they want to go instead of a rotated one
#   - blocks are placed in front of the player instead of 90 degrees beside
#   - an NPC that turned while standing begins to walk from there, not from where it looked before
#   - a companion that is brought back to its owner is not shown walking for a tick
# Works with MinGW and needs winsock.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1/numabe" && pwd)
golden=$(cd "$here/../.." && pwd)/crates/sim/tests/golden/server
if [ $# -gt 1 ]; then
  mkdir -p "$2"
  scratch=$(cd "$2" && pwd)
else
  scratch=$(mktemp -d)
  trap 'rm -rf -- "$scratch"' EXIT
fi

cd "$runtime"
sed -e '/^#include <poll.h>/,$d' -e 's|"../engine/|"engine/|' \
  -e 's|npc->intent_force\[0\] = \(.*dx \* inv\);|const float ahead[2] = { \1, AHEAD_Y }; RaptureNpcIntentFromWorld(ahead, npc->intent_force, \&npc->intent_dir);|' \
  -e 's|npc->intent_force\[1\] = .*dy \* inv;||' \
  -e 's|const float yaw_rad = ps->dir \* |const float yaw_rad = (ps->dir - 90.0f) * |' \
  -e 's|dist = 5.0f;|& npc->vel[0] = npc->vel[1] = npc->vel[2] = 0;|' \
  -e 's|npc->dir = npc->intent_dir;|& SetPhysicsDir(npc->physics, npc->dir);|' \
  server/server_tick.cpp |
  sed -e 's|\(best_\)dx \* inv, AHEAD_Y|best_dx * inv, best_dy * inv|' -e 's|dx \* inv, AHEAD_Y|dx * inv, dy * inv|' \
    > "$scratch/server_rules.inc"
[ "$(grep -c 'const float ahead\[2\]' "$scratch/server_rules.inc")" = 2 ]
[ "$(grep -c 'dist = 5.0f; npc->vel' "$scratch/server_rules.inc")" = 1 ]
[ "$(grep -c 'SetPhysicsDir(npc->physics, npc->dir)' "$scratch/server_rules.inc")" = 1 ]
[ "$(grep -c 'ps->dir - 90.0f' "$scratch/server_rules.inc")" = 1 ]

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
"$scratch/record_server" "$scratch"
mkdir -p "$golden"
for file in "$scratch"/*.scene; do
  gzip -9nc "$file" > "$golden/$(basename "$file").gz"
done
