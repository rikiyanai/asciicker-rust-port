# Parity with the Classic CP437 Runtime

Goal: the port does everything the Classic runtime does ([AsciickerY92-CP437-runtime](https://github.com/rikiyanai/AsciickerY92-CP437-runtime), commit `9d404893`).
Status words: **done** (integrated and checked as stated), **in work**, **open**.

| Area | What it covers | Status |
|---|---|---|
| World rendering | terrain, meshes, water, reflections, shadows, map sprites | done: compared cell by cell with C++ (`tests/runtime_parity.rs`); only cells with ties in depth differ |
| Local movement (`Animate`) | walk, swim, jump, wolf, bee | done: compared step by step (`tests/runtime_movement.rs`); play in C++ uses the server movement below |
| Server movement | `MpStepOnce`, placed blocks as collision boxes, spherical variant | in work |
| Game rules | 30 Hz server tick, spawning, enemy AI, Gromit, melee, crossbow, death, respawn, items, equipment, mounts, chat | in work |
| Playable blocks | pick up, hold, preview, place, snap, stack, remove | in work |
| Multiplayer | C++ wire protocol, WebSocket server and client, single player as a local server | in work |
| Skins | Wallace, Gromit, Grandma, Dracula, Witch, adventurer; rapture | in work |
| Maps | A3D v0-v6 reader and writer, map choice, start positions, markers, signs, trains | in work |
| Stony Brook campus | `sbu_work`, `sbu_work2`, `work` | in work |
| Numabe town and HTML map editor | fetched data, launcher, round trip of edits | in work |
| Extended glyphs | material and sprite glyph profiles, atlas | in work |
| HUD | status, ping, bars, labels, minimap, inventory, pickup strip | in work |
| Menus, settings, talk box, on-screen keyboard, gamepad mapping | | open: starts after the UI foundation |
| Input | keyboard, mouse, touch, gamepad | in work |
| Audio, weather | | in work |
| Window, fonts, zoom, command line, installers | | in work |
| Terminal client | Windows, Linux, macOS | in work |
| Source contract viewers | layer contract viewer, UV/body inspector | in work |
| Browser client | | open |
| Spherical world | drawing, first person | done: compared cell by cell with the CPU renderer of `numabe/engine`, corrected as `scripts/cp437_reference/record_sphere_frames.sh` says (`tests/sphere_parity.rs`); not compared: terrain drawn by the graphics card |
| Native map editor (`asciiid`) | | open |
| Player scripts (`ak.*`) | | open |

## Deliberate differences

- C++ gives every player one of four fixed skins, which cannot use gear, mounts or weapons. The port keeps that rule for these skins and adds the `adventurer` skin, which can, as the default.
- C++ bugs are fixed, not copied. NPCs, for example, walk straight to their target.
- Cells with meshes, mirrored meshes and shores look as in `engine/`: mixed colors and halves of cells. `numabe/engine`, which players install, paints them like terrain, with the glyph of the material of the mesh (200 as a rule, blank in most shades). That is a mistake of a refactoring, asciicker-Y9-2 `9caa8993b` (2026-09-24): until then the terrain was painted if a cell was not mixed (`if (use_auto_mat) … else`). Since then the `else` belongs to a new `if (product_automap)` inside of that branch, which was false for the Classic game, so the terrain is painted over the mixed cell. The check after it compared with this version, and `8b8e8ca96` made the result the rule (`ClassicResolveAutomapCell`).
- Animated sprites of the map, such as campfires, move as in `engine/`. In `numabe/engine` they stand still: it draws the frame that the world gives, and nothing there advances it.
- The default map is the original map, which the C++ runtime no longer loads. Its old items are mapped to the current catalog.
- Code that cannot be reached in C++ is not ported.
