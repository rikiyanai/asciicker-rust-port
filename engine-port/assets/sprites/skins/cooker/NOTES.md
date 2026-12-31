# Cooker: a stove on casters

Source: two pictures of the model that the operator gave on 2026-12-30, one from ahead and one from the side
on skis. They show a cream stove with a darker side, an antenna with a ball, a coin meter with yellow lamps and
a slot, a gauge, four red marks and a black knob in a row, an oven door with a handle, a dark base, casters,
thin arms that come out of hatches, white gloves, and dull red skis with gray tips. Its back, the views between
and all movements are not in the pictures and are invented. An earlier gray robot of this name is now `robot`.

Drawn by `engine-port/scripts/figures/build.py`; do not edit the sheets or the profile by hand, change
`scripts/figures/cooker.py`. `build.py SPRITES --check` compares, `--contract DIR` writes which part owns each
cell. `tests/figures.rs` checks the sheets and plays the skin; `tests/figure_pictures.rs` draws it on the map.
New work: nobody has signed off these pictures, and they are not frozen.

## Sheets

| sheet | frame | frames |
|---|---|---|
| `cooker-body` | 9x11 | 1 at rest, 8 rolling |
| `cooker-plydie` | 11x13 | 5, from standing (4) to lying (0) |
| `ski-cooker` | 11x11 | 1 at rest, 8 on skis |
| `ski-attack-cooker` | 11x11 | 8 |
| `skins/cooker/attack` | 9x11 | 8 |
| `skins/cooker/wolf-rider`, `wolf-attack-rider`, `bee-rider` | 10x14, 10x14, 11x14 | 9, 8, 3 |

Each has 8 angles (S, SE, E, NE, N, NW, W, SW), reflections in the second half, and 3 layers: measures,
heights, picture. Skis and poles come from `scripts/ski/build_ski_sheets.py`, but in the colours of the picture, and the poles are in the outstretched gloves.

## Measures

- Places in the script are (column, row) from the crown. The figure fills the rows 0 to 8, one more than
  the adventurer, and stands one row higher in its sheets: the ground hides much of the lowest row.
- One row above the crown has the ball of the antenna, or the top of a helmet.
- Gear is that of the adventurer. The profile moves it to the figure; the sword goes to the hand, whose
  places are read from the sheets of the sword.

## Movements

- The spoke of each caster turns by an eighth in every frame, forward to the side to which it goes.
- On skis and on the bee the casters are locked.
- It falls by losing its casters and its base, and lies on its side with the lamps crossed out.
