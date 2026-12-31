"""What all figures share: cells with owners, sheets, skis below them, and how gear is moved to them."""

import gzip
import hashlib
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "ski"))
import build_ski_sheets as ski  # noqa: E402
from build_ski_sheets import (  # noqa: E402
    ANGLES, BLACK, CELL, FULL, KEY, LEFT, LOWER, MAGENTA, OPPOSITE, RIGHT, UPPER)

S, SE, E, NE, N, NW, W, SW = range(ANGLES)
# Figures use rows 0 to 8, and the ground hides much of the lowest row of a sheet. So they are drawn
# this many rows higher than the adventurer, whose feet are in the last row but one.
LIFT = 1
SIDES = (E, W)

UPSIDE_DOWN = ["╔╚", "╗╝", "┌└", "┐┘", "▀▄", "/\\", "▲▼"]
IN_A_MIRROR = ["┌┐", "└┘", "▌▐", "/\\", "►◄"]
# These are pictures of control characters, which the codec does not know.
SIGNS = {"•": 7, "►": 16, "◄": 17, "▬": 22, "▲": 30, "▼": 31}


def code(char):
    return SIGNS[char] if char in SIGNS else ord(char.encode("cp437"))


def swaps(pairs):
    return {code(a): code(b) for pair in pairs for a, b in (pair, pair[::-1])}


FLIPPED, MIRRORED = swaps(UPSIDE_DOWN), swaps(IN_A_MIRROR)


class Cells(dict):
    """Cells of a frame by place, with the part that drew each of them last."""

    def __init__(self):
        super().__init__()
        self.part = "H"
        self.owners = {}

    def __setitem__(self, place, cell):
        super().__setitem__(place, cell)
        self.owners[place] = self.part


def text(char, fg, bg=KEY):
    return code(char), fg, bg


def halves(side, inside, outside=KEY):
    """A cell with one half in one colour and the rest in another."""
    return (FULL, inside, inside) if inside == outside else (side, inside, outside)


def full(colour):
    return FULL, colour, colour


def mirrored(cells):
    """The same seen from the other side."""
    result = Cells()
    for (x, y), (glyph, fg, bg) in cells.items():
        result.part = cells.owners[x, y]
        result[-x, y] = MIRRORED.get(glyph, glyph), fg, bg
    return result


def moved(cells, down, without=()):
    """Lower by some rows, and without some of the rows, which lets what is above sink."""
    result = Cells()
    for (x, y), cell in cells.items():
        if y not in without:
            result.part = cells.owners[x, y]
            result[x, y + down + sum(row > y for row in without) - len(without)] = cell
    return result


def raised(glyph, by):
    """The digit of a sheet for a number that is higher. After 9 comes A."""
    return ord(np.base_repr(int(chr(glyph), 36) + by, 36))


def higher(layers, above):
    """The two layers of measures with more rows above the head, which reflections have below."""
    height = layers[0].shape[1] // ANGLES
    shape = layers[0].shape[0], (height + above) * ANGLES
    corner, digits = (np.full(shape, layer[-1, -1], CELL) for layer in layers)
    corner[:3, :3] = layers[0][:3, :3]
    corner[1, 1]["glyph"] = raised(corner[1, 1]["glyph"], 2 * above)
    for y in range(shape[1]):
        row = y % (height + above) - above
        digits[:, y] = layers[1][0, max(row, 0)]
        digits[:, y]["glyph"] = raised(digits[0, y]["glyph"], max(-row, 0))
    return [corner, digits]


def sheet(model, frames, crown, draw, width=None, headroom=0):
    """A sheet with the measures of `model`, drawn by `draw(angle, frame, is_reflection)`, and the
    parts that own its cells. With a `width` its frames are wider by as much on both sides. There
    are at least `headroom` rows above the crown."""
    row, columns = crown
    result = [layer.copy() for layer in ski.read(model)[1][:2]]
    if headroom > row:
        result, row = higher(result, headroom - row), headroom
    own, height = result[0].shape[0] // (2 * frames), result[0].shape[1] // ANGLES
    more = ((width or own) - own) // 2
    if more:
        wide = [np.repeat(layer[-1:], 2 * more * 2 * frames, axis=0) for layer in result]
        result = [np.concatenate(layers) for layers in zip(result, wide)]
    width, shape = own + 2 * more, result[0].shape
    picture = np.full(shape, np.array((32, BLACK, MAGENTA), CELL))
    owners = np.full(shape, ".")
    for column in range(2 * frames):
        is_reflection = column >= frames
        for angle in range(ANGLES):
            cells = draw(angle, column % frames, is_reflection)
            for (x, y), cell in cells.items():
                owner = cells.owners[x, y]
                x, y = x + columns[angle] + more, y + row
                if not (0 <= x < width and 0 <= y < height):
                    raise ValueError(f"{(x, y)} is outside of a frame, angle {angle}")
                glyph, fg, bg = cell
                if is_reflection:
                    y, glyph = height - 1 - y, FLIPPED.get(glyph, glyph)
                at = column * width + x, angle * height + y
                picture[at], owners[at] = (glyph, fg, bg), owner
    return result + [picture], owners


