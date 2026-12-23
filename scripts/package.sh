#!/usr/bin/env bash
# Builds the game and puts everything that a player needs into a folder.
#
# Usage: package.sh DIR      DIR is created, its programs and assets are replaced.
#
# Needs Rust (https://rustup.rs) and git, on Linux also the packages of ALSA, udev, X11,
# Wayland and xkbcommon with headers.
set -euo pipefail

mkdir -p "$1"
out=$(cd "$1" && pwd)
repository=$(cd "$(dirname "$0")/.." && pwd)
cd "$repository/engine-port"

bash scripts/fetch_assets.sh
# The programs that the menu starts lie beside the game.
programs=(asciicker source_layer_contract_viewer asset_generator)
cargo build --release --locked --workspace --target-dir target "${programs[@]/#/--bin=}"

suffix=
[[ -f target/release/asciicker.exe ]] && suffix=.exe
rm -rf -- "$out/assets" "$out/data"
cp -R assets "$out/assets"
cp "$repository/ORIGINALGAMEgame_map_y8.a3d" "$out/assets/original_game_map_y8.a3d"
cp -R crates/viewer/data "$out/data"
cp -R crates/assetgen/templates "$out/data/templates"
for program in "${programs[@]/%/$suffix}"; do
    # A program that runs can not be overwritten but moved away.
    [[ ! -f "$out/$program" ]] || mv -f -- "$out/$program" "$out/$program.old"
    cp "target/release/$program" "$out/$program"
done
"$out/asciicker$suffix" check
