# Structures

Things that players pick up, place, stack, climb and take back. A new one is an entry in a data file and two drawn
files, not code.

## What a structure is

`engine-port/crates/sim/structures.json` holds one entry for each. The file is built into the program and is not read
at the start: a server and a client of the same version can then never have different boxes, and browsers need no
further file.

| Field | Meaning |
|---|---|
| `id`, `slug` | Number on the wire, and the name from which the files get theirs: `yy_wall` has `assets/sprites/yy-wall-angles.xp` and `assets/meshes/yy_wall_mesh.akm`. An id is never used again for something else |
| `half_width`, `height` | The space it takes. Widths are world units, heights are raw heights (16 are one world unit) |
| `boxes` | Lowest and highest corner of each part, counted from the middle of the bottom. **These boxes are what is in the way and what is drawn.** They must not overlap |
| `is_directed` | It turns in quarters with the player who places it. Unturned is for a player who looks south (-y) |
| `is_deck`, `reach` | See "Placing" |
| `durability` | Hits of a sword that it takes, 3 if nothing is said. After the last one it lies at the feet of who broke it |
| `drawing` | Stone or wood, and which sides the mesh shows darker |
| `sheet` | Name of the small sheet, if it does not follow from `slug` |
| `looks_like` | Shares the mesh with another one |
| `styles` | Further looks of the same structure: `cheese` for the Moon |

To add one: write the entry, run `cargo run -p asciicker-assetgen --bin structures` in `engine-port`, commit the entry
with the two files (`git add -f` for the mesh, `*.akm` is ignored). Tests fail if boxes overlap or stick out, if a
directed structure is not marked as such, and if a sheet or a mesh shows something else than the boxes
(`the_files_of_all_structures_show_their_boxes`). `STRUCTURE_PICTURES=folder cargo test --test structure_pictures --
--ignored` writes pictures of all of them in the world.

### Cheese on the Moon

A structure has the same boxes in every style; only its files differ (`yy-wall-cheese-angles.xp`,
`yy_wall_cheese_mesh.akm`). The style is part of the item (`visual_style_id`: 500 is plain, 512 is cheese) and goes over
the wire with it, so a block keeps its look wherever it is carried. A map says which style its piles have:
`block_style` in `src/maps/known.rs`. Only `featured/game_map_y8.a3d` has cheese.

### The same blocks in the CP437 runtime

The C++ demo has all seven kinds on its four maps, with the same files, boxes, piles, rules and styles. Its server lays
them only when it is built for the page (`ASCIICKER_SOLO_WEB`) and the map is one of the four; online servers keep the
rules of C++. What it needs is written from here, so change `structures.json` and never the C++ side:

- `CP437_RUNTIME=<checkout> cargo test -p asciicker-sim --test cp437_blocks -- --ignored`: catalog, shapes and scenes
- `BLOCK_PILES=<checkout>/server/solo_block_piles.generated.h cargo test --lib write_block_piles -- --ignored`: piles
- copy the sheets and meshes, then run `tests/test_placed_blocks.cpp` and `tests/run_solo_blocks.sh` there

### The small sheets

They show a structure that is carried or lies on the ground. All are drawn alike:

- 24 angles, 15 degrees apart, straight views included. The first one, which the item strip and the inventory show, is
  turned by 135 degrees: a corner like that of the block of C++, and the low end of steps.
- One scale for all and true proportions. Frames are 13 wide and as high as needed. The strip grows with the tallest one.
- No outline. Edges are half blocks with the key color on the empty side, and sides differ from the top by their shade.
  Black frames hid the shape.
- The blocks of a pile lie on one spot, so all of a kind are turned the same way. Of different views at the same depth,
  cells of each would show.
- An empty cell is a space in the key color. Any other glyph would erase the game behind the item strip.

### Placing

- The new one stands 4 or more ahead of the player, beside or on the nearest one, and on top of what is below its
  middle. The preview is the mesh, as it will stand. C++ shows the sheet there, at an angle that depends on the id.
- It can be put up to `reach` above the feet of the player; 4 times its height if nothing is said.
- A deck (`is_deck`) lies on whatever is below *any* part of it, and lines up with other decks first. Without this a
  floor would need a pillar below the middle of every slab. Nothing holds a deck in the air: beside the last support it
  falls to the ground, and the preview shows that.
- It cannot be placed into others or into somebody.
- Taking back needs the player within 4 of its side, at any height. What stood on it stays where it is, as in C++.

### On the wire

The server sends the id, the place and the flags for "placed" and "solid". Two flags that C++ does not use tell the
quarter turn. C++ clients know 420 and 421 only. They do not see the others, but cannot walk through them, because the
server moves everybody; they play on (tried with 422 and 423). Ids from 424 on are the same to them.

## What characters can do

| | on foot | on a wolf |
|---|---|---|
| Width | 2.7 | 4 |
| Height | 86 | 111 |
| Step up without a jump | 24 | 24 |
| Highest thing to jump onto | 88 | 88 |

