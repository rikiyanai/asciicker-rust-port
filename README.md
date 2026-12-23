# Asciicker Rust Port

Rust/Bevy reimplementation of the original Asciicker engine, with active work focused on renderer parity, deterministic replay captures, and visual regression testing. PARKED. USED FOR RENDERING PERFORMANCE EXPERIMENTS ONLY. 

![Latest variant replay](docs/assets/latest-variant.gif)

## Current Snapshot


- The current renderer work includes 3 comparison modes: `original_only`, `combined`, and `harri_priority`.
- Deterministic stitched variant replays are used as the default visual regression workflow.

## Running

```bash
cargo run --manifest-path engine-port/Cargo.toml --release
```

## Testing

```bash
cargo test --manifest-path engine-port/Cargo.toml
```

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
