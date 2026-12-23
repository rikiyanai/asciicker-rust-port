# Asciicker Rust Port

Rust/Bevy reimplementation of the original Asciicker engine, with active work focused on renderer parity, deterministic replay captures, and visual regression testing. PARKED. USED FOR RENDERING PERFORMANCE EXPERIMENTS ONLY. 

![Latest variant replay](docs/assets/latest-variant.gif)

## Current Snapshot


- The current renderer work includes 3 comparison modes: `original_only`, `combined`, and `harri_priority`.
- Deterministic stitched variant replays are used as the default visual regression workflow.

## Installing

Windows, in PowerShell (neither WSL nor an administrator is needed):

```powershell
irm https://raw.githubusercontent.com/rikiyanai/asciicker-rust-port/main/scripts/install-windows.ps1 | iex
```

Linux and macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/rikiyanai/asciicker-rust-port/main/scripts/install.sh | bash
```

The installers download the latest release. Without one for your computer they compile the
source, which needs git and [Rust](https://rustup.rs). From a checkout, run
`scripts/install.sh` or `scripts\install-windows.ps1`. Options:

| Linux, macOS | Windows | |
|---|---|---|
| `--build` | `-Build` | always compile |
| `--with-numabe` | `-WithNumabe` | add the Numabe town and its editor (1.7 GB) |
| `--no-launch` | `-NoLaunch` | do not start the game afterwards |

Run the installer again to update.

## Playing

```
asciicker                      main menu
asciicker play [MAP.a3d]       start at once
asciicker join HOST[:PORT]     play on a server
asciicker host                 play and let others join
asciicker server               only a server
asciicker launcher             choose from a text menu
asciicker numabe               walk through the Numabe town
asciicker editor               map editor of the town
asciicker check                check the installation
```

`asciicker --help` lists all options. With `--term` the game runs in the terminal instead of a
window. There, a terminal with the
[kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/), or any on
Windows, lets you hold several keys. Ctrl+C quits.

| Key | |
|---|---|
| F11 | full screen |
| Ctrl + and -, or + and - of the number pad | size of the characters |
| F10 | screenshot: `shot.xp` and `shot.json` beside `assets/` |

Characters are 12 pixels wide unless `ASCIICKER_CELL_PX` says otherwise (4 to 40). `legacy`
chooses the size that gives about 120x75 of them.

## Running from source

```bash
bash engine-port/scripts/fetch_assets.sh
cargo run --manifest-path engine-port/Cargo.toml --release -- play
```

One picture without a window, for tests and bug reports:

```bash
asciicker --observe-render OUT --view-tuple VIEW.json --renderer classic_cp437
```

`VIEW.json` holds `camera`, `light` and `water` as in the JSON of a screenshot, which can be
used directly. The renderer `classic_cp437` chooses characters as the C++ runtime does. `OUT` gets the picture as `.xp`, its cells as `.jsonl` and its view as `.json`.

## Testing

```bash
cargo test --manifest-path engine-port/Cargo.toml
```