- 128 is the height of a storey, and 112 is free below the tops of pillars, beams and slabs: enough for riders, who are
  111 high. (The pillar had 120 and 105; nobody could ride between two with something on them.)
- With a floor on it a storey is 144: three steps of 40 on top of each other and one step of 24 without a jump.
- Doorways are for riders as well: 4.8 wide and 112 high.
- Widths are 8 and pillars 4. A pillar between two walls is a corner without a gap: 1 unit is left, 2.7 are needed.
- Enemies and Gromit do not jump. They walk up steps, along walls to the nearest corner and through doorways ahead of
  them. They do not plan a way: see "Open".

## What stops weapons

Whatever is in the way between two characters 64 above their feet, at the height of the chest: walls, pillars, the
posts of doorways, stacks. The same boxes count as for walking, and those of the map as well. A flat or a tall block, steps
and the opening of a doorway let everything through (`walls_stop_swords_and_bolts`). A bolt ends where it hits.

Enemies who are near enough to attack but behind something walk on until they see the player.

## Breaking

A swing that hits nobody hits the nearest structure ahead, of a stack the highest one, from the feet up to a sword's
length above the head (134): a slab on a pillar breaks from the ground. What somebody stands on does not break below them.
The crossbow breaks nothing. The third hit makes it an item again, at the feet of who broke it.

## What exists

| Id | | Boxes (width x depth, from height to height) | State |
|---|---|---|---|
| 420 | flat block | 8 x 8, 0-16 | C++ |
| 421 | tall block | 8 x 8, 0-40 | C++ |
| 422 | steps | four treads of 8 x 2: 0-10, 0-20, 0-30, 0-40 | in the game |
| 423 | pillar | shaft 2 x 2, 0-112; top 4 x 4, 112-128 | in the game |
| 424 | wall | 8 x 2, 0-128 | in the game |
| 425 | doorway | posts 0.8 x 2, 0-112, 6.4 apart, which leaves riders 1.2 on each side; beam 8 x 2, 112-128 | in the game |
| 426 | slab | 8 x 8, 0-16, a deck with a reach of 160 | in the game |

With the first four players build stairs, towers and solid heaps. They cannot enclose a room without filling it, and
cannot put anything on a pillar from the ground. The other three close that:

- **House**: 4 pillars 12 apart, 3 walls, 1 doorway and 4 slabs. All twelve are placed from the ground, outside
  (`a_house_is_built_from_the_ground_and_taken_back`).
- **Bridge**: pillars up to 12 apart, slabs on top at 144. Three steps on tall blocks lead up.
- **Defence**: walls between pillars with a doorway keep enemies out except at the doorway.

## What should come next, in this order

| | | Boxes | Why |
|---|---|---|---|
| 1 | half wall | 8 x 2, 0-40 | Edge of bridges and roofs, cover on a rampart. Enemies stay behind it, players jump over it. The cheapest of all |
| 2 | roof | four treads of 8 x 2: 0-16, 10-26, 20-36, 30-46, directed, a deck with a reach of 160 | Two of them back to back make a gable over a house. Hollow below, unlike steps, and can be walked on |
| 3 | wall with a window | 8 x 2, 0-56; posts 1.6 x 2, 56-112; beam 8 x 2, 112-128 | To shoot out of a house that otherwise stops arrows |
| 4 | long beam | 6 x 16, 0-16, a deck | A bridge with half of the pillars. It has to rest with its ends on two pillars, which is a new rule for placing, so it comes last |

Riders need no gate of their own, because the doorway lets them through.

A fence would be a half wall with holes: the same to walk against, more boxes. Better a second look for the half wall.

### Left out, because movement does not carry it

- **Ladders**: whatever rises more than 24 at once is a wall. Climbing would be a new way to
  move.
- **Ramps**: blocks are boxes. Steps do the same with treads of 10.
- **Doors that open and close**: a structure always has the same boxes. This needs a state, an action to change it and
  a flag on the wire (there are free ones), and C++ clients would not see why they pass or not.
- **Low passages**: less than 87 of height stops everybody. Nobody can crouch.
- **Thin poles as an obstacle, gaps to squeeze through**: 2.7 is the narrowest gap for anybody.

## Open

- Enemies do not look for a door. Those in front of it come in, also from an angle; those on the other sides of a house
  stay outside at the wall (`an_enemy_comes_in_through_the_door_only`). Finding the way needs a search over the placed
  boxes. C++ has nothing of the kind.
- What stands on a removed structure floats.
- The inventory covers most of the picture of the chosen item with its list, as in C++. The top of a wall or a doorway
  sticks out above a short list.

## Where they lie

Six of each kind lie around the start of every known map: 14 or more from the start and from each other, 10 from every
item and mount (players pick up within 6), 20 from where enemies appear, on ground that is dry, rises 24 at most below
the pile and has no mesh within 240 above it (`every_map_has_blocks_of_all_kinds_near_the_start`).
