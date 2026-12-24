# Grandma: what gear and mounts need

Candidates for sign-off. Drawn by `engine-port/scripts/skins/witch_grandma/build.py`; do not edit the
sheets by hand, change the tables in the script. `check.py` checks them, `contact.py` draws previews.

Places are (row, column) from the crown of the head: (0, 0) is the middle of the hair. The crown is at

| sheet | row | column by angle 0-7 |
|---|---|---|
| attack | 1 | 4 |
| wolf-rider | 0 | 4 3 3 4 5 5 6 6 |
| wolf-attack-rider | 1 | 4 3 3 4 5 5 6 6 |
| bee-rider | 1 | 5 |

In a reflection the row counts from below. Head and shoulders are where the adventurer has them. In both
attacks the weapon hand is too, wherever the hand of the model can be told from the hilt.

## Sword at rest on a mount (`wolf-rider`, `bee-rider`)
The body is drawn from the riders without a sword (`wolfie-0000`, `bigbee-0000`). Compared with the hands of
`wolfie-0001` and `bigbee-0001`: same column of cells at the angles 0, 1, 3, 4, 5, 7. At the angles 2 and 6
the armed adventurer holds the hand one cell further forward, at (4, 1) and (4, -1); ours lies at (4, 0).
Do not move the sword, it belongs to the head and the mount; put a hand of the skin at that place when a
sword is worn, or accept a gap of a cell between hand and hilt.

## Order
mount, body, armour, shield, helmet, sword, swoosh, as in the sheets of the adventurer. One exception:
the blade is raised behind the head in these frames, and there the hair goes over the blade. Mask the
blade (grey and black) at these places; the same frames of the attack on foot and on the wolf:

| angle | frame | places |
|---|---|---|
| 0 | 0 | (1, 1) |
| 1 | 0 | (0, -1) (0, 0) |
| 4 | 0 | (1, -1) |
| 5 | 0 | (0, 1) (1, 1) |
| 7 | 1 | (0, -1) (1, -1) |

The hilt in row 2 stays: it is below the hair, and it hides the end of the raised arm. In frame 0 of the
angles 0 and 4 the hand is not drawn, because the hilt covers it.

## Helmet, all angles
- The hair is a block of 3 x 2 cells, (0, -1) to (1, 1), wider than the helmet. Clear (0, -1), (0, 0) and
  (0, 1) under a helmet, or the club and the heart stand out beside it; the curls in row 1 can stay.
- `wolfie-?1??` (with helmet) has frames of 10x13, not 10x12: one row more, above the projection and below
  the reflection, and another anchor (`2L`, not `2J`). A helmet for `wolf-rider` has a row above the
  frame of this sheet, so the composed sheet must have 13 rows and the anchor of the helmet sheets, with
  the body one row lower in the projection and in the same row in the reflection.

## Armour, all angles
- The layers of armour hold skin (255,85,85), trousers (0,0,170 and 85,85,255) and boots of the
  adventurer. Drop these colours, or his legs show on the skirt in rows 5 and 6.
  The blouse is white: light armour has little contrast with it.
- Sleeve and hand of a hanging arm are one full cell (the arm of the adventurer is half a cell). The
  armour covers the inner half; the outer half stays a hand.

## Mounts
- What the mount hides is already cut out of the body, by frame and by half, like in the sheets of the
  adventurer. Mount first and body second is enough; a front layer of the mount does no harm if it has
  only these quarters:
  - wolf, angle 0: head, neck and chest at the columns 4 and 5 of the frame; angle 1: columns from 4 on;
    angle 7: columns up to 5; other angles: nothing.
  - bee, projection: body from the feet down (angles 3 and 5: from the lower skirt down), and in the
    angles 1, 2, 3, 5, 6, 7 the wings from row 5 down. Reflection: all of the bee is before the legs.
- A front cut out along the legs of the adventurer would cut the skirt, which is wider: angle 0 of the wolf
  has it at the columns 3 and 6, angle 4 is five cells wide with half cells at both ends.
- Shield on a mount: it hides the skirt at the knee; no correction needed.
