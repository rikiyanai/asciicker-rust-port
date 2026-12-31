#!/usr/bin/env bash
# Builds the game for browsers into engine-port/.web, ready to be served as it is:
#   scripts/build-web.sh [MAP.a3d...]      without maps: all that are installed
# Try it: cargo run --release -- server --bind 127.0.0.1 --port 8765 --web .web
# web-tools.sh says what is needed, web/README.md how to host it.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/web-tools.sh

rm -rf .web
mkdir .web
build_wasm asciicker .web asciicker web
${ASCIICKER:-cargo run --release --} web-pack --web .web "$@"

cp web/index.html web/page.css web/page.js web/download.js web/address.js web/maps.js web/mouse.js web/motion.js web/rain.js .web/
cp web/asciicker-license.txt .web/ # Gumix's maps, models and sprites
node web/libraries.mjs .web/libraries.txt $target
cp assets/icons/app.png .web/icon.png
version=$(cat .web/* | sha256sum | cut -c1-12)
size=$(wc -c < .web/asciicker_bg.wasm | tr -d ' ')
pack_size=$(wc -c < .web/game.pack | tr -d ' ')
sed -i "s/__PACK_SIZE__/$pack_size/; s/__VERSION__/$version/g; s/__WASM_SIZE__/$size/" .web/index.html
sed -i -e '/__SKINS__/{r .web/skins.html' -e 'd}' .web/index.html
rm .web/skins.html
sed -i "s/\(from \"[^\"]*\.js\)\"/\1?v=$version\"/" .web/page.js
gzip -9 -k .web/asciicker_bg.wasm .web/asciicker.js
du -sh .web