def on_skis(drawn, anims, gear):
    """Puts the layers of skis and poles below a body. Small letters: the other half of a cell of
    the body shows them."""
    body, owned = drawn
    result = ski.on_skis(body, gear)
    count = 2 * sum(anims)
    shape = result[2].shape
    width, height = shape[0] // count, shape[1] // ANGLES
    own = [n // d for n, d in zip(owned.shape, (count, ANGLES))]
    owners = np.full(shape, ".")
    left = (width - own[0]) // 2
    for x, y in np.argwhere((result[2]["bg"] != MAGENTA).any(-1)):
        column, angle = x // width, y // height
        is_reflection = column >= count // 2
        # Frames stand on the same ground; those of reflections hang from it.
        near = [0 if is_reflection else height - h for h in (own[1], ski.HEIGHT)]
        at = x % width - left, y % height - near[0]
        owner = "."
        if 0 <= at[0] < own[0] and 0 <= at[1] < own[1]:
            place = column * own[0] + at[0], angle * own[1] + at[1]
            owner = owned[place]
            if owner != "." and body[2][place] != result[2][x, y]:
                owner = owner.lower()
        if owner == ".":
            row = y % height - near[1]
            has_pole = (gear[3][x, angle * ski.HEIGHT + row]["bg"] != MAGENTA).any()
            owner = "P" if has_pole else "K"
        owners[x, y] = owner
    return result, owners


def contract(sheets, files, parts):
    """Raw coordinates of every cell with its owner, for a review of these new sheets."""
    entries = {}
    for name, (layers, owners) in sheets.items():
        columns = 2 * sum(ski.animations(layers))
        width, height = owners.shape[0] // columns, owners.shape[1] // ANGLES
        frames = {}
        for angle in range(ANGLES):
            for column in range(columns):
                part = owners[column * width:(column + 1) * width,
                              angle * height:(angle + 1) * height]
                frames[f"{angle},{column}"] = ["".join(row) for row in part.T]
        assert ((owners == ".") == (layers[2]["bg"] == MAGENTA).all(-1)).all(), name
        entries[name] = {
            "sha256": hashlib.sha256(files[f"{name}.xp"]).hexdigest(),
            "sha256_unpacked": hashlib.sha256(gzip.decompress(files[f"{name}.xp"])).hexdigest(),
            "frame": [width, height], "columns": columns, "first_reflection": columns // 2,
            "layers": {"L0": "metadata: digits and key colour", "L1": "metadata: heights",
                       "L2": "seed_l2_base_accumulator"},
            "owners": frames,
        }
    return {"state": "new work, not reviewed, not frozen", "parts": parts,
            "address": "owners['angle,atlas frame'][local y][local x]; a small letter also shows a "
                       "ski or pole in its other half; '.' is empty", "sheets": entries}


class Gear:
    """Places of the gear that the adventurer wears, and where it goes on a figure."""

    def __init__(self, sprites):
        self.sprites = sprites
        self.families = json.loads((sprites / "gear/gear.json").read_text("utf8"))["families"]

    def crown(self, family):
        crown = self.families[family]["crown"]
        return crown["row"], crown["columns"]

    def canvas(self, family):
        """The sheet with the measures for a figure, and where its row 0 is. Without a row above
        the head the measures are those of the sheets with a helmet, which have one more."""
        row, columns = self.crown(family)
        name = self.body(family) if row >= LIFT else f"gear/{family}/helmet"
        return self.sprites / f"{name}.xp", (max(row - LIFT, 0), columns)

    def frames(self, family, item):
        """For each angle and frame: places from the crown with their cells."""
        layers = ski.read(self.sprites / f"gear/{family}/{item}.xp")[1]
        frames = sum(ski.animations(layers))
        width, height = (n // d for n, d in zip(layers[0].shape, (2 * frames, ANGLES)))
        row, columns = self.crown(family)
        body = ski.read(self.sprites / f"{self.body(family)}.xp")[1]
        own = [n // d for n, d in zip(body[0].shape, (2 * frames, ANGLES))]
        left, above = (width - own[0]) // 2, height - own[1]
        found = {}
        for angle in range(ANGLES):
            for frame in range(frames):
                part = layers[2][frame * width:(frame + 1) * width,
                                 angle * height:(angle + 1) * height]
                places = np.argwhere((part["bg"] != MAGENTA).any(-1))
                found[angle, frame] = {
                    (int(x) - left - columns[angle], int(y) - above - row): part[x, y]
                    for x, y in places}
        return found

    @staticmethod
    def body(family):
        return {"stand": "player-0000", "death": "plydie-0000"}.get(
            family, f"skins/adventurer/{family}")

    def sword(self, family, hand):
        """Steps to the side by angle and frame, and where the handle is then. It is black."""
        steps, grips = {}, {}
        for key, places in self.frames(family, "sword").items():
            handles = [at for at, cell in places.items()
                       if not cell["fg"].any() and int(cell["glyph"]) in (LEFT, LOWER)]
            if not handles:
                continue
            x, y = max(handles, key=lambda at: at[1])
            is_ahead = abs(x) < 2 and y >= 4 - LIFT
            to = x if is_ahead or x == 0 else hand(key[0], x > 0)
            steps[key], grips[key] = to - x, (to, y + LIFT)
        return steps, grips
