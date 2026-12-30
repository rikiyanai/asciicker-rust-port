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
source, which needs git, [Rust](https://rustup.rs) and a C compiler. From a checkout, run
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
asciiid [MAP.a3d]              map editor
```

`asciicker --help` lists all options. With `--term` the game runs in the terminal instead of a
window. There, a terminal with the
[kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/), or any on
Windows, lets you hold several keys. Ctrl+C quits.

| Key | |
|---|---|
| W A S D, Space | walk, jump |
| J | put skis on or take them off |
| Q, E | turn the camera |
| R | attack; with a weapon in hand this also happens by itself |
| F11 | full screen |
| Ctrl + and -, or + and - of the number pad | size of the characters |
| F10 | screenshot: `shot.xp` and `shot.json` beside `assets/` |

[All controls](docs/CONTROL_REFERENCE.md). What is compared with the C++ runtime, and what is not, is in
[docs/PARITY.md](docs/PARITY.md).

Characters are 12 pixels wide unless `ASCIICKER_CELL_PX` says otherwise (4 to 40). `legacy`
chooses the size that gives about 120x75 of them.

`asciiid` edits every map of the game and can run the game in a panel. Scripts control it with
`--batch`, `--mcp` or `--cdp PORT`; `asciiid --help` lists the commands.

## Scripts

Text in the talk box (Tab) that starts with `\` is not said but runs as JavaScript:

```js
\akPrint(ak.getName(), ak.getWater())
\ak.requestMove([0, 1, 1])                             // walk forward whatever the keys say
\ak.requestMove([0, 0, 0])                             // back to the keys
\this.p = []; ak.onFrame(() => { ak.getPos(this.p); if (this.p[0] > 50) ak.requestMove([0, 0, 0]) })
\ak.onSay(text => { if (text == 'jump') { ak.requestJump(); return false } })
\ak.onFrame(null)                                      // no longer called
```

| | |
|---|---|
| `ak.getPos(array)` | puts x, y, z into the array; 16 units of z are as high as one of x is wide |
| `ak.getDir()`, `ak.getYaw()` | where the player and the view point, in degrees |
| `ak.getName()` | name of the player |
| `ak.getMount()` | 0 none, 1 wolf, 2 bee |
| `ak.getAction()` | 1 during an attack, else 0 |
| `ak.isGrounded()` | whether the player stands on something |
| `ak.getWater()` | height of the water, as z |
| `ak.getLight(array)` | direction of the light in three numbers, then its ambience |
| `ak.getMoveIntent(array)` | the last `requestMove` |
| `ak.requestMove([right, forward, share])` | is added to the keys until the next call; `share` 1 takes the keys away, 0 leaves them |
| `ak.requestJump()` | jump |
| `ak.requestSay(text)` | say something |
| `ak.onSay(function)` | is called with each text you enter; `false` keeps it from being said |
| `ak.onFrame(function)` | is called for every picture |
| `akPrint(values...)` | shows a line at the lower left and in the log |

The functions with an array take a second argument, the place in the array to start at.
Variables are gone after the line; what you store in `this` stays until you quit. Errors are
shown like printed lines. A script that takes too long is stopped, and scripts reach neither
files nor the network. What other players say is never run.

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

## Asset generator

Turns a picture, a sheet of sprites or a Blender scene into a sprite sheet of the game (`.xp`). It asks for everything in
the console and writes into the folder `staging`. The game starts it under TOOLS. Ported from `scripts/pipeline` of the C++
version. Scenes need an installed [Blender](https://www.blender.org) (or `BLENDER_BIN`). Run it in `engine-port`:

```bash
cargo run --release -p asciicker-assetgen
```

A template (`crates/assetgen/templates/*.json`) names the layout of a common sheet. `ASSET_PIPELINE_ENABLE_AUTO_DOWNSCALE=1`
reduces a larger picture to its size. The generator starts Blender by itself; the picture then shows 2.8 units around the origin
of the scene, as in the C++ version. A figure that stands on the ground is cut off there, and the generator says so. With the
option `--fit` it shows the whole object in all frames and at all angles, wherever it stands:

```bash
cargo run --release -p asciicker-assetgen -- --fit
```

A Blender that already shows the scene and has the MCP add-on renders instead. It fits the picture to the object as it is at
that moment, with `--fit` to all frames.

`cargo test -p asciicker-assetgen` compares whole sheets with those of the Python pipeline;
`crates/assetgen/scripts/record_reference.py` records them again.

## Sprite editor

`xp_sprite_editor [FILE.xp]` edits the sheets in `assets/sprites` cell by cell. The game starts it from its main menu. It is a
port of the Python program `xp_tool.py` and needs no Bevy:

```bash
cargo run --release -p asciicker-xpedit -- assets/sprites/player-0000.xp
```

- A double click on the sheet opens a frame in the cell window, with paint (P), half block, dropper (D), select (S), eraser (E)
  and replace. The buttons there go through angles and frames.
- Ctrl+S saves, Ctrl+Z and Ctrl+Shift+Z undo and redo, Ctrl+C and Ctrl+V copy and paste cells, Ctrl+R rotates a selection.
- The layers that hold the metadata of a reviewed sheet are locked until "Unlock metadata".
- Import PNG makes a sheet of an image. It is not saved until you save it.
- Other programs can ask for state, frames and reload with one JSON object on 127.0.0.1:9877.

`cargo test -p asciicker-xpedit` repeats recorded edits of the Python program on every sheet and compares the cells and
pictures. `crates/xpedit/scripts` records them again.

## Sprite viewers

Two read-only terminal programs in `engine-port/crates/viewer` (no Bevy, quick to build), ported from the Python tools of
[AsciickerY92-normalized-xp-sprite-inspector](https://github.com/rikiyanai/AsciickerY92-normalized-xp-sprite-inspector).
They need a terminal with 24-bit colour, best 180 columns or wider. Run them in `engine-port`:

```bash
# Every layer of the 115 reviewed sheets with the evidence and the reviewed role of each cell
cargo run -p asciicker-viewer --bin source_layer_contract_viewer
cargo run -p asciicker-viewer --bin source_layer_contract_viewer -- player-1100 --compact
cargo run -p asciicker-viewer --bin source_layer_contract_viewer -- --source-key attack-1001-L3 --once

# Body regions of player-1100 with their coordinates in the sheet
cargo run -p asciicker-viewer --bin xp_uv_body_viewer
# Raw layers of all sheets; exact cells of one frame as JSON
cargo run -p asciicker-viewer --bin xp_uv_body_viewer -- --browse
cargo run -p asciicker-viewer --bin xp_uv_body_viewer -- --sprite player-1100.xp --layer 2 --frame 1 --angle 3
```

`--once` prints one screen and ends. The keys are listed on the screens, all options under `--help`. `q` quits.

- `{` and `}` also reach the 8 sheets made for this project (Wallace, Gromit, Grandma, Dracula, Witch). They are marked
  `CUSTOM XP`: their contract gives one role to a whole layer, nobody reviewed their cells one by one.
- Any other `.xp` file opens by its path, without a contract. Nothing has to be built again.
- `--sm DIR` reads changed contract files directly (the folder `docs/research/ascii/semantic_maps` of the inspector),
  `--custom FILE` a changed `custom_source_contract.json`.
- `--anchor-review FILE` opens another map of body regions.

The packed data in `crates/viewer/data` comes from this converter. It checks the hash of every sheet and layer and
compares every cell. Clone the inspector with `git -c core.autocrlf=false clone`: changed line ends break its hashes.

```bash
cargo run --release -p asciicker-viewer --bin convert_viewer_data -- INSPECTOR_FOLDER custom_source_contract.json
```

`cargo test -p asciicker-viewer` replays recorded sessions of the Python programs and compares every screen.
`crates/viewer/scripts/record_reference.py` records them again.
