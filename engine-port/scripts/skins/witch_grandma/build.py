"""Draws the bodies of the Witch and of Grandma for the attack, the wolf, the attack on the wolf and the bee.

    python build.py            writes assets/sprites/skins/{witch,grandma}/*.xp
    python build.py --check    fails if the files are not what this script draws

Head, hat, torso and skirt are cells of the approved sheet of the character, in the direction that the
adventurer has in the same frame of the model sheet. He turns while he strikes, so the direction changes
from frame to frame. Arms, seats and what the mount hides are written down here, by angle and frame.

A cell is written as glyph, ink and paper, e.g. `▄HS` = lower half hand, upper half sleeve. `_` is clear.
"""

import argparse
import sys
from pathlib import Path

import numpy as np

import xp
from cells import CLEAR, GLYPHS, cut, is_clear

ENGINE = Path(__file__).resolve().parents[3]
SPRITES = ENGINE / "assets/sprites"

PAINT = {
    "witch": {
        "S": (153, 102, 255),  # sleeve
        "H": (255, 102, 102),  # hand
        "U": (102, 0, 153),  # shoulders
        "T": (102, 0, 153),  # waist
        "D": (255, 51, 255),  # weave of the skirt, ink
        "d": (102, 0, 102),  # weave of the skirt, paper
        "l": (153, 0, 153),  # the skirt from afar
        "B": (153, 51, 0),  # boot
        "K": (0, 0, 0),  # sole
    },
    "grandma": {
        "S": (255, 51, 102),
        "H": (255, 153, 51),
        "U": (204, 102, 153),
        "T": (255, 255, 255),
        "k": (102, 255, 204),  # skirt, light
        "l": (0, 204, 153),  # skirt, fold
        "B": (153, 51, 0),
        "K": (0, 0, 0),
    },
}

# --- the attack ------------------------------------------------------------------------------------

# Column of the walk (approved sheet) that has the left foot up, both feet down, the right foot up.
# Left and right are those of the picture.
STEP = {
    0: {"L": 1, "S": 0, "R": 5},
    1: {"L": 1, "S": 4, "R": 3},
    2: {"L": 1, "S": 4, "R": 3},
    3: {"L": 5, "S": 4, "R": 1},
    4: {"L": 3, "S": 0, "R": 1},
    5: {"L": 3, "S": 4, "R": 1},
    6: {"L": 3, "S": 4, "R": 1},
    7: {"L": 3, "S": 4, "R": 1},
}

DOWN = "▄HS"  # an arm that hangs: sleeve above, hand below
UP = "▀HS"  # an arm that is raised: hand above, sleeve below
NEAR = {(4, 4): "▄SU", (5, 4): "▐HT"}  # the near arm of a body seen from its right (picture: looks left)
# The near arm reaches forward, to the right of the picture.
FORE = {(4, 4): "▄SU", (4, 5): "▄SU", (5, 4): "█TT", (5, 5): "▀HT"}

