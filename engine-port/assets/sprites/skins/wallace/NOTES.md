# Wallace: what the gear needs

The bodies are built by `scripts/skins/wallace_dracula.py` (`--check` compares them with the files).
They are candidates until they are signed off. Cells count from the top left of a frame; angle 0 looks
at the viewer, 2 to the right, 4 away, 6 to the left. "View" is the angle to which the head is turned:
in an attack it differs from the angle of the frame by up to one step.

| File | Model | Remarks |
| --- | --- | --- |
| `attack.xp` | `attack-0001` | Frames 5, 6, 7 repeat 4, 3, 2 as in the model |
| `wolf-rider.xp` | `wolfie-0000` | |
| `wolf-attack-rider.xp` | `wolack-0001` | Frames 5, 6, 7 repeat 4, 3, 2 |
| `bee-rider.xp` | `bigbee-0000` | Also for the attack on the bee; feet at angles 1, 2, 6, 7 are cut by the wings |
| `death.xp` | `plydie-0000` | Frame 4 stands, frame 0 lies; played backward |

## Sword and swoosh

No offset at any angle. The hand lies below the hilt, and the hilt covers it: draw the weapon after the
body, then the swoosh. Without a weapon the hand stays visible as a fist.

## Helmet

His head is one cell wide, the adventurer's two; the helmet stands around it like a hood. No offset,
but at every angle and in every family:

- One half row stays empty between the helmet and his head, two half cells wide (upper head cell, lower
  half). Fill it with the helmet's colour above it, else the ground shows through.
- Views 2 and 6: the cheek of the helmet covers half of the cell with his eye and cuts the character.
  Mask the helmet there (attack: cell 4,2; wolf: 3,1 at angle 2 and 6,1 at angle 6; wolf
  attack: 3,2 at angle 2, 4,2 at angle 3, 6,2 at angles 6 and 7; bee: 5,2; standing death frame: 5,1).
- Sheets with helmet of the families wolf-rider and death have one row more than the body: at the top
  of the projection, at the bottom of the reflection. The frame must grow there.

## Armour and shield

No offset. His waist is one cell wide, the armour three. Pieces of his vest or sleeve show beside or
below the armour (angle: frames):

- attack: 0: 4; 1: 3; 4: 0, 1; 5: 4; 6: 0, 3, 4; 7: 3
- death: 0: 0, 1; 1: 1; 2: 0 to 3; 3: 0; 4: 0, 1; 5: 0; 6: 0, 1; 7: 1

That is right for a vest under armour; mask the body there if it disturbs.

Layers cut out of the adventurer's sheets must not carry his shirt, trousers and skin along.

## Death with gear

Frame 0 at angles 1, 2, 3 and 5, 6, 7: the helmet covers his dead eyes (`x`) and leaves the chin. As in
the model, but his longer head is then hard to read. The shield and the sword fit.

## On the mount

The body is already cut where the mount is in front of the rider (angles 0, 1 and 7 of the wolf, the
wings of the bee). Angle 0 on the wolf: the ears (character 30 on a transparent ground) belong to
`mount_front`. They replace the character of the body's cell and take the body's colour as ground.
In the reflection they are character 31.

The reflection of the bee is seen from below: at all angles but 2 and 6 its belly and wings hide his
legs, and at some his hands. They are left out of the body there.
