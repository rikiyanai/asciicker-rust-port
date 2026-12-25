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
| Multiplayer | C++ wire protocol, WebSocket server and client, single player as a local server | done: tried live between C++ and Rust in both directions, on level ground, and with a C++ player who walks and fights on the original map (`engine-port/tests/cpp_client_on_map.rs`). The native C++ client does not reconnect by itself; its player starts it again, which is tried. The web page of the C++ game was tried in Chrome with the server of the port, with its real game, compiled from the public sources (`engine-port/scripts/cp437_reference/web/build_game.sh`): its players and those of the port see each other on the map of Numabe, are hit by enemies, die and come back. `classic_picture.js` there stands in for a function that its page asks for the picture and that no public source file has. The page joins, and shows the reasons for a full server and for other content. When the server ends (code 1001) it connects again by itself, once, after 5 seconds; if the server is not back by then, or was killed, the player has to press PLAY. If its first attempt fails, a second one on the same page ends in "authoritative bootstrap timeout", a fault of that page; after reloading it joins |
| Skins | Wallace, Gromit, Grandma, Dracula, Witch, adventurer; rapture | done: 204 of the 205 looks of C++ and 21 frames are equal (`tests/looks_parity.rs`); the other one is the death of Wallace, see below. Gear and mounts for other skins than the adventurer go beyond C++; nobody has signed off their pictures yet |
| Maps | A3D v0-v6 reader and writer, map choice, start positions, markers, signs, trains | done: compared (`tests/map_parity.rs`, `crates/sim/tests/a3d_maps.rs`) |
| Stony Brook campus | `sbu_work`, `sbu_work2`, `work` | done: all three compared cell by cell (`tests/map_parity.rs`) |
| Numabe town and HTML map editor | fetched data, launcher, round trip of edits | done: five views with trains and their shadows compared, shadows of the rest of the town are not; edits on the page and with its command line tool tried on a copy |
| Extended glyphs | material and sprite glyph profiles, atlas | done: compared on every map that has them. In the window every cell of these four maps shows the glyph of the atlas or of the code page that belongs there, or something that moved on between the two captures; tried with cells of 8, 10, 12, 14, 16, 20 and 24 pixels, not with the other sizes |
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
| Browser client | page, WebGL2, WebSocket, single player in the page, `ClassicLoadMap` and its companions for the HTML map editor | done: single player, multiplayer, reconnecting, chat and scripts tried in Chrome on Windows. The answers for the editor are equal to those of C++, its pictures differ by the cells described below; its page starts, picks and turns with this renderer. Notes, drawings, bookmarks, deleting, undoing, colors and signs on walls, tried on copies of the town, save the same files as with the renderer of C++, apart from times and the pictures in notes; they are there again after reloading, and so is a change of the map by the command line tool. Touch and gamepad only simulated; not tried: a phone, other browsers |

## Deliberate differences

