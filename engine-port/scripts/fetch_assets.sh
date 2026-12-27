#!/usr/bin/env bash
# Copies the meshes and maps of the C++ runtime into assets/meshes and assets/a3d. The
# repository does not track them (*.akm and *.a3d are ignored); without them the game leaves
# out most buildings and rocks and offers only its own map, and the tests that compare it
# with the C++ runtime check nothing. The sprites that no map and no character uses, among them
# those of the first versions of Asciicker, go to assets/more_sprites: the map editor offers them.
#
# Usage: fetch_assets.sh [RUNTIME_DIR]
#   RUNTIME_DIR  checkout of https://github.com/rikiyanai/AsciickerY92-CP437-runtime.
#                Without it the files are downloaded (about 150 MB).
#
# Files that already exist are kept. fetch_numabe.sh gets the map of Numabe.
set -euo pipefail

commit=9d4048936edffb1facb9cdfb33e20f1e452f21ba
assets=$(cd "$(dirname "$0")/../assets" && pwd)

if [ $# -gt 0 ]; then
  source=$(cd "$1" && pwd)
else
  scratch=$(mktemp -d)
  trap 'rm -rf -- "$scratch"' EXIT
  git clone --quiet --filter=blob:none --no-checkout \
    https://github.com/rikiyanai/AsciickerY92-CP437-runtime.git "$scratch"
  # Without a slash in front: Git Bash would turn '/numabe/...' into a path of Windows.
  git -C "$scratch" sparse-checkout set --no-cone \
    'assets/meshes/*.akm' 'assets/meshes/fixtures/*.akm' \
    'numabe/assets/meshes/fl4131_*.akm' 'numabe/assets/meshes/pieta*.akm' \
    'numabe/assets/meshes/osm-tree-pole.akm' \
    'assets/sprites/*.xp' 'numabe/assets/sprites/*.xp' \
    'assets/a3d/*.a3d' 'numabe/assets/a3d/*.a3d' 'numabe/assets/a3d/*.glyph_profile.json'
  git -C "$scratch" checkout --quiet "$commit"
  source=$scratch
fi

count=0
# add FILE FOLDER
add() {
  local copy
  copy="$2/$(basename "$1")"
  if [ ! -e "$copy" ]; then
    cp -- "$1" "$copy"
    count=$((count + 1))
  fi
}

mkdir -p "$assets/a3d/numabe" "$assets/more_sprites"
for file in "$source"/assets/meshes/*.akm "$source"/assets/meshes/fixtures/*.akm \
  "$source"/numabe/assets/meshes/{fl4131_*,pieta*,osm-tree-pole}.akm; do
  if [ ! -e "$file" ]; then
    echo "$file is missing" >&2
    exit 1
  fi
  # Some meshes are links to those in fixtures. Git on Windows writes a link as a file with the name.
  if [ "$(head -c 3 -- "$file")" = ply ]; then
    add "$file" "$assets/meshes"
  fi
done
for file in "$source"/assets/a3d/*.a3d; do
  add "$file" "$assets/a3d"
done
# The other engine has maps of the same name.
for file in "$source"/numabe/assets/a3d/*.a3d "$source"/numabe/assets/a3d/*.glyph_profile.json; do
  add "$file" "$assets/a3d/numabe"
done
for file in "$source"/assets/sprites/*.xp "$source"/numabe/assets/sprites/*.xp; do
  if [ ! -e "$assets/sprites/$(basename "$file")" ]; then
    add "$file" "$assets/more_sprites"
  fi
done
echo "$count meshes, maps and sprites added to $assets"