# angle -> frames 0..4 of the swing: head, torso, step, arms {(row, column) of the 9 x 10 frame: cell}.
# Frames 5, 6, 7 go back through 4, 3, 2 as in the model.
SWING = {
    0: [
        (7, 6, "L", {(4, 5): "▐SU", **NEAR}),
        (7, 7, "L", {(4, 3): "▌HU", (5, 3): "▌ST", (5, 6): DOWN}),
        (0, 0, "S", {(5, 2): UP, (5, 6): DOWN}),
        (1, 1, "R", {(4, 3): "▄SU", (5, 3): "▌HT", (5, 5): DOWN}),
        (1, 2, "R", {(4, 4): "▄SU", (5, 4): "▐HT"}),
    ],
    1: [
        (0, 7, "L", {(4, 3): "▌HU", (5, 3): "▌ST", (5, 6): DOWN}),
        (0, 0, "S", {(4, 2): UP, (5, 6): DOWN}),
        (1, 1, "R", {(5, 2): UP, (5, 5): DOWN}),
        (2, 2, "R", dict(FORE)),
        (2, 3, "R", {(5, 2): DOWN, (5, 5): DOWN}),
    ],
    2: [
        (1, 0, "S", {(4, 2): UP, (5, 6): DOWN}),
        (1, 1, "R", {(4, 2): UP, (5, 5): DOWN}),
        (2, 2, "R", dict(FORE)),
        (3, 3, "L", {(5, 2): DOWN, (5, 5): DOWN}),
        (3, 4, "L", {(5, 2): DOWN, (5, 6): DOWN}),
    ],
    3: [
        (2, 1, "R", {(4, 2): UP, (5, 5): DOWN}),
        (2, 2, "S", dict(FORE)),
        (3, 3, "L", {(5, 2): DOWN, (5, 5): UP}),
        (4, 4, "S", {(5, 2): DOWN, (5, 6): UP}),
        (4, 5, "R", {(5, 3): DOWN}),
    ],
    4: [
        (3, 2, "L", {(4, 3): "█SS", (4, 4): "█UU", (5, 4): "█TT"}),
        (3, 3, "L", {(5, 2): DOWN, (4, 5): "▐HS"}),
        (4, 4, "S", {(5, 2): DOWN, (5, 6): UP}),
        (5, 5, "R", {(5, 3): DOWN, (5, 5): "▐ST"}),
        (5, 6, "R", {(5, 3): DOWN, **NEAR}),
    ],
    5: [
        (4, 3, "L", {(5, 2): DOWN, (4, 5): "▐HS"}),
        (4, 4, "S", {(5, 2): DOWN, (4, 6): UP}),
        (5, 5, "R", {(5, 3): DOWN, (5, 6): UP}),
        (6, 6, "S", {(5, 3): DOWN, **NEAR}),
        (6, 7, "L", {(5, 3): DOWN, (5, 6): DOWN}),
    ],
    6: [
        (5, 4, "R", {(5, 2): DOWN, (4, 6): UP}),
        (5, 5, "R", {(5, 3): DOWN, (4, 6): UP}),
        (6, 6, "S", {(5, 3): UP, **NEAR}),
        (7, 7, "L", {(5, 3): DOWN, (5, 6): DOWN}),
        (7, 0, "L", {(5, 2): DOWN, (5, 6): DOWN}),
    ],
    7: [
        (6, 5, "R", {(5, 3): DOWN, (4, 6): UP}),
        (6, 6, "S", {(5, 3): UP, **NEAR}),
        (7, 7, "L", {(5, 3): UP, (5, 6): DOWN}),
        (0, 0, "S", {(5, 2): DOWN, (5, 6): DOWN}),
        (0, 1, "R", {(5, 2): DOWN, (5, 5): DOWN}),
    ],
}
BACK = [0, 1, 2, 3, 4, 4, 3, 2]  # frame of the sheet -> frame of the swing

# --- the seats -------------------------------------------------------------------------------------

# Column of the head in the 10 cells wide frames of the wolf. On the bee it is always 5.
WOLF_HEAD = [4, 3, 3, 4, 5, 5, 6, 6]
BOOT = "▀BK"
W = "▒Dd"

# Skirt and boots of a rider: angle -> {(row below the top of the head, column from the head): cell}.
# Rows 5 and 6 are the skirt, row 7 the boots.
SEAT = {
    "witch": {
        # The skirt falls on both sides of the wolf, which hides the middle.
        0: {(5, -1): W, (5, 0): W, (5, 1): W, (5, 2): W, (6, -1): W, (6, 2): W, (7, -1): BOOT, (7, 2): BOOT},
        1: {(5, -1): W, (5, 0): W, (6, -1): W, (6, 0): "▀d_", (7, -1): BOOT},
        2: {(5, -1): W, (5, 0): W, (5, 1): W, (6, -1): "▀d_", (6, 0): W, (6, 1): W, (7, 0): BOOT, (7, 1): "▌K_"},
        3: {(5, -1): W, (5, 0): W, (5, 1): W, (6, -1): "▀d_", (6, 0): W, (6, 1): W, (7, 1): BOOT},
        4: {(5, -1): W, (5, 0): W, (5, 1): W, (5, -2): "▐d_", (5, 2): "▌d_", (6, -1): W, (6, 0): W, (6, 1): W,
            (6, -2): "▐d_", (6, 2): "▌d_", (7, -1): "▀dK", (7, 1): "▀dK"},
    },
    "grandma": {
        0: {(5, -1): "▌kl", (5, 0): "█kk", (5, 1): "█kk", (5, 2): "▐kl", (6, -1): "▌kl", (6, 2): "▐kl",
            (7, -1): BOOT, (7, 2): BOOT},
        1: {(5, -1): "▐lk", (5, 0): "█kk", (6, -1): "▐lk", (6, 0): "▀k_", (7, -1): BOOT},
        2: {(5, -1): "█kk", (5, 0): "█ll", (5, 1): "▌lk", (6, -1): "▀k_", (6, 0): "▐lk", (6, 1): "█kk",
            (7, 0): BOOT, (7, 1): "▌K_"},
        3: {(5, -1): "█kk", (5, 0): "▄lk", (5, 1): "▌lk", (6, -1): "▀k_", (6, 0): "▐lk", (6, 1): "▌kl",
            (7, 1): BOOT},
        4: {(5, -1): "█kk", (5, 0): "▌lk", (5, 1): "▌lk", (5, -2): "▐k_", (5, 2): "▌l_", (6, -1): "▐lk",
            (6, 0): "█kk", (6, 1): "▐lk", (6, -2): "▐k_", (6, 2): "▌l_", (7, -1): "▀lK", (7, 1): "▀lK"},
    },
}