- Steps (item 422) and pillars (423) are additions, and so are walls, doorways and slabs (424 to 426), which nobody has approved yet and which only lie on maps with `--new-structures` (`docs/STRUCTURES.md`). C++ only has the flat and the tall block (420, 421). Everybody feels exactly the boxes that are drawn. Two bits of the item flags that C++ does not use tell which way steps rise. A C++ player on a server of the port does not see these, but cannot walk through them either; the real C++ client was tried with them and plays on (`crates/sim/tests/cpp_client.rs`).
- Two creatures that players ride, the beetle and the centipede (items 430 and 431), and six waterfalls on the cliffs of the original map come from the Y92 repository, see "From the Y92 repository". A C++ client shows the red marker for a creature and for its rider.
- Six blocks of each kind lie in piles around the start of every known map. C++ has a few on some maps only.
- Before a block is placed, its mesh shows how it will stand. C++ shows the small picture, turned by the number of the item.
- Who asks for a jump in every step beside a block jumps as high as others. By the rules of C++ every touch of the block adds the speed of a jump to the one before, up to 226 raw heights instead of 76. The keys ask once per press; only a changed client can do that.
- A server tells its map to those who join (`/health`), and they load it, in the browser as in the window. In C++ everybody has to choose the same map; a C++ page always has that of Numabe. C++ servers do not tell.
- For 5 seconds after joining and after each return enemies do not come and nobody can hurt the player, unless the player attacks. On the Numabe map an enemy is close enough to the start to come at once: whoever only stands there dies 3 times in 40 seconds on the C++ server.
- Who is refused because of too many connections from one address (two, or four behind a proxy, as in C++) is told so. C++ hangs up without a word. Behind a proxy addresses of IPv6 are told apart, too.
- Blocks are only picked up when the player asks for them (`1` to `9`, or a click). C++ takes blocks that lie on the map by itself as well.
- With "BREAK BLOCKS" in the menu, `--break-blocks` or `ASCIICKER_DEBUG_BLOCK_BREAK=1` a sword breaks the block ahead with the third hit. C++ takes 0 degrees for east there and would break the block to the right of the player.
- On a sphere blocks are solid. In C++ everybody walks through them there.
- Nobody is thrown into the air by a step onto a block, a mesh or a bump of the ground. C++ makes speed of the step up (up to 20 raw heights per frame, a jump has 10), and lets characters climb up the side of a stack through the tops that are covered by the next block. The recordings have that in 15 steps (`tests/server_movement.rs`, `DEVIATIONS`). Whoever runs up something steep still slides on into the air as in C++, on some rocks more than 200 raw heights.
- Who pushes for three steps without moving gets away. In C++ the box around a triangle of a mesh, a rounding error on a slope, or a tiny speed upwards can hold somebody for ever, for example at [126.6, 103.3, 160.7] on the original map (16 of 60 recorded walks there ended so) and beside the street lamps of the campus. Of 1597 walks around meshes of three maps 3 end stuck instead of 370 (`tests/walks_on_maps.rs`), all in gaps that are narrower than a body.
- Nobody stays below the ground. In C++ whoever stands on a cliff of the terrain can sink into it, for example at [-141.9, 528.2, 415.6] on the original map, falls into the water under the mountain and often finds no way out; and on the edge of a plateau of the campus, at [1600, 846], one can wade waist-deep through level ground. In the port they are lifted onto the ground, unless something down there can carry them, such as the floor of a cave.
- `Surroundings::has_faults_of_cpp` switches these faults on, only for comparisons with recordings.
- NPCs go around blocks that are in their way to a goal behind them. In C++ they push against them for ever. Enemies see up to 52 raw heights up or down instead of 12 if they or the player stand on a block, so that they follow over steps.
- C++ gives every player one of four fixed skins, which cannot use gear, mounts or weapons. The port adds the `adventurer` skin as the default, and lets every skin use what there are pictures for. That is data: `assets/sprites/skins/<name>/profile.json` and the bodies beside it, over which `src/actors/compose.rs` puts the gear and mounts of `assets/sprites/gear`. A skin is added with files alone (`tests/new_skin.rs`). The gear is taken from the sheets of the adventurer, and over his bare body it gives all 112 of them again (`tests/gear_layers.rs`), except that 80 cells of the mounts beside the bare rider, holes in his sheets, are closed. A server lets nobody put on what has no picture; Gromit uses no gear.
- A C++ client has no picture for skins with gear, for example for a witch with a helmet, and shows its red marker instead (tried with the real client: a sword, all gear, a wolf and a bee; it does not crash). The adventurer with gear looks right there.
- Wallace falls when he dies (`skins/wallace/death.xp`). In C++ his death shows the sheet with which he stands, so he stands on.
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

## From the Y92 repository

What `asciicker-Y9-2` got after the Classic runtime was split off, looked through up to its commit `431f9721f` (2026-12-24).

| Commit | What | Here |
|---|---|---|
| `9bd452de6`, `d74d96718` | Bugs that players ride, drawn as lines of characters | `docs/CREATURES.md` |
| `9bd452de6` | Waterfalls on six cliffs of the original map | `engine-port/src/render/waterfalls.rs` with `waterfalls.json`. Same places, sizes and motion; painted on the cells of this renderer. They appear on every map whose cliffs are at the same places and heights |
| `cae8d2434`, `9bd452de6`, `d74d96718` | The map `sculpture_garden` | SCULPTURE GARDEN in the menu, once `python scripts/import_y92_maps.py CHECKOUT` in `engine-port` has fetched it from a checkout of Y92 in which it was built. It is not in this repository: three of its sculptures are for non-commercial use only, and Y92 keeps it out of git, too. Any map can bring its own meshes like this (`NAME.meshes`) and name those that block no way (`NAME.collision_passthrough.v1.json`) |
| older | Y92's `game_map_y8`: the original map with an island in the north, a castle, bridges, a lighthouse and two statues | CASTLE ISLAND in the menu, from the same script; not in this repository, because one statue is for non-commercial use only |
| `9bd452de6` | Classic sprites as PNG files | Nothing to do: they are made from sheets that are here already, some with a file for each layer |
| `9bd452de6` | Look of enemies, how Gromit follows, dead riders | Already as in the Classic runtime |
| `9bd452de6` | Sounds as WAV files | Nothing to do: the same samples, unpacked for Godot |

Not taken: the church, the cathedral and the garden that Y92 draws on this map with shapes from `trueff-shallot` (it has only their collision boxes, without colors), the thin streams from the eyes of its statue, and its city and campus maps, of which the Classic runtime has its own versions.

Not taken, because it belongs to the other renderer or to other games: the renderer for WebGPU and everything about its speed, battle royale with bots and storm, races with cars, the boss arena, and the 3D character of the shooter with its dash, crouch and heavy weapons.

## The same in both, though it may surprise

- Trains are only drawn: players neither collide with them nor ride on them.
- Numabe starts with a house between the camera and the player. `Q` and `E` turn the camera.
- The HTML map editor deletes and restores, but does not move or add objects. Its modes "Delete", "Measure" and placing ignore clicks, a mistake of the page (`a3d.html`; "Delete" was tried, the others are concluded from the source); select an object and press `Del` instead.
- The own figure is shown a little behind the server, up to 3 units after a push, and has caught up with most of that after a quarter of a second. A swing at an enemy that looks near enough can miss then. The automatic attack goes by the positions of the server.
