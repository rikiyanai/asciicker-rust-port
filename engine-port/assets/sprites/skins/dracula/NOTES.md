# Dracula: what the gear needs

The bodies are built by `scripts/skins/wallace_dracula.py` (`--check` compares them with the files).
They are candidates until they are signed off. Cells count from the top left of a frame; angle 0 looks
at the viewer, 2 to the right, 4 away, 6 to the left. "View" is the angle to which the head is turned:
in an attack it differs from the angle of the frame by up to one step.

| File | Model | Remarks |
| --- | --- | --- |
| `attack.xp` | `attack-0001` | Frames 5, 6, 7 repeat 4, 3, 2 as in the model |
| `wolf-rider.xp` | `wolfie-0000` | The cape streams in three phases |
| `wolf-attack-rider.xp` | `wolack-0001` | Frames 5, 6, 7 repeat 4, 3, 2 |
| `bee-rider.xp` | `bigbee-0000` | Also for the attack on the bee |

His death is the approved `2026-10-08-dracula-plydie.xp`.

## Sword and swoosh

No offset at any angle; body, weapon, swoosh. The hilt covers most of the pale hand. On foot
and on the wolf the blade crosses a point of the collar in frame 0 at angles 0, 4 and 5 and in frame 1
at angle 7; the blade belongs in front.

## Helmet

No offset. The helmet fits between the two red points of the collar, which stand beside it at every
angle. Draw the helmet after the body; do not mask the collar.

- Views 2 and 6: the cheek of the helmet covers half of the cell with his eye. Mask the helmet there
  (attack: cell 4,2; wolf: 3,1 at angle 2 and 6,1 at angle 6; wolf attack: 3,2 at angle 2, 4,2 at
  angle 3, 6,2 at angles 6 and 7; bee: 5,2).
- Sheets with helmet of the family wolf-rider have one row more than the body: at the top of the
  projection, at the bottom of the reflection. The frame must grow there.

## Armour and shield

No offset. The armour ends above the cape, which then looks like a skirt. The mouth and the bow of the
collar stay visible above it.

- The cape is wider than the adventurer: attack frames 2 to 4 flare by one cell beside the feet, raised
  arms carry a strip of cape. The shield belongs in front of both.
- Seen from behind (views 3, 4, 5) the armour covers the cape. If the cape should hang over the armour,
  draw the armour first and mask it with the body; that is a matter of taste and open.

Layers cut out of the adventurer's sheets must not carry his shirt, trousers and skin along.

## On the mount

The body is already cut where the mount is in front of the rider (angles 0, 1 and 7 of the wolf, the
wings of the bee). The cape lies on the back of the wolf, so the rider comes after `mount_rear`. Its
tip reaches the edge of the frame, uncut, at angles 1, 2, 6 and 7 (walk 3, 4, 7, 8; attack 3, 6).
Angle 0 on the wolf: the ears (character 30 on a transparent ground) belong to `mount_front`. They
replace the character of the body's cell and take the body's colour as ground.
In the reflection they are character 31.

The reflection of the bee is seen from below: at all angles but 2 and 6 its belly and wings hide his
legs, and at some his hands. They are left out of the body there.