# On the bee nothing stands before the middle of the skirt when the rider looks at us.
BEE_SEAT_0 = {
    "witch": {(5, -1): W, (5, 0): "▄dU", (5, 1): W, (6, -1): W, (6, 0): W, (6, 1): W,
              (6, -2): "▐d_", (6, 2): "▌d_", (7, -1): BOOT, (7, 1): BOOT},
    "grandma": {(5, -1): "█kk", (5, 0): "▄lT", (5, 1): "▌lk", (6, -1): "▐lk", (6, 0): "█kk", (6, 1): "▐lk",
                (6, -2): "▐k_", (6, 2): "▌l_", (7, -1): BOOT, (7, 1): BOOT},
}

# Arms of a rider who does not strike, in the coordinates of SWING.
HOLD = {
    0: {(5, 2): DOWN, (5, 6): DOWN},
    1: {(5, 2): DOWN, (5, 5): DOWN},
    2: {},  # the near arm is part of the torso of the directions 2 and 6
    3: {(5, 2): DOWN, (5, 5): DOWN},
    4: {(5, 2): DOWN, (5, 6): DOWN},
    5: {(5, 3): DOWN, (5, 6): DOWN},
    6: {},
    7: {(5, 3): DOWN, (5, 6): DOWN},
}
# On the wolf the hands hold its head from both sides.
WOLF_HOLD_0 = {(5, 3): DOWN, (5, 6): DOWN}

