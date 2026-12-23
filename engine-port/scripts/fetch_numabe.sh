#!/usr/bin/env bash
# Copies the town of Numabe (the map with its meshes, signs and trains, about 330 MB) into
# assets/a3d/numabe_town, together with the notices about its sources. The repository does
# not track it.
#
# Usage: fetch_numabe.sh [--editor] [RUNTIME_DIR]
#   --editor     also the map editor, for numabe_editor.py (about 600 MB more)
#   RUNTIME_DIR  checkout of https://github.com/rikiyanai/AsciickerY92-CP437-runtime.
#                Without it the files are downloaded.
#
# Files that already exist are kept, so that edits of the map are not lost.
set -euo pipefail

commit=9d4048936edffb1facb9cdfb33e20f1e452f21ba
assets=$(cd "$(dirname "$0")/../assets" && pwd)
build=numabe/.run/fl4876_builds/live_numabe
# The town folder looks like the folder numabe of the runtime to the editor.
editor=(
  .web-classic addons/io_asciicker assets/fonts assets/source_bundles docs/agent/cli-anything
  scripts/__init__.py scripts/pipeline
  artifacts/experiments/{fl4876_manual_world,fl4810_aoi_street_network_boxing_20260915,fl4813_capture_review_20260915}
)
files=("$build/output."{a3d,trains.json,sprites} "$build/meshes" numabe/assets/meshes/tokyu docs/ATTRIBUTION.md)
with_editor=
if [ "${1:-}" = --editor ]; then
  with_editor=1
  files+=("$build" "${editor[@]/#/numabe/}")
  shift
fi

if [ $# -gt 0 ]; then
  source=$(cd "$1" && pwd)
else
  scratch=$(mktemp -d)
  trap 'rm -rf -- "$scratch"' EXIT
  git clone --quiet --filter=blob:none --no-checkout \
    https://github.com/rikiyanai/AsciickerY92-CP437-runtime.git "$scratch"
  git -C "$scratch" sparse-checkout set --no-cone "${files[@]/#//}"
  git -C "$scratch" checkout --quiet "$commit"
  source=$scratch
fi

town=$assets/a3d/numabe_town
mkdir -p "$town" "$assets/meshes"
# copy FROM TO NAME...
copy() {
  local from=$1 to=$2
  shift 2
  tar -C "$from" -cf - "$@" | tar -C "$to" -xf - --skip-old-files
}
copy "$source/$build" "$town" output.a3d output.trains.json output.sprites meshes
copy "$source/numabe/assets/meshes" "$assets/meshes" tokyu
if [ -n "$with_editor" ]; then
  copy "$source/$build" "$town" --exclude='*.pre_edit_*' .
  copy "$source/numabe" "$town" "${editor[@]}"
fi
cp "$source/docs/ATTRIBUTION.md" "$town/ATTRIBUTION.md"
cat > "$town/NOTICE.txt" <<'NOTICE'
The town of Numabe is made from:
- OpenStreetMap, (c) OpenStreetMap contributors, Open Database License 1.0,
  https://www.openstreetmap.org/copyright
- Street-level images by the contributors of Mapillary, CC BY-SA 4.0,
  https://creativecommons.org/licenses/by-sa/4.0/
- Aerial images of the Geospatial Information Authority of Japan (GSI),
  https://maps.gsi.go.jp/development/ichiran.html
- Project PLATEAU and surveys of the Tokyo Metropolitan Government,
  https://www.mlit.go.jp/plateau/
The timetable of the trains is made up. If you pass the map on, pass on these notices, and
share changes to the data under the same licenses. ATTRIBUTION.md has the details.
NOTICE
cat "$town/NOTICE.txt"
echo "The town is in $town. Play it with --map a3d/numabe_town/output.a3d"
