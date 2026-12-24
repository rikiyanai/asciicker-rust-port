#!/bin/bash
# The page of the C++ web game for a trial against a server of the port, without its compiled game:
#   page.sh NUMABE_FOLDER_OF_THE_CPP_RUNTIME NEW_FOLDER
#   asciicker server --port 8137 --web NEW_FOLDER
# Then open http://127.0.0.1:8137/?server=127.0.0.1:8137&player=Ann and press PLAY.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$2/fonts"
cp "$here"/../../../assets/fonts/cp437_*.png "$2/fonts/"
cp "$here/game_standin.js" "$2/"
# One font of the page comes from another server.
sed -e 's#{{{ SCRIPT }}}#<script src="game_standin.js"></script>#' \
  -e 's#https://intdev-global[^"'"'"')]*#missing.woff#' "$1/web/game_web.html" > "$2/index.html"
# In the comments at the top the place is only described.
test "$(grep -c '^ *<script src="game_standin.js"></script>$' "$2/index.html")" = 1