# The attack on the wolf: head, torso, arms, in the coordinates of SWING.
WOLF_SWING = {
    0: [
        (7, 7, {(4, 5): "▐SU", (5, 6): DOWN}),
        (7, 7, {(4, 3): "▌HU", (5, 3): "▌ST", (5, 6): DOWN}),
        (0, 0, {(5, 2): UP, (5, 6): DOWN}),
        (0, 0, {(5, 2): DOWN, (5, 6): DOWN}),
        (0, 0, {(5, 2): DOWN, (5, 6): DOWN}),
    ],
    1: [
        (0, 7, {(4, 3): "▌HU", (5, 3): "▌ST"}),
        (0, 0, {(4, 2): UP}),
        (1, 1, {(5, 2): UP}),
        (1, 1, {(4, 3): "▄SU", (5, 3): "▌HT"}),
        (1, 0, {(5, 2): DOWN}),
    ],
    2: [
        (1, 0, {(4, 2): UP, (5, 6): DOWN}),
        (1, 1, {(4, 2): UP, (5, 5): DOWN}),
        (2, 2, dict(FORE)),
        (2, 2, dict(FORE)),
        (2, 2, {(4, 4): "▄SU", (5, 4): "▐HT"}),
    ],
    3: [
        (2, 1, {(4, 2): UP, (5, 5): DOWN}),
        (2, 2, dict(FORE)),
        (3, 3, {(5, 2): DOWN, (5, 5): UP}),
        (3, 3, {(5, 2): DOWN, (5, 5): DOWN}),
        (3, 3, {(5, 2): DOWN, (5, 5): DOWN}),
    ],
    4: [
        (3, 2, {(4, 3): "█SS", (4, 4): "█UU", (5, 4): "█TT"}),
        (3, 3, {(5, 2): DOWN, (4, 5): "▐HS"}),
        (4, 4, {(5, 2): DOWN, (5, 6): UP}),
        (4, 4, {(5, 2): DOWN, (5, 6): UP}),
        (4, 4, {(5, 2): DOWN, (5, 6): DOWN}),
    ],
    5: [
        (4, 3, {(5, 2): DOWN, (4, 5): "▐HS"}),
        (4, 4, {(5, 2): DOWN, (4, 6): UP}),
        (5, 5, {(5, 3): DOWN, (5, 6): UP}),
        (5, 5, {(5, 3): DOWN, (5, 5): "▐ST"}),
        (5, 5, {(5, 3): DOWN}),
    ],
    6: [
        (5, 4, {(5, 2): DOWN, (4, 6): UP}),
        (5, 5, {(5, 3): DOWN, (4, 6): UP}),
        (6, 6, {(5, 3): UP, **NEAR}),
        (6, 6, {(5, 3): DOWN, **NEAR}),
        (6, 6, {(5, 3): DOWN, **NEAR}),
    ],
    7: [
        (6, 5, {(4, 6): UP}),
        (6, 6, dict(NEAR)),
        (7, 7, {(5, 6): DOWN}),
        (7, 7, {(5, 6): DOWN}),
        (7, 7, {(5, 6): DOWN}),
    ],
}

# --- drawing ---------------------------------------------------------------------------------------

MIRROR = str.maketrans("▌▐", "▐▌")


def mirrored(seat):
    return {(r, -c): text.translate(MIRROR) for (r, c), text in seat.items()}


for skin_seats in SEAT.values():
    for angle in (1, 2, 3):
        skin_seats[8 - angle] = mirrored(skin_seats[angle])


def read(layers, geometry, angle, column):
    """The visible cells of one frame: {(row, column): cell}."""
    top, left = geometry.origin(angle, column)
    part = xp.cut(layers, 2, top, left, geometry.height, geometry.width)
    cells = {}
    for r in range(geometry.height):
        for c in range(geometry.width):
            cell = (
                int(part["glyph"][r, c]),
                None if part["fg_clear"][r, c] else tuple(int(v) for v in part["fg"][r, c]),
                None if part["bg_clear"][r, c] else tuple(int(v) for v in part["bg"][r, c]),
            )
            if not is_clear(cell):
                cells[r, c] = cell
    return cells


class Skin:
    def __init__(self, name):
        self.name, self.paint = name, PAINT[name]
        _, layers = xp.load(SPRITES / f"2026-10-08-{name}-body.xp")
        self.geometry = xp.geometry(layers)
        walk = sum(self.geometry.anims)
        self.frames = {(a, f): read(layers, self.geometry, a, f) for a in range(8) for f in range(2 * walk)}
        # How the approved sheet turns a glyph over for the reflection.
        self.turned = {}
        for a in range(8):
            for f in range(walk):
                below = self.frames[a, walk + f]
                for (r, c), cell in self.frames[a, f].items():
                    if cell[0] not in (219, 220, 221, 222, 223):
                        self.turned[cell[0]] = below[self.geometry.height - 1 - r, c][0]

    def cell(self, text):
        glyph, ink, paper = text
        return (GLYPHS[glyph], self.paint.get(ink), self.paint.get(paper))

    def part(self, angle, column, rows, columns=range(2, 5)):
        """Approved cells, addressed from the top of the head and from its column."""
        return {(r, c - 3): v for (r, c), v in self.frames[angle, column].items() if r in rows and c in columns}

    def head(self, angle):
        return self.part(angle, 0, range(0, 3))

    def torso(self, angle):
        torso = self.part(angle, 0, range(3, 5))
        for (r, c), v in list(torso.items()):
            if v == self.cell(DOWN):
                del torso[r, c]
        return torso

    def skirt(self, angle, step):
        return self.part(angle, STEP[angle][step], range(5, 9))

    def arms(self, arms):
        return {(r - 1, c - 4): self.cell(text) for (r, c), text in arms.items()}

    def seat(self, seat):
        return {place: self.cell(text) for place, text in seat.items()}

    def turn(self, cells, height):
        """The reflection: the frame upside down."""
        out = {}
        for (r, c), (glyph, fg, bg) in cells.items():
            if glyph in (220, 223):
                glyph = 443 - glyph
            elif glyph not in (219, 221, 222):
                glyph = self.turned.get(glyph, glyph)
            out[height - 1 - r, c] = (glyph, fg, bg)
        return out


