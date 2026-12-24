#!/bin/bash
# Builds the web game of the C++ CP437 runtime, page and compiled game, with Emscripten:
#   build_game.sh NUMABE_FOLDER_OF_THE_CPP_RUNTIME NEW_FOLDER
#   asciicker server --port 8137 --web NEW_FOLDER
# With --sources, --assets or --exports instead of the new folder it only lists them; check_game.sh
# uses that.
#
# The runtime has the sources but no script for this. The sources are those of its own list for the
# desktop game, without the window and the server in the program and with the files of web/. The
# options are those of build-web.sh in the project that the runtime was taken from, without the
# renderer that the Classic game does not have.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
runtime=$(cd "$1" && pwd)
cd "$runtime"

mapfile -t sources < <(
  {
    sed -n '/^SRCS :=/,/^\r*$/p' apps/game-classic/makefile_game_classic |
      grep -oE '[A-Za-z0-9_/.-]+\.(cpp|c)\b' |
      grep -vE '^platform/|^engine/game_app\.cpp|^server/(network\.cpp|authority/|connection/)'
    printf '%s\n' engine/server_authority.cpp engine/server_connection.cpp web/*.cpp
  } | sort -u)
if [ "$2" = --sources ]; then
  printf '%s\n' "${sources[@]}"
  exit
fi

# What the page calls.
exports=(malloc free main Load SetNetSeed SetRequestedA3dPath GetAppearanceContractJoinV2Json
  SetAppearanceContractRejectReason SetAppearanceContractServerHashes SetServerCurvatureFromJoin
  Render Size Keyb Mouse Touch Focus GamePad Join Packet SetRespawnItemRefreshBatchMode
  ClientObservationJsonV1 GameWorldReady GameAuthoritativeWorldReady
  GameAuthoritativeWorldReadyMissingMask MainMenuWebGameLoadingState MainMenuWebProgressState
  GetRenderStageCode GetCppAnsiFrameSnapshotJson Fl4684GetSceneFactEmissionCensusJson
  GetActorWearableProofProbeJson ResetRemoteVisibilityLatches Audio Sample XOgg
  SwitchToScriptProcessorMode GetAudioMode AudioRestoreForestAmbient AudioDebugPlayJump
  AudioDebugStateJson akAPI_Call)
if [ "$2" = --exports ]; then
  printf '%s\n' "${exports[@]}"
  exit
fi

# The files of scripts/web_preload_assets.py. That script itself stops, because the sounds are only in
# the folder above.
mapfile -d '' -t assets < <(python -B - <<'E2'
import sys
sys.path.insert(0, 'scripts')
from pathlib import Path
from a3d_mesh_refs import referenced_meshes
from web_preload_assets import FIXED_PRELOAD_FILES, PRELOAD_SCENE_FILES
assets = {path.as_posix() for path in FIXED_PRELOAD_FILES}
assets |= {path.as_posix() for path in Path('assets/sprites').glob('*.xp')}
assets |= {path.as_posix() for path in Path('assets/glyphs').rglob('*') if path.is_file()}
assets |= {f'assets/meshes/{mesh}' for scene in PRELOAD_SCENE_FILES for mesh in referenced_meshes(scene)}
assets |= {'assets/meshes/PicoCube.akm', 'assets/meshes/legacy_yy_block_mesh.akm'}
sounds = sorted(Path('../assets/samples').glob('*.ogg'))
missing = [path for path in sorted(assets) if not Path(path).is_file()]
if missing or not sounds:
    sys.exit(f'missing: {missing or "../assets/samples/*.ogg"}')
listed = sorted(assets) + [f'{path.as_posix()}@assets/samples/{path.name}' for path in sounds]
sys.stdout.buffer.write(''.join(path + '\0' for path in listed).encode())
E2
)
[ ${#assets[@]} -gt 0 ]
if [ "$2" = --assets ]; then
  printf '%s\n' "${assets[@]}"
  exit
fi
wanted=$(tr -d '[:space:]' < .emscripten-version)
found=$(emcc --version | grep -oE '[0-9]+\.[0-9]+\.[0-9]+' | head -1)
[ "$found" = "$wanted" ] || { echo "Emscripten $wanted is needed, this is $found" >&2; exit 1; }
mkdir -p "$2"
out=$(cd "$2" && pwd)

# In a file, because Windows does not allow command lines of this length.
preload=$out/preload.txt
printf -- '--preload-file\n"%s"\n' "${assets[@]}" > "$preload"

includes=(-I. -Iengine -Iengine/render -Iplatform -Iserver -Iweb)
# Some files ask for the old name of the macro before they include emscripten.h.
defines=(-DEMSCRIPTEN -DASCIICKER_RENDERER_CLASSIC_CP437=1)

emcc -O3 -flto -fno-exceptions -DWORKLET "${defines[@]}" "${includes[@]}" \
  engine/audio.cpp engine/stb_vorbis.cpp -o "$out/audio.js" \
  -s BINARYEN_ASYNC_COMPILATION=0 -s SINGLE_FILE=1 \
  --pre-js web/audio-pre.js --post-js web/audio-post.js \
  -s FILESYSTEM=1 -s NO_EXIT_RUNTIME=1 -s ALLOW_MEMORY_GROWTH=1 \
  -s EXPORTED_RUNTIME_METHODS=ccall,cwrap,HEAPU8,HEAP16 \
  -s EXPORTED_FUNCTIONS=_malloc,_free,_Init,_Proc,_Call,_XOgg,_AudioDebugStateJson

emcc -O2 -fno-exceptions "${defines[@]}" -DASCIICKER_DEBUG_SPRITE_SCALE "${includes[@]}" \
  "${sources[@]}" -o "$out/index.html" --shell-file web/game_web.html \
  -s ASSERTIONS=1 -s STACK_SIZE=8388608 -s ALLOW_MEMORY_GROWTH=1 -s NO_EXIT_RUNTIME=1 \
  -s MIN_WEBGL_VERSION=2 -s MAX_WEBGL_VERSION=2 -s GL_PREINITIALIZED_CONTEXT=1 -s MINIFY_HTML=0 \
  -s EXPORTED_FUNCTIONS="$(printf '_%s,' "${exports[@]}" | sed 's/,$//')" \
  -s EXPORTED_RUNTIME_METHODS=ccall,cwrap,HEAPU8,HEAP16 \
  -lidbfs.js "@$preload"
rm "$preload"
{ printf '<script>\n'; cat "$here/classic_picture.js"; printf '</script>\n'; } >> "$out/index.html"

mkdir -p "$out/fonts" "$out/assets/glyphs/atlases"
cp -r assets/fonts/. "$out/fonts"
cp assets/glyphs/atlases/material.additive.v1.* "$out/assets/glyphs/atlases/"
cp web/*.png web/favicon.ico web/site.webmanifest web/asciicker.js web/asciicker.json "$out/"
ls -l "$out"/index.* "$out/audio.js"
