#!/usr/bin/env bash
# Copies the meshes of the game into assets/meshes. The repository does not track them
# (*.akm is ignored); without them the game leaves out most buildings and rocks, and the
# tests that compare it with the C++ runtime check nothing.
#
# Usage: fetch_assets.sh [RUNTIME_DIR]
#   RUNTIME_DIR  checkout of https://github.com/rikiyanai/AsciickerY92-CP437-runtime.
#                Without it the files are downloaded.
#
# Files that already exist are kept.
set -euo pipefail

commit=9d4048936edffb1facb9cdfb33e20f1e452f21ba
target=$(cd "$(dirname "$0")/../assets/meshes" && pwd)

if [ $# -gt 0 ]; then
  source=$(cd "$1/assets/meshes" && pwd)
else
  scratch=$(mktemp -d)
  trap 'rm -rf -- "$scratch"' EXIT
  git clone --quiet --filter=blob:none --no-checkout \
    https://github.com/rikiyanai/AsciickerY92-CP437-runtime.git "$scratch"
  git -C "$scratch" sparse-checkout set --no-cone '/assets/meshes/*.akm' '/assets/meshes/fixtures/*.akm'
  git -C "$scratch" checkout --quiet "$commit"
  source="$scratch/assets/meshes"
fi

count=0
for file in "$source"/*.akm; do
  copy="$target/$(basename "$file")"
  # Some meshes are links to others. Git on Windows writes a link as a file with the name.
  if [ "$(head -c 3 -- "$file")" != ply ]; then
    file="$source/$(cat -- "$file")"
  fi
  if [ ! -e "$copy" ]; then
    cp -- "$file" "$copy"
    count=$((count + 1))
  fi
done
echo "$count meshes added to $target"
