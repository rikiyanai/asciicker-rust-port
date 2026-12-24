#!/usr/bin/env python3
"""Builds the action sheets of the skins Wallace and Dracula.

    python engine-port/scripts/skins/wallace_dracula.py            write the sheets
    python engine-port/scripts/skins/wallace_dracula.py --check    compare them with what is on disk

Every sheet holds only the body, in the geometry of the adventurer's sheet it stands beside:
layers 0 and 1 (layout, anchors, heights) are copies of the model's. Head, chest and clothes are
the cells of the character's approved idle sheet for the angle the model turns to in that frame;
hands, legs and feet stand where the model has them. Wallace's death is drawn by hand in `DEATH`.
Pictures are drawn in half cells: two by two "pixels" to a cell, of which a cell can show any
two colours that lie side by side or one above the other.
"""

import argparse
import gzip
import hashlib
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SPRITES = ROOT / "assets" / "sprites"
OUT = SPRITES / "skins"

KEY = (255, 255, 85)
MAGENTA = (255, 0, 255)
EMPTY = (32, (0, 0, 0), MAGENTA)
LOWER, LEFT, RIGHT, UPPER, FULL = 220, 221, 222, 223, 219

APPROVED = {
    "wallace": "2026-08-12-030327-wallace",
    "dracula": "2026-10-08-dracula-body",
}
APPROVED_SHA256 = {
    "2026-08-12-030327-wallace": "0e2bd7823d3aab79007df8a1c6c58150b5bb3c7718a75ce0ae9df27e88adbc3a",
    "2026-10-08-dracula-body": "b3127c8dbc156a6acba65f9ecf82a2c323ff6e7ded76e51192fa35c1f9926205",
    "2026-10-08-dracula-plydie": "5a60cf64d1a7a838efedbd5dfe30dd0da89954333f7ce09f427883422c6f3206",
}


# ------------------------------------------------------------------------------- XP files
class Sheet:
    def __init__(self, layers):
        self.layers = layers
        first = layers[0]
        self.width, self.height = len(first[0]), len(first)
        self.angles = digit(first[0][0][0])
        self.anims = []
        for x in range(1, self.width):
            length = digit(first[0][x][0])
            if length <= 0:
                break
            self.anims.append(length)
        self.length = sum(self.anims)
        self.fw = self.width // (2 * self.length)
        self.fh = self.height // self.angles

    @classmethod
    def load(cls, path):
        data = gzip.decompress(Path(path).read_bytes())
        count = struct.unpack_from("<i", data, 4)[0]
        at, layers = 8, []
        for _ in range(count):
            width, height = struct.unpack_from("<ii", data, at)
            at += 8
            rows = [[None] * width for _ in range(height)]
            for x in range(width):
                for y in range(height):
                    glyph, *c = struct.unpack_from("<I6B", data, at)
                    rows[y][x] = (glyph, tuple(c[:3]), tuple(c[3:]))
                    at += 10
            layers.append(rows)
        assert at == len(data), path
        return cls(layers)

    def to_bytes(self):
        out = bytearray(struct.pack("<ii", -1, len(self.layers)))
        for rows in self.layers:
            out += struct.pack("<ii", self.width, self.height)
            for x in range(self.width):
                for y in range(self.height):
                    glyph, fg, bg = rows[y][x]
                    out += struct.pack("<I6B", glyph, *fg, *bg)
        return bytes(out)

    def cell(self, layer, angle, column, x, y):
        return self.layers[layer][angle * self.fh + y][column * self.fw + x]


def digit(glyph):
    text = chr(glyph) if glyph < 128 else ""
    return int(text, 36) if text.isalnum() else -1


def quarters(cell):
    """The colours of the four pixels of a cell, or None if it shows a character."""
    glyph, fg, bg = cell
    if bg == MAGENTA:
        return [None] * 4
    fg, bg = (None if c == KEY else c for c in (fg, bg))
    pattern = {LOWER: "bbff", UPPER: "ffbb", LEFT: "fbfb", RIGHT: "bfbf", FULL: "ffff", 32: "bbbb", 0: "bbbb"}
    if glyph not in pattern:
        return None
    return [fg if p == "f" else bg for p in pattern[glyph]]


# ------------------------------------------------------------------------------- the model
LETTERS = {
    (255, 85, 85): "s",  # skin
    (170, 0, 170): "P",  # shirt
    (85, 85, 255): "b",  # trousers, lit
    (0, 0, 170): "B",  # trousers
    (170, 85, 0): "n",  # shoe
    (0, 0, 0): "#",  # hair, soles, hilt; outline of mounts
}
MODELS = {
    # family: (model, layer of the body, layer of the mount)
    "attack": ("attack-0001", 2, None),
    "wolf-rider": ("wolfie-0000", 3, 2),
    "wolf-attack-rider": ("wolack-0001", 3, 2),
    "bee-rider": ("bigbee-0000", 3, 2),
    "death": ("plydie-0000", 2, None),
}


