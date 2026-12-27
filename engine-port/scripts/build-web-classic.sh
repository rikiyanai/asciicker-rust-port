#!/usr/bin/env bash
# Builds the renderer for the map editor of Numabe into engine-port/.web-classic. The files have
# the names and functions of the C++ ones, so the folder can take the place of numabe/.web-classic.
# web-tools.sh says what is needed.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/web-tools.sh

rm -rf .web-classic
mkdir .web-classic
build_wasm classic_view .web-classic index no-modules --features classic-view
mv .web-classic/index_bg.wasm .web-classic/index.wasm
{
  echo "(() => {"
  cat .web-classic/index.js web/classic/runtime.js
  echo "})();"
} > .web-classic/joined.js
mv .web-classic/joined.js .web-classic/index.js
${ASCIICKER:-cargo run --release --} editor-pack --web .web-classic
cp web/asciicker-license.txt .web-classic/ # Gumix's sprites
node web/libraries.mjs .web-classic/libraries.txt $target --features classic-view
du -sh .web-classic
