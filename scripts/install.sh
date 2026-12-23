#!/usr/bin/env bash
# Installs or updates Asciicker for the current user on Linux or macOS.
#
# Usage: install.sh [--build] [--with-numabe] [--no-launch]
#   --build         compile the source instead of downloading the latest release. This also
#                   happens when there is no release for this computer.
#   --with-numabe   add the Numabe town and its editor (1.7 GB, needs git and Python)
#   --no-launch     do not start the game afterwards
#
# The game goes to ~/.local/share/asciicker, the command `asciicker` to ~/.local/bin.
set -euo pipefail

build=0 numabe=0 launch=1
for option in "$@"; do
  case "$option" in
    --build) build=1 ;;
    --with-numabe) numabe=1 ;;
    --no-launch) launch=0 ;;
    *) echo "Unknown option $option" >&2; exit 2 ;;
  esac
done
[[ $EUID != 0 ]] || { echo 'Run this as the user who plays, not as root.' >&2; exit 1; }

repository=https://github.com/rikiyanai/asciicker-rust-port
runtime=https://github.com/rikiyanai/AsciickerY92-CP437-runtime.git
data="${XDG_DATA_HOME:-$HOME/.local/share}/asciicker"
game="$data/game"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$data" "$HOME/.local/bin"

checksum() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

download() {
  local system machine archive
  case "$(uname -s)" in Linux) system=linux ;; Darwin) system=macos ;; *) return 1 ;; esac
  case "$(uname -m)" in x86_64) machine=x86_64 ;; arm64 | aarch64) machine=aarch64 ;; *) return 1 ;; esac
  archive="asciicker-$system-$machine.tar.gz"
  for file in "$archive" "$archive.sha256"; do
    curl -fsSL "$repository/releases/latest/download/$file" -o "$scratch/$file" || return 1
  done
  if [[ $(checksum "$scratch/$archive") != "$(cut -d ' ' -f 1 "$scratch/$archive.sha256")" ]]; then
    echo "The download $archive is damaged." >&2
    exit 1
  fi
  mkdir -p "$scratch/game" "$game"
  tar -xzf "$scratch/$archive" -C "$scratch/game"
  rm -rf -- "$game"/{assets,data,asciicker,asciiid,xp_sprite_editor,source_layer_contract_viewer}
  mv -- "$scratch/game"/* "$game/"
}

compile() {
  local source
  for tool in git cargo; do
    command -v $tool >/dev/null || {
      echo "Compiling needs $tool. Rust with cargo comes from https://rustup.rs." >&2
      exit 1
    }
  done
  if [[ $(uname -s) == Linux ]]; then
    pkg-config --exists alsa libudev x11 wayland-client xkbcommon || {
      echo 'Compiling needs packages of the system. Debian and Ubuntu:' >&2
      echo '  sudo apt-get install g++ pkg-config libasound2-dev libudev-dev libx11-dev libwayland-dev libxkbcommon-dev' >&2
      exit 1
    }
  fi
  source=$(cd "$(dirname "${BASH_SOURCE[0]:-.}")/.." 2>/dev/null && pwd) || source=
  if [[ ! -f "$source/scripts/package.sh" ]]; then
    source="$data/source"
    if [[ -d "$source/.git" ]]; then
      git -C "$source" pull --ff-only
    else
      git clone --depth 1 "$repository.git" "$source"
    fi
  fi
  bash "$source/scripts/package.sh" "$game"
}

add_numabe() {
  local town="$game/runtime"
  if [[ -d "$town/.git" ]]; then
    git -C "$town" pull --ff-only
  else
    git clone --depth 1 --filter=blob:none --sparse "$runtime" "$town"
    git -C "$town" sparse-checkout set numabe tools
  fi
  python3 -m venv "$town/.venv"
  "$town/.venv/bin/python" -m pip install -q -r "$town/numabe/requirements-editor.txt"
}

if ((build)) || ! download; then
  echo 'Compiling the game. This takes several minutes.'
  compile
fi
if ((numabe)); then
  add_numabe
fi

# The game looks for its files beside the program, so a link would not do.
for program in asciicker asciiid; do
  # Older releases have no asciiid.
  [[ -f "$game/$program" ]] || continue
  printf '#!/bin/sh\nexec "%s/%s" "$@"\n' "$game" "$program" > "$HOME/.local/bin/$program"
  chmod +x "$HOME/.local/bin/$program"
done
"$HOME/.local/bin/asciicker" check

echo 'Installed. Run asciicker to play, or asciicker launcher for the menu.'
case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) echo "Add $HOME/.local/bin to your PATH, or run $HOME/.local/bin/asciicker." ;;
esac
if ((launch)); then
  "$HOME/.local/bin/asciicker"
fi
