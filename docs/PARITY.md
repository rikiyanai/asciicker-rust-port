# Parity with the Classic CP437 Runtime

Goal: the port does everything the Classic runtime does ([AsciickerY92-CP437-runtime](https://github.com/rikiyanai/AsciickerY92-CP437-runtime), commit `9d404893`).
Status words: **done** (integrated and checked as stated), **in work**, **open**.

| Area | What it covers | Status |
|---|---|---|
| World rendering | terrain, meshes, water, reflections, shadows, map sprites | done: compared cell by cell with `engine/` of C++ (`tests/runtime_parity.rs`); only cells with ties in depth differ. `numabe/engine` finishes cells with meshes, water and shores differently: being examined |
| Server movement | `MpStepOnce`, placed blocks as collision boxes, spherical variant | done: every recorded step is equal (`tests/server_movement.rs`) |
| Game rules | 30 Hz server tick, spawning, enemy AI, Gromit, melee, crossbow, death, respawn, items, equipment, mounts, chat | done: recorded scenes and duels of the C++ server are replayed byte for byte (`crates/sim`) |
| Playable blocks | pick up, hold, preview, place, snap, stack, remove | done: with the game rules |
| Multiplayer | C++ wire protocol, WebSocket server and client, single player as a local server | done: tried live between C++ and Rust in both directions, on level ground. Open: combat and reconnecting with the C++ client, a real map |
| Skins | Wallace, Gromit, Grandma, Dracula, Witch, adventurer; rapture | done: tables and 21 frames compared (`tests/looks_parity.rs`) |
| Maps | A3D v0-v6 reader and writer, map choice, start positions, markers, signs, trains | done: compared (`tests/map_parity.rs`, `crates/sim/tests/a3d_maps.rs`) |
| Stony Brook campus | `sbu_work`, `sbu_work2`, `work` | `sbu_work2` and `work` compared cell by cell; `sbu_work` not compared yet |
| Numabe town and HTML map editor | fetched data, launcher, round trip of edits | in work: runs; frames and saving from the page not checked yet |
| Extended glyphs | material and sprite glyph profiles, atlas | in work |
| HUD | status, ping, bars, labels, minimap, inventory, pickup strip | done: compared at four sizes (`tests/ui_*_parity.rs`) |
| Menus, settings, talk box, on-screen keyboard, gamepad mapping | | done: compared, with random input (`tests/menu_parity.rs`) |
| Input | keyboard, mouse, touch, gamepad | done: forces and mappings compared. Not tried with a real gamepad or touch screen |
| Audio, weather | | done: triggers and snow compared. Nobody has listened yet |
| Window, fonts, zoom, command line, installers | | in work: zoom, full screen and the installers are not tried by hand |
| Terminal client | Windows, Linux, macOS | bytes compared (`tests/terminal_output.rs`); tried on Windows only |
| Source contract viewers | layer contract viewer, UV/body inspector | done: 952 recorded sessions (`crates/viewer`) |
| XP sprite editor | the Tk editor `xp_tool.py` | done: 8560 scripted steps on 214 sheets (`crates/xpedit`) |
| Spherical world | drawing, first person | in work: compared, to be merged |
| Player scripts (`ak.*`) | | done: 53 recorded steps are equal; scripts typed by others never run |
| Native map editor (`asciiid`) | | in work |
| Asset generator | console wizard of `scripts/pipeline` | in work |
| Browser client | | in work |

## Deliberate differences

- C++ gives every player one of four fixed skins, which cannot use gear, mounts or weapons. The port keeps that rule for these skins and adds the `adventurer` skin, which can, as the default.
- C++ bugs are fixed, not copied. NPCs, for example, walk straight to their target. This makes enemies more dangerous than in C++, where they miss a standing player from some directions.
- `R` attacks, not `Enter`, which only menus and the talk box use.
- The automatic attack swings only at somebody whom the swing would hit. In C++ it swings at nobody, too, which delays the next swing.
- The default map is the original map, which the C++ runtime no longer loads. Its old items are mapped to the current catalog. Players start on the ground, not 40960 above it.
- Code that cannot be reached in C++ is not ported.

## The same in both, though it may surprise

- Trains are only drawn: players neither collide with them nor ride on them.
- Numabe starts with a house between the camera and the player. `Q` and `E` turn the camera.
- The HTML map editor deletes and restores, but does not move or add objects.
- The own figure is shown a little behind the server, up to 3 units after a push, and has caught up with most of that after a quarter of a second. A swing at an enemy that looks near enough can miss then. The automatic attack goes by the positions of the server.