def shifted(cells, row, column):
    return {(r + row, c + column): v for (r, c), v in cells.items()}


class Model:
    def __init__(self, name, mount=None):
        self.version, self.layers = xp.load(SPRITES / f"{name}.xp")
        self.geometry = xp.geometry(self.layers)
        self.length = sum(self.geometry.anims)

    def quarters(self, layer, angle, column):
        """Colours of the quarters of one frame, (2 * height, 2 * width, 3); -1 where it is clear.

        Of a letter only the paper counts, so the ears of the wolf are never before the rider.
        """
        g = self.geometry
        part = xp.cut(self.layers, layer, *g.origin(angle, column), g.height, g.width)
        ink = np.where(part["fg_clear"][..., None], -1, part["fg"].astype(int))
        paper = np.where(part["bg_clear"][..., None], -1, part["bg"].astype(int))
        out = np.repeat(np.repeat(paper, 2, 0), 2, 1)
        for glyph, inked in {219: (1, 1, 1, 1), 220: (0, 0, 1, 1), 223: (1, 1, 0, 0), 221: (1, 0, 1, 0), 222: (0, 1, 0, 1)}.items():
            for r, c in zip(*np.where(part["glyph"] == glyph)):
                for i in range(4):
                    if inked[i]:
                        out[2 * r + i // 2, 2 * c + i % 2] = ink[r, c]
        return out


RIDER = [(255, 85, 85), (170, 0, 170), (85, 85, 255), (0, 0, 170), (170, 85, 0), (170, 0, 0)]


def wolf_hides(wolf, angle, column, height):
    """Quarters of the wolf (a frame of wolfie-0000) that are before the rider."""
    seen = (wolf.quarters(2, angle, column) >= 0).any(2)
    x = np.arange(seen.shape[1])[None, :]
    before = {0: (x >= 8) & (x <= 11), 1: x >= 8, 7: x <= 11}.get(angle)
    seen = seen & before if before is not None else np.zeros_like(seen)
    # The frames of the attack have one more row, above the projection and below the reflection.
    more = height - wolf.geometry.height
    turned = column >= wolf.length
    return np.pad(seen, ((0, 2 * more), (0, 0)) if turned else ((2 * more, 0), (0, 0)))


def bee_hides(bee, angle, column):
    picture = bee.quarters(2, angle, column)
    seen = (picture >= 0).any(2)
    model = bee.quarters(3, angle, column)
    him = np.any([(model == colour).all(2) for colour in RIDER], axis=0)
    if column >= bee.length:
        return seen & ~him  # from below the bee is before all of the rider
    rows = np.arange(seen.shape[0])[:, None]
    # The wings are before the skirt, not before the waist and the hands.
    wings = seen & ~him & (rows >= 12) & (np.ptp(picture, axis=2) < 12) & (picture.min(2) > 90)
    body = seen & (rows >= (14 if angle in (3, 5) else 16))
    # The boots of the model are on the body of the bee.
    boots = np.zeros_like(seen)
    boots[16:18] = (model[16:18] >= 0).any(2) if angle in (1, 2, 6, 7) else False
    return (body if angle in (0, 4) else body | wings) & ~boots


def hide(skin, cells, hidden):
    out = {}
    for (r, c), cell in cells.items():
        cell = cut(cell, [bool(hidden[2 * r + i // 2, 2 * c + i % 2]) for i in range(4)], skin.paint["l"])
        if not is_clear(cell):
            out[r, c] = cell
    return out


def draw_attack(skin, model):
    for angle in range(8):
        for column, swing in enumerate(BACK):
            head, torso, step, arms = SWING[angle][swing]
            body = {**skin.skirt(torso, step), **skin.torso(torso), **skin.head(head), **skin.arms(arms)}
            cells = shifted(body, 1, 4)
            yield angle, column, cells
            yield angle, column + 8, skin.turn(cells, model.geometry.height)


def rider(skin, angle, head, torso, arms, seat):
    return {**skin.torso(torso), **skin.seat(seat), **skin.head(head), **skin.arms(arms)}


def draw_wolf(skin, model):
    for angle in range(8):
        body = rider(skin, angle, angle, angle, HOLD[angle] if angle else WOLF_HOLD_0, SEAT[skin.name][angle])
        cells = shifted(body, 0, WOLF_HEAD[angle])
        turned = skin.turn(cells, model.geometry.height)
        for column in range(model.length):
            yield angle, column, hide(skin, cells, wolf_hides(model, angle, column, model.geometry.height))
            column += model.length
            yield angle, column, hide(skin, turned, wolf_hides(model, angle, column, model.geometry.height))


def draw_wolf_attack(skin, model):
    wolf = Model("wolfie-0000")
    height = model.geometry.height
    for angle in range(8):
        for column, swing in enumerate(BACK):
            head, torso, arms = WOLF_SWING[angle][swing]
            body = rider(skin, angle, head, torso, arms, SEAT[skin.name][angle])
            cells = shifted(body, 1, WOLF_HEAD[angle])
            # The wolf stands still while the rider strikes, as in the first frame of its walk.
            yield angle, column, hide(skin, cells, wolf_hides(wolf, angle, 0, height))
            yield angle, column + 8, hide(skin, skin.turn(cells, height), wolf_hides(wolf, angle, wolf.length, height))


def draw_bee(skin, model):
    for angle in range(8):
        seat = SEAT[skin.name][angle] if angle else BEE_SEAT_0[skin.name]
        body = rider(skin, angle, angle, angle, HOLD[angle], seat)
        cells = shifted(body, 1, 5)
        turned = skin.turn(cells, model.geometry.height)
        for column in range(model.length):
            yield angle, column, hide(skin, cells, bee_hides(model, angle, column))
            yield angle, column + model.length, hide(skin, turned, bee_hides(model, angle, column + model.length))


FAMILIES = {
    "attack": ("attack-0001", draw_attack),
    "wolf-rider": ("wolfie-0000", draw_wolf),
    "wolf-attack-rider": ("wolack-0001", draw_wolf_attack),
    "bee-rider": ("bigbee-0000", draw_bee),
}


def sheet(skin, family):
    """The layers of one sheet: metadata and heights of the model, and the picture."""
    name, draw = FAMILIES[family]
    model = Model(name)
    g, key = model.geometry, model.layers[0].bg
    picture = xp.Layer(np.full(key.shape[:2], 32, "<u4"), key.copy(), key.copy())
    for angle, column, cells in draw(skin, model):
        top, left = g.origin(angle, column)
        for (r, c), (glyph, fg, bg) in cells.items():
            assert 0 <= r < g.height and 0 <= c < g.width, (skin.name, family, angle, column, r, c)
            place = top + r, left + c
            picture.glyph[place] = glyph
            for layer, colour in ((picture.fg, fg), (picture.bg, bg)):
                if colour is not None:
                    assert colour != tuple(key[place]) and colour != xp.MAGENTA
                    layer[place] = colour
    return model.version, [model.layers[0].copy(), model.layers[1].copy(), picture]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--out", type=Path, default=SPRITES / "skins")
    options = parser.parse_args()
    stale = []
    for name in PAINT:
        skin = Skin(name)
        for family in FAMILIES:
            path = options.out / name / f"{family}.xp"
            version, layers = sheet(skin, family)
            if options.check:
                old_version, old = xp.load(path) if path.is_file() else (None, [])
                same = old_version == version and len(old) == 3
                for a, b in zip(old, layers):
                    same = same and all(np.array_equal(getattr(a, k), getattr(b, k)) for k in ("glyph", "fg", "bg"))
                if not same:
                    stale.append(str(path))
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                xp.save(path, version, layers)
                print(path)
    if stale:
        sys.exit("not what this script draws:\n" + "\n".join(stale))


if __name__ == "__main__":
    main()
