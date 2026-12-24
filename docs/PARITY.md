# Parity with the Classic CP437 Runtime

Goal: the port does everything the Classic runtime does ([AsciickerY92-CP437-runtime](https://github.com/rikiyanai/AsciickerY92-CP437-runtime), commit `9d404893`).
**Done** means: integrated, and checked as stated.

| Area | What it covers | Status |
|---|---|---|
| World rendering | terrain, meshes, water, reflections, shadows, map sprites | done: compared cell by cell with `engine/` of C++ (`tests/runtime_parity.rs`); only cells with ties in depth differ. `numabe/engine` paints cells with meshes and shores differently, by mistake: see below |
| Speed | 60 frames per second at every size of the grid, on an AMD Ryzen 9 7940HS | done: at the largest grid, 480x270 with combined glyphs, 95 % of the frames are computed within 9.7 ms on the original map, 8.2 ms on the campus and 13.8 ms in Numabe (medians 8.5, 7.0 and 12.1 ms), with HUD, minimap and the local server. In the real window Numabe runs at 90 to 99 frames per second at that size, the original map at the limit of the monitor. On spheres only the renderer was measured: 95 % within 10.1 ms. `tests/render_frames.rs` guards that the picture stays the same; measure with `benches/game_bench.rs` and `benches/render_bench.rs` |
| Server movement | `MpStepOnce`, placed blocks as collision boxes, spherical variant | done: with the faults of C++ switched on 3077 of 3078 recorded steps are equal. Without them 15 differ on purpose, and 223 in which C++ holds somebody are compared by place only (`tests/server_movement.rs`) |
| Game rules | 30 Hz server tick, spawning, enemy AI, Gromit, melee, crossbow, death, respawn, items, equipment, mounts, chat | done: recorded scenes and duels of the C++ server are replayed byte for byte (`crates/sim`) |
| Playable blocks | pick up, hold, preview, place, snap, stack, stand on, remove, break | done: with the game rules, whose recorded scenes have blocks. Breaking is off as in C++ and has no recorded scene |
| Multiplayer | C++ wire protocol, WebSocket server and client, single player as a local server | done: tried live between C++ and Rust in both directions, on level ground, and with a C++ player who walks and fights on the original map (`engine-port/tests/cpp_client_on_map.rs`). The native C++ client does not reconnect by itself; its player starts it again, which is tried. The web page of the C++ game was tried in Chrome with the server of the port, but with a stand-in for its compiled game, which the public repository does not contain (`engine-port/scripts/cp437_reference/web`): it joins, and shows the reasons for a full server and for other content. When the server ends (code 1001) it connects again by itself, once, after 5 seconds; if the server is not back by then, or was killed, the player has to press PLAY. Not tried: the compiled C++ web game itself, so neither its picture nor its handling of the messages. `build_game.sh` in that folder is to build it and needs Emscripten 6.0.5, with which it was not run yet; `check_game.sh` shows with g++ that its list of sources is complete |
| Skins | Wallace, Gromit, Grandma, Dracula, Witch, adventurer; rapture | done: tables and 21 frames compared (`tests/looks_parity.rs`) |
| Maps | A3D v0-v6 reader and writer, map choice, start positions, markers, signs, trains | done: compared (`tests/map_parity.rs`, `crates/sim/tests/a3d_maps.rs`) |
| Stony Brook campus | `sbu_work`, `sbu_work2`, `work` | done: all three compared cell by cell (`tests/map_parity.rs`) |
| Numabe town and HTML map editor | fetched data, launcher, round trip of edits | done: five views with trains and their shadows compared, shadows of the rest of the town are not; edits on the page and with its command line tool tried on a copy |
| Extended glyphs | material and sprite glyph profiles, atlas | done: compared on every map that has them. The atlas is not checked in the window |
| HUD | status, ping, bars, labels, minimap, inventory, pickup strip | done: compared at four sizes (`tests/ui_*_parity.rs`) |
| Menus, settings, talk box, on-screen keyboard, gamepad mapping | | done: compared, with random input (`tests/menu_parity.rs`) |
| Input | keyboard, mouse, touch, gamepad | done: forces and mappings compared. Not tried with a real gamepad or touch screen |
| Audio, weather | | done: triggers and snow compared. Nobody has listened yet |
| Window, fonts, zoom, command line, installers | | done: zoom and full screen tried in the real window on Windows. The installers fetch a release and can only be tried after the next one |
| Terminal client | Windows, Linux, macOS | bytes compared (`tests/terminal_output.rs`); tried on Windows only |
| Source contract viewers | layer contract viewer, UV/body inspector | done: 952 recorded sessions (`crates/viewer`) |
| XP sprite editor | the Tk editor `xp_tool.py` | done: 8560 scripted steps on 214 sheets (`crates/xpedit`) |
| Spherical world | drawing, first person | done: compared cell by cell with the CPU renderer of `numabe/engine`, corrected as `scripts/cp437_reference/record_sphere_frames.sh` says (`tests/sphere_parity.rs`); not compared: terrain drawn by the graphics card |
| Player scripts (`ak.*`) | | done: 53 recorded steps are equal; scripts typed by others never run |
| Native map editor (`asciiid`) | terrain, materials, meshes, sprites, items, undo, scripts, the game in a panel | done: 14 scripts of commands give the same answers and maps as in C++ (`engine-port/crates/editor/tests/commands.rs`). Its window was looked at on Windows. The game in its panel has no sound |
| Asset generator | console wizard of `scripts/pipeline` | done: 27 recorded runs are equal (`crates/assetgen`). Its Blender steps are not tried with a real Blender |
| Browser client | page, WebGL2, WebSocket, single player in the page, `ClassicLoadMap` and its companions for the HTML map editor | done: single player, multiplayer, reconnecting, chat and scripts tried in Chrome on Windows. The answers for the editor are equal to those of C++, its pictures differ by the cells described below; its page starts, picks and turns with this renderer, saving was not tried with it. Touch and gamepad only simulated; not tried: a phone, other browsers |

## Deliberate differences

- Steps (item 422) and pillars (423) are additions. C++ only has the flat and the tall block (420, 421). Everybody feels exactly the boxes that are drawn. Two bits of the item flags that C++ does not use tell which way steps rise. A C++ player on a server of the port does not see steps and pillars, but cannot walk through them either; the real C++ client was tried with them and plays on (`crates/sim/tests/cpp_client.rs`).
- Blocks are only picked up when the player asks for them (`1` to `9`, or a click). C++ takes blocks that lie on the map by itself as well.
- With "BREAK BLOCKS" in the menu, `--break-blocks` or `ASCIICKER_DEBUG_BLOCK_BREAK=1` a sword breaks the block ahead with the third hit. C++ takes 0 degrees for east there and would break the block to the right of the player.
- On a sphere blocks are solid. In C++ everybody walks through them there.
- Nobody is thrown into the air by a step onto a block, a mesh or a bump of the ground. C++ makes speed of the step up (up to 20 raw heights per frame, a jump has 10), and lets characters climb up the side of a stack through the tops that are covered by the next block. The recordings have that in 15 steps (`tests/server_movement.rs`, `DEVIATIONS`). Whoever runs up something steep still slides on into the air as in C++, on some rocks more than 200 raw heights.
- Who pushes for three steps without moving gets away. In C++ the box around a triangle of a mesh, a rounding error on a slope, or a tiny speed upwards can hold somebody for ever, for example at [126.6, 103.3, 160.7] on the original map (16 of 60 recorded walks there ended so) and beside the street lamps of the campus. Of 1597 walks around meshes of three maps 3 end stuck instead of 370 (`tests/walks_on_maps.rs`), all in gaps that are narrower than a body.
- Nobody stays below the ground. In C++ whoever stands on a cliff of the terrain can sink into it, for example at [-141.9, 528.2, 415.6] on the original map, falls into the water under the mountain and often finds no way out; and on the edge of a plateau of the campus, at [1600, 846], one can wade waist-deep through level ground. In the port they are lifted onto the ground, unless something down there can carry them, such as the floor of a cave.
- `Surroundings::has_faults_of_cpp` switches these faults on, only for comparisons with recordings.
- NPCs go around blocks that are in their way to a goal behind them. In C++ they push against them for ever. Enemies see up to 52 raw heights up or down instead of 12 if they or the player stand on a block, so that they follow over steps.
- C++ gives every player one of four fixed skins, which cannot use gear, mounts or weapons. The port keeps that rule for these skins and adds the `adventurer` skin, which can, as the default.
- C++ bugs are fixed, not copied. NPCs, for example, walk straight to their target. This makes enemies more dangerous than in C++, where they miss a standing player from some directions.
- Cells with meshes, mirrored meshes and shores look as in `engine/`: mixed colors and halves of cells. `numabe/engine`, which players install, paints them like terrain, with the glyph of the material of the mesh (200 as a rule, blank in most shades). That is a mistake of a refactoring, asciicker-Y9-2 `9caa8993b` (2026-09-24): until then the terrain was painted if a cell was not mixed (`if (use_auto_mat) … else`). Since then the `else` belongs to a new `if (product_automap)` inside of that branch, which was false for the Classic game, so the terrain is painted over the mixed cell. The check after it compared with this version, and `8b8e8ca96` made the result the rule (`ClassicResolveAutomapCell`).
- Animated sprites of the map, such as campfires, move as in `engine/`. In `numabe/engine` they stand still: it draws the frame that the world gives, and nothing there advances it.
- `R` attacks, not `Enter`, which only menus and the talk box use.
- The automatic attack swings only at somebody whom the swing would hit. In C++ it swings at nobody, too, which delays the next swing.
- The default map is the original map, which the C++ runtime no longer loads. Its old items are mapped to the current catalog. Players start on the ground, not 40960 above it.
- A native C++ client that joins our server on the original map or on `fresh_map` needs `ASCIICKER_SPAWN_Z=0`: it forgets the start of the map while it loads, and from its own at height 40960 it refuses to be placed near the origin. For `fresh_map` this is concluded from the source, not tried.
- A C++ client does not see all items of a map with more than about 30: while it loads the map, it keeps only 32 messages and forgets the rest, and items are sent once, on joining. The C++ server sends them the same way.
- A C++ client crashes if the server ends the connection while the client sends: it frees the connection and goes on using it. This happens to one that starts slowly, too, if the server allows less silence than it needs for its sprites. The server of the port allows 60 seconds.
- Code that cannot be reached in C++ is not ported.

## The same in both, though it may surprise

- Trains are only drawn: players neither collide with them nor ride on them.
- Numabe starts with a house between the camera and the player. `Q` and `E` turn the camera.
- The HTML map editor deletes and restores, but does not move or add objects.
- The own figure is shown a little behind the server, up to 3 units after a push, and has caught up with most of that after a quarter of a second. A swing at an enemy that looks near enough can miss then. The automatic attack goes by the positions of the server.
