"""Checks the body sheets of the Witch and of Grandma against the sheets of the adventurer.

    python check.py

Geometry, metadata, heights, colours, reflections, equal frames, the place of head and weapon hand, and
that the approved sheets are still the approved ones. It says nothing about how the pictures look.
"""

import hashlib
import sys

import numpy as np

import xp
from build import FAMILIES, PAINT, SPRITES, WOLF_HEAD, Model, Skin

APPROVED = {
    "2026-10-08-witch-body.xp": "7ea87d660a9748e51988cf626b2b23b1bb3aac1507a57e4f5a4589465fdb30eb",
    "2026-10-08-witch-plydie.xp": "84b45f1199374b29b65c7d2fdc2744e9b32c40b995a253961e916ee952b4fa65",
    "2026-10-08-grandma-body.xp": "4d7d910e784e4e74990050af4d4fd365013cec21fa540dfbdbaaa501214da180",
    "2026-10-08-grandma-plydie.xp": "37dde6a79feef7face4af96f8adc47d0b211ce3f26aa9413a1ea2c66b21c35dd",
}
FLESH, BLACK = (255, 85, 85), (0, 0, 0)
faults = []


def expect(good, *what):
    if not good:
        faults.append(" ".join(map(str, what)))


def head_column(family, angle):
    return {"attack": 4, "bee-rider": 5}.get(family) or WOLF_HEAD[angle]


def places(picture, colour):
    return np.argwhere((picture == colour).all(2))


def hands_of(picture, colour, crown):
    """Hands are below the face; the neck and an arm before the chest are at the column of the head."""
    return [p for p in places(picture, colour) if p[0] >= 8 and p[1] // 2 != crown]


def weapon_hands(model, family, angle, column):
    """Flesh of the model beside the hilt, which is black and touches the blade."""
    picture = model.quarters(2 if family == "attack" else 3, angle, column)
    hands = hands_of(picture, FLESH, head_column(family, angle))
    grey = np.concatenate([places(picture, (170, 170, 170)), places(picture, (85, 85, 85))])
    black = [p for p in places(picture, BLACK) if 6 <= p[0] < 14]
    hilts = [b for b in black if len(grey) and np.abs(grey - b).max(1).min() <= 1]
    return [h for h in hands if hilts and np.abs(np.array(hilts) - h).max(1).min() <= 1]


def main():
    for name, digest in APPROVED.items():
        found = hashlib.sha256((SPRITES / name).read_bytes()).hexdigest()
        expect(found == digest, name, "has changed:", found)
    for skin in PAINT:
        drawer = Skin(skin)
        palette = {c for cells in drawer.frames.values() for cell in cells.values() for c in cell[1:] if c}
        for family, (model_name, _) in FAMILIES.items():
            path = f"skins/{skin}/{family}"
            model, body = Model(model_name), Model(path)
            g = model.geometry
            expect(body.version == model.version and len(body.layers) == 3, path, "layers or version")
            expect(body.geometry == g, path, "geometry", body.geometry, g)
            for i, what in ((0, "metadata"), (1, "heights")):
                for part in ("glyph", "fg", "bg"):
                    same = np.array_equal(getattr(body.layers[i], part), getattr(model.layers[i], part))
                    expect(same, path, what, part)
            digits = {xp.digit(int(v)) for v in np.unique(body.layers[1].glyph)}
            expect(all(0 <= d < g.height for d in digits), path, "heights", digits)
            expect(not (body.layers[0].glyph == 2).any(), path, "moves an anchor")

            fg, bg = xp.transparent(body.layers)
            picture = body.layers[2]
            used = {tuple(int(v) for v in c) for c in np.concatenate([picture.fg[~fg], picture.bg[~bg]])}
            expect(used <= palette, path, "has colours that are not approved:", used - palette)

            outside = ~(fg & bg)
            for angle in range(8):
                for c in range(g.columns):
                    top, left = g.origin(angle, c)
                    outside[top:top + g.height, left:left + g.width] = False
            expect(not outside.any(), path, "draws outside the frames at", np.argwhere(outside)[:5].tolist())

            far = seen = 0
            for angle in range(8):
                frames = [body.quarters(2, angle, c) for c in range(g.columns)]
                old = [model.quarters(2 if family == "attack" else 3, angle, c) for c in range(g.columns)]
                for c in range(g.columns):
                    drawn = (frames[c] >= 0).any(2)
                    expect(drawn.any(), path, angle, c, "is empty")
                for c in range(body.length):
                    if family == "attack":
                        turned = np.array_equal(frames[c][::-1], frames[c + body.length])
                        expect(turned, path, angle, c, "is not its reflection")
                    # The crown of the head: column of the hair of the model, column of the hat.
                    row = 0 if family == "wolf-rider" else 1
                    hair = [x for y, x in places(old[c], BLACK) if y == 2 * row + 1]
                    crown = head_column(family, angle)
                    middle = [x for x in hair if x // 2 == crown]
                    expect(len(middle) == 2, path, angle, c, "the head of the model is not at column", crown)
                    top, left = g.origin(angle, c)
                    expect(int(picture.glyph[top + row, left + crown]) in (30, 219), path, angle, c, "head")
                    if family in ("attack", "wolf-attack-rider"):
                        wanted = weapon_hands(model, family, angle, c)
                        if wanted:
                            seen += 1
                            ours = hands_of(frames[c], PAINT[skin]["H"], crown)
                            step = min((int(np.abs(a - b).max()) for a in ours for b in wanted), default=99)
                            far = max(far, step)
                            expect(step <= 2, path, "angle", angle, "frame", c, "hand is off by", step, "half cells")
            print(f"{path}: {g.angles} angles, {g.anims}, {g.width}x{g.height}"
                  + (f"; weapon hand seen in {seen} frames, off by at most {far} half cells" if seen else ""))
    if faults:
        sys.exit("\n".join(faults))
    print("all good")


if __name__ == "__main__":
    main()
