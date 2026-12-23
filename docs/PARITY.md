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
| Spherical world | drawing, first person | open |
| Native map editor (`asciiid`) | | open |
| Player scripts (`ak.*`) | | open |

## Deliberate differences

- C++ gives every player one of four fixed skins, which cannot use gear, mounts or weapons. The port keeps that rule for these skins and adds the `adventurer` skin, which can, as the default.
- C++ bugs are fixed, not copied. NPCs, for example, walk straight to their target.
- The default map is the original map, which the C++ runtime no longer loads. Its old items are mapped to the current catalog.
- Code that cannot be reached in C++ is not ported.