def letters(sheet, layer, angle, column):
    """The picture as letters per pixel, '.' where it is transparent, and the characters in it."""
    grid = [["."] * (2 * sheet.fw) for _ in range(2 * sheet.fh)]
    characters = {}
    for y in range(sheet.fh):
        for x in range(sheet.fw):
            cell = sheet.cell(layer, angle, column, x, y)
            colours = quarters(cell)
            if colours is None:
                characters[x, y] = cell[0]
                colours = [None if cell[2] == KEY else cell[2]] * 4
            for i, colour in enumerate(colours):
                if colour is not None:
                    grid[2 * y + i // 2][2 * x + i % 2] = LETTERS.get(colour, "?")
    return grid, characters


# Hilts of the rider's sword that cannot be told from the outline of the wolf.
HIDDEN_HILTS = {(6, 3): [(8, 10), (8, 11)], (6, 4): [(8, 10), (8, 11)]}


class Pose:
    """What the adventurer does in one upright frame."""

    def __init__(self, family, angle, frame, is_reflection=False):
        name, layer, mount = MODELS[family]
        self.swings = "attack" in family
        if self.swings:
            frame = min(frame, 9 - frame)  # the blow is drawn back through the same frames
        self.angle, self.frame = angle, frame
        self.is_flying = family == "bee-rider"
        sheet = model(name)
        self.grid, self.characters = letters(sheet, layer, angle, frame + is_reflection * sheet.length)
        if is_reflection:
            self.grid.reverse()
            self.characters = {(x, sheet.fh - 1 - y): c for (x, y), c in self.characters.items()}
        self.mount = self.mount_characters = None
        if mount is not None:
            # Two frames of the wolf's attack have the wolf on the layer of the rider.
            standing = 0 if family == "wolf-attack-rider" else frame
            self.mount, self.mount_characters = letters(sheet, mount, angle, standing)
        # The head: two dark pixels in the lower half of a cell, dark or skin on both sides below.
        for y in range(1, len(self.grid) - 2, 2):
            row, below = self.grid[y], self.grid[y + 1]
            at = [
                x
                for x in range(0, len(row), 2)
                if row[x : x + 2] == ["#", "#"]
                and x
                and below[x - 1] in "s#"
                and (below[x] == "s" or below[x : x + 2] == ["#", "#"])
                and below[x + 2] in "s#"
            ]
            if at:
                self.hx, self.hy = at[0] // 2, y // 2 + 1
                break
        eyes = self.characters.get((self.hx, self.hy))
        left, right = (self.at(2 * self.hx + d, 2 * self.hy) == "s" for d in (-1, 2))
        if eyes == 34:
            self.view = 7 if left else 1 if right else 0
        elif eyes is not None:
            self.view = 6 if left else 2
        else:
            self.view = 5 if left else 3 if right else 4

    def at(self, x, y):
        return self.grid[y][x] if 0 <= y < len(self.grid) and 0 <= x < len(self.grid[0]) else "."

    def legs(self):
        """Pixels of trousers and shoes ('b', 'n') and of soles ('#')."""
        found = {}
        for y in range(2 * self.hy + 8, len(self.grid)):
            for x in range(len(self.grid[0])):
                letter = self.at(x, y)
                if letter in "bBn":
                    found[x, y] = "n" if letter == "n" else "b"
        for _ in range(2 if self.angle or not self.mount else 0):
            for y in range(2 * self.hy + 11, min(2 * self.hy + 14, len(self.grid))):
                for x in range(len(self.grid[0])):
                    if self.at(x, y) == "#" and any(
                        found.get(p) == "n" or (p[1] < y and p in found)
                        for p in ((x, y - 1), (x - 1, y), (x + 1, y))
                    ):
                        found[x, y] = "#"
        return found

    def hilt(self):
        """The two pixels of the black hilt, which covers the fingers of the weapon hand."""
        if not self.swings:
            return []
        if (self.angle, self.frame) in HIDDEN_HILTS and self.mount:
            return HIDDEN_HILTS[self.angle, self.frame]
        skin = [(x, y) for y in range(2 * self.hy + 4, 2 * self.hy + 9) for x in range(len(self.grid[0])) if self.at(x, y) == "s"]
        best, nearest = [], 4
        for y in range(2 * self.hy + 2, 2 * self.hy + 10):
            for x in range(len(self.grid[0])):
                pair = [(x, y), (x + 1, y)] if y % 2 else [(x, y), (x, y + 1)]
                if x % 2 and y % 2:
                    continue
                if any(self.at(*p) != "#" or self.is_hair(*p) or (self.mount and self.mount[p[1]][p[0]] == "#") for p in pair):
                    continue
                distance = min((max(abs(x - sx), abs(y - sy)) for x, y in pair for sx, sy in skin), default=9)
                if distance < nearest:
                    best, nearest = pair, distance
        return best

    def is_hair(self, x, y):
        return x // 2 == self.hx and y == 2 * self.hy + 2

    def arms(self):
        """Pixels of bare skin beside and below the shoulders: weapon arm, other arm."""
        hilt = self.hilt()
        weapon, other = [], []
        for y in range(2 * self.hy + 4, 2 * self.hy + 9):
            for x in range(len(self.grid[0])):
                if self.at(x, y) != "s" or (y < 2 * self.hy + 5 and x // 2 == self.hx):
                    continue
                is_near = any(abs(x - hx) <= 2 and abs(y - hy) <= 1 for hx, hy in hilt)
                (weapon if is_near else other).append((x, y))
        return weapon, other


_MODELS = {}


def model(name):
    if name not in _MODELS:
        _MODELS[name] = Sheet.load(SPRITES / f"{name}.xp")
    return _MODELS[name]


# ------------------------------------------------------------------------------- drawing
class Canvas:
    def __init__(self, fw, fh):
        self.fw, self.fh = fw, fh
        self.pixels = {}
        self.stamps = {}

    def dot(self, x, y, colour):
        if not (0 <= x < 2 * self.fw and 0 <= y < 2 * self.fh):
            raise ValueError(f"pixel {x},{y} is outside of the frame")
        self.stamps.pop((x // 2, y // 2), None)
        if colour is None:
            self.pixels.pop((x, y), None)
        else:
            self.pixels[x, y] = colour

    def box(self, x, y, width, height, colour):
        for dy in range(height):
            for dx in range(width):
                self.dot(x + dx, y + dy, colour)

    def put(self, x, y, cell):
        """Places a cell; one without a character can be drawn over by pixels later."""
        colours = quarters(cell)
        if colours is None:
            self.box(2 * x, 2 * y, 2, 2, None)
            self.stamps[x, y] = cell
        else:
            for i, colour in enumerate(colours):
                self.dot(2 * x + i % 2, 2 * y + i // 2, colour)

    def is_free(self, x, y):
        return (x, y) not in self.pixels and (x // 2, y // 2) not in self.stamps

    def cells(self, where):
        out = {}
        for y in range(self.fh):
            for x in range(self.fw):
                if (x, y) in self.stamps:
                    out[x, y] = self.stamps[x, y]
                    continue
                four = [self.pixels.get((2 * x + i % 2, 2 * y + i // 2)) for i in range(4)]
                out[x, y] = encode(four, f"{where} cell {x},{y}")
        return out


def encode(four, where):
    tl, tr, bl, br = four
    if tl == tr == bl == br:
        return EMPTY if tl is None else (FULL, tl, tl)
    if tl == tr and bl == br:
        return (LOWER, bl, tl or KEY) if bl else (UPPER, tl, KEY)
    if tl == bl and tr == br:
        return (LEFT, tl, tr or KEY) if tl else (RIGHT, tr, KEY)
    raise ValueError(f"{where}: no character shows {four}")


GREEN, SHADE = (0, 102, 0), (0, 68, 0)
BROWN, BLACK, CREAM = (170, 85, 0), (0, 0, 0), (255, 228, 181)
CAPE, TUNIC, LINING = (51, 0, 51), (153, 0, 153), (204, 0, 0)
SLEEVE, PALE, SHOE = (102, 51, 153), (204, 204, 255), (153, 51, 0)


def approved_cell(skin, view, x, y):
    """A cell of the approved sheet, standing still."""
    return model(APPROVED[skin]).cell(2, view, 0, x, y)


# ------------------------------------------------------------------------------- Wallace
def draw_wallace(canvas, pose):
    hx, hy = pose.hx, pose.hy
    # Trousers and shoes first; the vest covers their top.
    for (x, y), part in pose.legs().items():
        canvas.dot(x, y, BLACK if part == "#" else BROWN)
    canvas.box(2 * hx - 2, 2 * hy + 8, 6, 2, None)
    if pose.mount and pose.view in (2, 6):
        canvas.box(2 * hx + (2 if pose.view == 2 else -1), 2 * hy + 8, 1, 2, BROWN)  # the knee
    chest, waist = 2 * hy + 4, 2 * hy + 6
    for dy in range(5):
        canvas.put(hx, hy + dy, approved_cell("wallace", pose.view, 3, 1 + dy))
    weapon, other = pose.arms()
    for x in range(2 * canvas.fw):
        if x // 2 != hx and pose.at(x, chest + 1) == "P":
            canvas.dot(x, chest, GREEN)
            canvas.dot(x, chest + 1, SHADE if pose.at(x ^ 1, chest + 1) == "P" else GREEN)
    for x, y in weapon + other:
        if x // 2 != hx:
            canvas.dot(x, y, CREAM)
        elif (x, y) in weapon and x % 2 and y >= waist and (x + 1, y) in pose.hilt():
            canvas.box(x - 1, waist, 2, 2, GREEN)
            canvas.box(x, waist, 1, 2, CREAM)
    hilt = pose.hilt()
    if hilt and hilt[0][1] == hilt[1][1]:
        canvas.box(*hilt[0], 2, 1, CREAM)
        wrists = {(x // 2, y // 2) for x, y in weapon if x // 2 != hx and hilt[0][0] == x + 2}
        for x, y in weapon + other:
            if x % 2 == 0 and (x // 2, y // 2) in wrists:
                canvas.dot(x + 1, y, CREAM)  # the wrist reaches to the hilt
    elif hilt and hilt[0][0] // 2 == hx:
        canvas.box(2 * hx, waist, 2, 2, GREEN)
        canvas.box(*hilt[0], 1, 2, CREAM)
    elif hilt:
        for x, y in weapon:
            if x // 2 != hx:
                canvas.box(x, waist, 1, 2, GREEN)
        canvas.put(hilt[0][0] // 2, hilt[0][1] // 2, (FULL, CREAM, CREAM))


# ------------------------------------------------------------------------------- Dracula
def draw_dracula(canvas, pose):
    hx, hy = pose.hx, pose.hy
    legs = pose.legs()
    left, right = 2 * hx - 2, 2 * hx + 4
    for (x, y), part in legs.items():
        canvas.dot(x, y, {"#": BLACK, "n": SHOE, "b": CAPE}[part])
    for dy in range(-1, 5):
        for dx in (-1, 0, 1):
            cell = approved_cell("dracula", pose.view, 3 + dx, 1 + dy)
            colours = quarters(cell)
            if dx and colours and PALE in colours:
                cell = (LEFT if dx > 0 else RIGHT, CAPE, KEY)  # the hand of the idle picture
            canvas.put(hx + dx, hy + dy, cell)
    # The cloak closes over the legs down to the hem.
    hem = max((y for (x, y), part in legs.items() if part == "b"), default=2 * hy + 9)
    for y in range(2 * hy + 10, hem + 1):
        for x in range(left, right):
            if canvas.is_free(x, y):
                canvas.dot(x, y, CAPE)
    chest, waist = 2 * hy + 4, 2 * hy + 6
    hilt = pose.hilt()
    is_front = pose.view not in (3, 4, 5)
    weapon, other = pose.arms()
    for x in range(2 * canvas.fw):
        if pose.at(x, chest + 1) == "P" and not left <= x < right:
            canvas.box(x, chest, 1, 2, SLEEVE)
    for cell in {(x // 2, y // 2) for x, y in other if x // 2 != hx}:
        canvas.put(*cell, (LOWER, PALE, SLEEVE))
    for cell in {(x // 2, y // 2) for x, y in weapon if x // 2 != hx}:
        canvas.put(*cell, (FULL, SLEEVE, SLEEVE))
    if hilt:
        gx, gy = hilt[0][0] // 2, hilt[0][1] // 2
        side = (gx > hx) - (gx < hx)
        if hilt[0][1] == hilt[1][1]:
            # The hilt lies across: the hand is below it, and the arm goes on to the shoulder.
            canvas.box(hilt[0][0], hilt[0][1], 2, 1, PALE)
            canvas.put(gx, gy + 1, (LOWER, SLEEVE, PALE))
            for x in range(gx - side, hx, -side):
                canvas.put(x, gy + 1, (FULL, SLEEVE, SLEEVE))
            if gy < hy + 2:
                # The cape hangs from the raised arm.
                canvas.put(hx + side, hy + 3, (RIGHT if side > 0 else LEFT, LINING if is_front else CAPE, CAPE))
                if gx != hx + side:
                    canvas.put(gx, hy + 3, (UPPER, CAPE, KEY))
        else:
            if side:
                canvas.put(gx, gy, (FULL, SLEEVE, SLEEVE))
            else:
                canvas.put(gx, gy, (FULL, TUNIC, TUNIC))
            for x, y in hilt:
                canvas.dot(x, y, PALE)
            if any(x // 2 == hx for x, _ in weapon):
                canvas.put(hx, hy + 3, (RIGHT if side > 0 else LEFT, SLEEVE, TUNIC))
    if pose.mount:
        stream_cape(canvas, pose)
    elif pose.swings and pose.frame in (2, 3, 4):
        # The hem flies out on the side away from the sword.
        side = -TRAILING[pose.angle][pose.frame - 2]
        x = hx + 2 * side
        inner = LEFT if side > 0 else RIGHT
        if pose.frame == 2:
            canvas.put(x, hy + 5, (inner, CAPE, KEY))
        else:
            canvas.put(x, hy + 5, (FULL, CAPE, CAPE))
        if pose.frame == 3 and canvas.is_free(2 * x, 2 * hy + 8):
            canvas.put(x, hy + 4, (inner, CAPE, KEY))


def stream_cape(canvas, pose):
    """The cape of a rider: it lies on the back of the mount and lifts while that runs."""
    side = (0, -1, -1, -1, 0, 1, 1, 1)[pose.angle]
    if pose.is_flying and pose.angle in (1, 7):
        side = 0  # behind the wings
    if pose.angle == 4 and not pose.is_flying:
        side = (0, 1, 1, -1, -1, 1, 1, -1, -1)[pose.frame]
    if not side:
        return
    x = pose.hx + 2 * side
    inner = LEFT if side > 0 else RIGHT
    waist = pose.hy + 3
    if pose.is_flying:
        lifted = (2, 3, 2)[pose.frame]
        shape = {(x, waist + 1): (inner, CAPE, KEY)} if lifted == 2 else {(x, waist + 1): (UPPER, CAPE, KEY)}
    else:
        phase = (0, 0, 1, 2, 1)[pose.frame] if pose.swings else (0, 1, 1, 2, 2, 1, 1, 2, 2)[pose.frame]
        shape = [
            {(x, waist + 1): (inner, CAPE, KEY), (x, waist + 2): (FULL, CAPE, CAPE)},
            {(x, waist + 1): (LOWER, CAPE, KEY), (x, waist + 2): (FULL, CAPE, CAPE), (x + side, waist + 2): (inner, CAPE, KEY)},
            {(x, waist + 1): (FULL, CAPE, CAPE), (x, waist + 2): (inner, CAPE, KEY), (x + side, waist + 1): (LOWER, CAPE, KEY)},
        ][phase]
        if pose.angle == 4:
            shape = {(x, waist + 2): (inner, CAPE, KEY)}
    for (cx, cy), cell in shape.items():
        if canvas.is_free(2 * cx, 2 * cy) and canvas.is_free(2 * cx + 1, 2 * cy + 1):
            canvas.put(cx, cy, cell)


# On which side the sword is in the frames 2 to 4 of a swing, per angle: -1 left, 1 right.
TRAILING = ((-1, -1, 1), (-1, 1, 1), (1, 1, 1), (1, 1, -1), (1, -1, -1), (1, -1, -1), (-1, -1, -1), (-1, -1, -1))


# ------------------------------------------------------------------------------- sheets
DRAW = {"wallace": draw_wallace, "dracula": draw_dracula}
UPRIGHT = ("attack", "wolf-rider", "wolf-attack-rider", "bee-rider")


def hide_behind_mount(canvas, pose):
    """Takes away what the mount covers: where the model shows the mount and not its rider."""
    if pose.mount is None or 2 <= pose.angle <= 6:
        return
    legs = pose.legs()
    for cy in range(canvas.fh):
        for cx in range(canvas.fw):
            spots = [(2 * cx + i % 2, 2 * cy + i // 2) for i in range(4)]
            covered = [
                p
                for p in spots
                if pose.mount[p[1]][p[0]] != "." and pose.at(*p) not in "sPbBn" and p not in legs
            ]
            if pose.angle and is_behind_neck(pose, cx):
                continue
            if (cx, cy) in canvas.stamps:
                if len(covered) > 2:
                    canvas.put(cx, cy, EMPTY)
                continue
            for p in covered:
                canvas.dot(*p, None)
            tidy(canvas, spots)


def is_behind_neck(pose, cx):
    """The side of the rider where the cape lies over the back of the mount."""
    return cx < pose.hx - 1 if pose.angle == 1 else cx > pose.hx + 1


def tidy(canvas, spots):
    """What is left of a cell must be a half or all of it."""
    left = {p: canvas.pixels[p] for p in spots if p in canvas.pixels}
    if len(left) == 1:
        canvas.dot(*next(iter(left)), None)
    elif len(left) == 2:
        colour = left[max(left)]
        for p in left:
            canvas.dot(*p, colour)
    elif len(left) == 3:
        gap = next(p for p in spots if p not in left)
        canvas.dot(*gap, left[gap[0] ^ 1, gap[1]])


def upright_frame(skin, family, angle, frame):
    sheet = model(MODELS[family][0])
    pose = Pose(family, angle, frame)
    canvas = Canvas(sheet.fw, sheet.fh)
    DRAW[skin](canvas, pose)
    hide_behind_mount(canvas, pose)
    return canvas.cells(f"{skin} {family} angle {angle} frame {frame}")


def flip_table():
    """How the approved sheets turn characters over in their reflections."""
    table = {}
    for name in APPROVED.values():
        sheet = model(name)
        for angle in range(sheet.angles):
            for column in range(sheet.length):
                for y in range(sheet.fh):
                    for x in range(sheet.fw):
                        glyph = sheet.cell(2, angle, column, x, y)[0]
                        below = sheet.cell(2, angle, column + sheet.length, x, sheet.fh - 1 - y)[0]
                        assert table.setdefault(glyph, below) == below, (name, glyph, below)
    return table


# ------------------------------------------------------------------------------- Wallace's death
# Cells per row, from the column given first: one letter fills a cell, two are its upper and
# lower half, a|b its left and right half, "-" is empty, "@" a character.
# Seen from the angles 0 to 4; 5 to 7 are 3 to 1 mirrored. Frame 0 lies, frame 4 stands.
INKS = {"c": CREAM, "G": GREEN, "D": SHADE, "b": BROWN, "k": BLACK, ".": None}
TIE = ((170, 0, 0), (255, 255, 255))
CHARACTERS = {
    "@E": (236, BLACK, CREAM),  # eyes
    "@o": (111, BLACK, CREAM),  # an eye from the side
    "@M": (118, BLACK, CREAM),  # mouth
    "@W": (94, BLACK, CREAM),  # mouth, upside down
    "@L": (192, BLACK, CREAM),  # mouth from the side
    "@R": (218, BLACK, CREAM),  # the same upside down
    "@X": (88, BLACK, CREAM),  # dead eyes
    "@H": (240, BLACK, CREAM),  # open hand
    "@T": (31, *TIE),
    "@>": (16, *TIE),
    "@A": (30, *TIE),
}
MIRRORED = {16: 17, 192: 217, 218: 191, LEFT: RIGHT, RIGHT: LEFT}
DEATH = {
    # (angle, frame): (picture, reflection)
    (0, 0): (
        {5: "5 c", 6: "5 @W", 7: "3 @H GD @T GD @H", 8: "4 .b Gb .b", 9: "4 bk - bk"},
        {1: "5 .c", 2: "5 c", 3: "3 @H GD G GD @H", 4: "4 b Db b", 5: "4 bk - bk"},
    ),
    (0, 1): (
        {5: "5 @E", 6: "5 @M", 7: "4 GD @T GD", 8: "3 .|c b GD b c|.", 9: "4 bk b. bk"},
        {3: "3 .|c GD GD GD c|.", 4: "4 b @E b", 5: "4 bk c. bk"},
    ),
    (0, 2): (
        {3: "5 @E", 4: "5 @M", 5: "4 GD @T GD", 6: "3 .|c - GD - c|.", 7: "4 .b b .b", 8: "4 b - b", 9: "4 k. - k."},
        {3: "4 b b b", 4: "3 .|c kb DG kb c|.", 5: "4 DG @T DG", 6: "5 @W", 7: "5 @E"},
    ),
    (0, 3): (
        None,
        {3: "4 .k - .k", 4: "4 b b b", 5: "3 .|c - DG - c|.", 6: "4 DG @T DG", 7: "5 @W", 8: "5 @E"},
    ),
    (1, 0): (
        {5: "3 @X c cG", 6: "4 @> GD Gb .b", 7: "3 @H GD D. b b b k|.", 8: "6 b. b k|."},
        {1: "3 c c cG", 2: "4 G GD Gb .b", 3: "3 @H GD D. b b b k|.", 4: "6 b. b k|."},
    ),
    (1, 1): (
        {4: "4 @E", 5: "4 @M", 6: "3 GD @T GD .c", 7: "3 .|c GD b b b b k|.", 8: "4 b. b. b. b k|."},
        {3: "4 GD .b .b .b", 4: "3 DG @T b b b b k|.", 5: "3 c. @W - b. b k|.", 6: "4 @E"},
    ),
    (1, 2): (
        {3: "4 @E", 4: "4 @M", 5: "3 GD @T G|.", 6: "2 .|c - GD", 7: "4 b b b b bk", 8: "5 b. bk"},
        {2: "5 .b kb", 3: "4 b b b b kb", 4: "2 .|c - DG", 5: "3 DG @T G|.", 6: "4 @W", 7: "4 @E"},
    ),
    (1, 3): (
        {2: "5 @E", 3: "5 @M", 4: "4 GD @T G|.", 5: "3 .|c - GD .|c", 6: "5 b b b|.", 7: "5 b - bk", 8: "5 bk"},
        {2: "5 kb - .k", 3: "5 b .b b", 4: "5 b b", 5: "3 .|c - DG .|c", 6: "4 DG @T G|.", 7: "5 @W", 8: "5 @E"},
    ),
    (2, 0): (
        {6: "5 .c - - - k|.", 7: "2 @X @L @> G G|D b b k|.", 8: "5 Gc"},
        {2: "5 .c - - - k|.", 3: "2 @X @R @> G G|D b b k|.", 4: "5 Gc"},
    ),
    (2, 1): (
        {5: "3 @o", 6: "3 @L .G .c - - - k|.", 7: "3 @> G G|D b b b k|.", 8: "3 G. c."},
        {2: "9 k|.", 3: "3 @> G G|D b b b k|.", 4: "3 @R G. c.", 5: "3 @o"},
    ),
    (2, 2): (
        {3: "4 @o", 4: "4 @L", 5: "4 @T", 6: "3 .|G G|D .c - - k|.", 7: "3 .|c b b b b k|."},
        {2: "8 k|.", 3: "3 .|c b b b b k|.", 4: "3 .|G G|D c.", 5: "4 @T", 6: "4 @R", 7: "4 @o"},
    ),
    (2, 3): (
        {2: "5 @o", 3: "5 @L", 4: "5 @T G|.", 5: "5 G|D .c", 6: "5 b b", 7: "6 bk .k"},
        {3: "6 kb k.", 4: "5 b b", 5: "5 G|D c.", 6: "5 @T G|.", 7: "5 @R", 8: "5 @o"},
    ),
    (3, 0): (
        {5: "7 .k", 6: "7 b", 7: "3 c. .G - .G b b k|.", 8: "3 @X c @> GD b.", 9: "5 Gc"},
        {1: "7 .k", 2: "7 b", 3: "3 c. .G - .G b b k|.", 4: "3 c c G GD b.", 5: "5 Gc"},
    ),
    (3, 1): (
        {5: "7 .k", 6: "3 c - - - b", 7: "3 c G GD b b b k|.", 8: "4 Gc - b."},
        {2: "7 .k", 3: "6 .b b b k|.", 4: "4 .G G b b.", 5: "3 c GD c.", 6: "3 c"},
    ),
    (3, 2): (
        {3: "4 c", 4: "4 c", 5: "3 GD G G|.", 6: "2 .|c - GD .|c kb", 7: "4 b b b b b|k"},
        {2: "6 kb", 3: "4 b b b b b|k", 4: "2 .|c - DG .|c", 5: "3 DG G G|.", 6: "4 c", 7: "4 c"},
    ),
    (3, 3): (
        {2: "5 c", 3: "5 c", 4: "4 GD G G|.", 5: "3 .|c - GD .|c", 6: "5 b b", 7: "5 bk - bk"},
        {2: "6 .b kb", 3: "6 b", 4: "5 b b", 5: "3 .|c - DG .|c", 6: "4 DG G G|.", 7: "5 c", 8: "5 c"},
    ),
    (4, 0): (
        {4: "4 .k - .k", 5: "4 b - b", 6: "4 b. bG b.", 7: "3 @H GD G GD @H", 8: "5 c", 9: "5 c."},
        {1: "4 kb - kb", 2: "4 b bG b", 3: "3 @H GD G GD @H", 4: "5 c", 5: "5 c."},
    ),
    (4, 1): (
        {4: "4 .k - .k", 5: "4 b - b", 6: "3 .|c b bc b c|.", 7: "4 GD c GD", 8: "5 GD"},
        {1: "4 kb - kb", 2: "4 b b. b", 3: "3 .|c DG D DG c|.", 4: "5 G", 5: "5 c", 6: "5 c"},
    ),
    (4, 2): (
        {4: "5 c", 5: "5 c", 6: "4 GD G GD", 7: "3 .|c - GD - c|.", 8: "4 b. b. b."},
        None,
    ),
    (4, 3): (
        {2: "5 c", 3: "5 c", 4: "4 GD G GD", 5: "3 .|c - GD - c|.", 6: "5 b", 7: "4 bk - bk"},
        None,
    ),
}


def read_cells(rows):
    cells = {}
    for y, text in rows.items():
        first, *names = text.split()
        for x, name in enumerate(names, int(first)):
            if name.startswith("@"):
                cells[x, y] = CHARACTERS[name]
            elif name != "-":
                if "|" in name:
                    left, right = (INKS[i] for i in name.split("|"))
                    four = [left, right, left, right]
                else:
                    upper, lower = INKS[name[0]], INKS[name[-1]]
                    four = [upper, upper, lower, lower]
                cells[x, y] = encode(four, name)
    return cells


def death_frame(angle, frame, is_reflection):
    """Wallace falling. The sheet plays backward: the last frame is the first one shown."""
    sheet = model(MODELS["death"][0])
    if frame == sheet.length - 1:
        idle = model(APPROVED["wallace"])
        column = idle.length if is_reflection else 0
        top = sheet.fh - idle.fh if is_reflection else 0
        return {
            (x + 2, y + top): idle.cell(2, angle, column, x, y) for y in range(idle.fh) for x in range(idle.fw)
        }
    if angle > 4:
        return {
            (sheet.fw - 1 - x, y): (MIRRORED.get(glyph, glyph), fg, bg)
            for (x, y), (glyph, fg, bg) in death_frame(8 - angle, frame, is_reflection).items()
        }
    drawn = DEATH[angle, frame][is_reflection]
    if drawn is not None:
        return read_cells(drawn)
    pose = Pose("death", angle, frame, is_reflection)
    canvas = Canvas(sheet.fw, sheet.fh)
    draw_wallace(canvas, pose)
    cells = canvas.cells(f"wallace death angle {angle} frame {frame}")
    return turn_over(cells, sheet.fh) if is_reflection else cells


# ------------------------------------------------------------------------------- output
FILES = [("wallace", family) for family in MODELS] + [("dracula", family) for family in UPRIGHT]


def turn_over(cells, height):
    flip = {**flip_table(), LOWER: UPPER, UPPER: LOWER}
    return {(x, height - 1 - y): (flip.get(glyph, glyph), fg, bg) for (x, y), (glyph, fg, bg) in cells.items()}


def hide_behind_bee(cells, angle, frame):
    """The water sees the bee from below: it covers the rider where the model's rider is missing."""
    if angle in (2, 6):
        return cells
    name, rider, bee = MODELS["bee-rider"]
    sheet = model(name)
    column = sheet.length + frame

    def is_covered(x, y):
        shown = [sheet.cell(layer, angle, column, x, y)[2] != MAGENTA for layer in (rider, bee)]
        return shown == [False, True]

    return {at: cell for at, cell in cells.items() if not is_covered(*at)}


def build(skin, family):
    if (skin, family) not in FILES:
        raise ValueError(f"{skin} has no {family} sheet here")
    source = model(MODELS[family][0])
    picture = [[EMPTY] * source.width for _ in range(source.height)]
    for angle in range(source.angles):
        for frame in range(source.length):
            if family == "death":
                halves = [death_frame(angle, frame, is_reflection) for is_reflection in (False, True)]
            else:
                cells = upright_frame(skin, family, angle, frame)
                halves = [cells, turn_over(cells, source.fh)]
                if family == "bee-rider":
                    halves[1] = hide_behind_bee(halves[1], angle, frame)
            for half, cells in enumerate(halves):
                for (x, y), cell in cells.items():
                    assert 0 <= x < source.fw and 0 <= y < source.fh
                    picture[angle * source.fh + y][(half * source.length + frame) * source.fw + x] = cell
    return Sheet([source.layers[0], source.layers[1], picture])



def problems(sheet, family):
    """What is wrong with a sheet compared with its model."""
    source = model(MODELS[family][0])
    size = [(s.width, s.height, s.angles, s.anims, s.fw, s.fh) for s in (sheet, source)]
    if size[0] != size[1]:
        yield f"layout {size[0]}, the model has {size[1]}"
    if len(sheet.layers) != 3:
        yield f"{len(sheet.layers)} layers"
    if sheet.layers[0] != source.layers[0]:
        yield "layer 0 (layout and anchors) differs from the model"
    if sheet.layers[1] != source.layers[1]:
        yield "layer 1 (heights) differs from the model"
    if any(not 0 <= digit(cell[0]) <= 35 for row in sheet.layers[1] for cell in row):
        yield "a height is no digit"
    for y, row in enumerate(sheet.layers[2]):
        for x, (glyph, fg, bg) in enumerate(row):
            if glyph > 255 or (0, 255, 255) in (fg, bg):
                yield f"cell {x},{y} shows {glyph} {fg} {bg}"
    for angle in range(sheet.angles):
        for column in range(2 * sheet.length):
            if all(sheet.cell(2, angle, column, x, y) == EMPTY for x in range(sheet.fw) for y in range(sheet.fh)):
                yield f"angle {angle}, column {column} is empty"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true", help="write nothing, fail if a sheet on disk differs")
    check = parser.parse_args().check
    faults = []
    for name, expected in APPROVED_SHA256.items():
        if hashlib.sha256((SPRITES / f"{name}.xp").read_bytes()).hexdigest() != expected:
            faults.append(f"{name}.xp is not the approved file")
    for skin, family in FILES:
        path = OUT / skin / f"{family}.xp"
        data = build(skin, family).to_bytes()
        if check:
            if not path.exists() or gzip.decompress(path.read_bytes()) != data:
                faults.append(f"{path} is not what this script builds")
                continue
        else:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(gzip.compress(data, mtime=0))
        found = list(problems(Sheet.load(path), family))
        faults += [f"{path}: {problem}" for problem in found]
        print(f"{skin}/{family}.xp: {'wrong' if found else 'fits ' + MODELS[family][0]}")
    for fault in faults:
        print(fault, file=sys.stderr)
    return bool(faults)


if __name__ == "__main__":
    sys.exit(main())
