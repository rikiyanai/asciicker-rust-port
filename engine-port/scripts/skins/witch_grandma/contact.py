"""Contact sheets of the bodies, to look at: model, body, and body with mount and gear roughly on top.

    python contact.py OUT_DIR [--skin witch] [--family attack] [--reflection] [--font 12]

The gear is only cut out of the adventurer's sheets by colour and by difference; it is a preview, not
the way the game composes it.
"""

import argparse
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

import xp
from build import ENGINE, FAMILIES, PAINT, SPRITES, Model, read
from cells import CLEAR, encode, is_clear, over, plain, quarters

GREY = {(170, 170, 170), (85, 85, 85)}
BLACK = (0, 0, 0)
GAP = 4


class Sheet:
    def __init__(self, path):
        _, self.layers = xp.load(path)
        self.geometry = xp.geometry(self.layers)

    def cells(self, layer, angle, column):
        layers = [self.layers[0], None, self.layers[layer]]
        return read(layers, self.geometry, angle, column)


def keep(cell, wanted):
    """Only the quarters of a cell whose colour is wanted."""
    if not plain(cell):
        return CLEAR
    q = [c if c is not None and wanted(c) else None for c in quarters(cell)]
    try:
        return encode(q)
    except ValueError:
        return cell


def sword(cells, head_row, head_column, sword_rows):
    """The blade is grey and the hilt black, as the hair and the soles are."""
    out = {}
    for (r, c), cell in cells.items():
        hair = head_row <= r < head_row + 3 and abs(c - head_column) <= 1 and GREY.isdisjoint(cell[1:])
        if r <= sword_rows and not hair:
            cell = keep(cell, lambda colour: colour in GREY or colour == BLACK)
            if not is_clear(cell):
                out[r, c] = cell
    return out


def put(ground, cells):
    out = dict(ground)
    for place, cell in cells.items():
        try:
            out[place] = over(out.get(place, CLEAR), cell)
        except ValueError:
            out[place] = cell
    return out


def difference(dressed, bare):
    return {p: c for p, c in dressed.items() if bare.get(p, CLEAR) != c}


class Preview:
    """Mount and gear of one family, by angle and column of the sheet."""

    def __init__(self, family):
        self.family, model = family, FAMILIES[family][0]
        prefix = model[:-4]
        self.model = Sheet(SPRITES / f"{model}.xp")
        self.dressed = Sheet(SPRITES / f"{prefix}1111.xp")
        self.armed = Sheet(SPRITES / f"{prefix}0001.xp")
        self.wolf = Sheet(SPRITES / "wolfie-0000.xp")

    def whole(self, sheet, angle, column, less=0):
        out = {}
        for layer in range(2, len(sheet.layers) - less):
            out = put(out, sheet.cells(layer, angle, column))
        # The sheets with a helmet can have a row more, above the projection and below the reflection.
        more = sheet.geometry.height - self.model.geometry.height
        if more and column < sheet.geometry.columns // 2:
            out = {(r - more, c): v for (r, c), v in out.items()}
        return {(r, c): v for (r, c), v in out.items() if 0 <= r < self.model.geometry.height}

    def mount(self, angle, column):
        if self.family == "attack":
            return {}
        if self.family == "wolf-attack-rider":
            down = column >= 8
            wolf = self.wolf.cells(2, angle, 9 if down else 0)
            return wolf if down else {(r + 1, c): v for (r, c), v in wolf.items()}
        return self.model.cells(2, angle, column)

    def gear(self, angle, column):
        """(sword, all the rest)"""
        layer = 2 if self.family == "attack" else 3
        bare = self.model.cells(layer, angle, column)
        if self.family in ("wolf-rider", "bee-rider"):
            # Some of these sheets are merged into one layer: compare the whole pictures.
            bare, armed, dressed = (self.whole(s, angle, column) for s in (self.model, self.armed, self.dressed))
            return difference(armed, bare), difference(dressed, armed)
        dressed = {}
        for upper in range(2, len(self.dressed.layers) - 1):  # the last one is the swoosh
            dressed = put(dressed, self.dressed.cells(upper, angle, column))
        dressed = difference(dressed, self.whole(self.model, angle, column, 1))
        if column >= 8:
            return {}, dressed
        head = 4 if self.family == "attack" else [4, 3, 3, 4, 5, 5, 6, 6][angle]
        if self.family == "attack":
            return sword(bare, 1, head, 7), dressed
        if column in (2, 7):  # wolf and rider are one layer here
            return {}, dressed
        blade = sword(bare, 1, head, 7)
        wolf = self.mount(angle, column)
        return {p: c for p, c in blade.items() if wolf.get(p) != c and not (c[1] == BLACK and p in wolf)}, dressed

    def swoosh(self, angle, column):
        if self.family not in ("attack", "wolf-attack-rider"):
            return {}
        return self.model.cells(len(self.model.layers) - 1, angle, column)


def picture(font, cells, height, width):
    block = {
        "glyph": np.full((height, width), 32, int),
        "fg": np.zeros((height, width, 3), np.uint8),
        "bg": np.zeros((height, width, 3), np.uint8),
        "fg_clear": np.ones((height, width), bool),
        "bg_clear": np.ones((height, width), bool),
    }
    for place, (glyph, fg, bg) in cells.items():
        block["glyph"][place] = glyph
        for name, colour in (("fg", fg), ("bg", bg)):
            if colour is not None:
                block[name][place], block[f"{name}_clear"][place] = colour, False
    return xp.draw(font, block)


def contact(font, skin, family, reflection, angles, columns):
    preview = Preview(family)
    body = Sheet(SPRITES / "skins" / skin / f"{family}.xp")
    g = body.geometry
    half = g.columns // 2
    size = (g.height, g.width)
    blocks = [f"model {FAMILIES[family][0]}", f"{skin} {family}", "with mount" if family != "attack" else "", "with sword and swoosh", "with all gear"]
    rows = []
    for angle in angles:
        strips = [[], [], [], [], []]
        for column in columns:
            if column >= half:
                continue
            column += half if reflection else 0
            him = body.cells(2, angle, column)
            blade, rest = preview.gear(angle, column)
            mounted = put(preview.mount(angle, column), him)
            armed = put(mounted, blade)
            strips[0].append(preview.whole(preview.model, angle, column))
            strips[1].append(him)
            strips[2].append(mounted)
            strips[3].append(put(armed, preview.swoosh(angle, column)))
            strips[4].append(put(put(mounted, rest), blade))
        if family == "attack":
            strips[2] = []
        row = []
        for strip in strips:
            if not strip:
                continue
            for cells in strip:
                row += [picture(font, cells, *size), np.zeros((size[0] * font.height, GAP, 3), np.uint8)]
            row.append(np.zeros((size[0] * font.height, 3 * GAP, 3), np.uint8))
        rows += [np.concatenate(row, 1), np.zeros((GAP, sum(p.shape[1] for p in row), 3), np.uint8)]
    sheet = np.concatenate(rows, 0)
    top = 16
    image = Image.new("RGB", (sheet.shape[1] + 24, sheet.shape[0] + top), (0, 0, 0))
    image.paste(Image.fromarray(sheet), (24, top))
    pen = ImageDraw.Draw(image)
    shown = len([c for c in columns if c < half])
    step = shown * (g.width * font.width + GAP) + 3 * GAP
    for i, name in enumerate([b for b in blocks if b]):
        pen.text((24 + i * step, 2), name + (" (reflection)" if reflection else ""), fill=(255, 255, 255))
    for i, angle in enumerate(angles):
        pen.text((8, top + i * (g.height * font.height + GAP) + 8), str(angle), fill=(255, 255, 255))
    return image


def numbers(text):
    return [int(n) for n in text.split(",")]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("out", type=Path)
    parser.add_argument("--skin", choices=PAINT)
    parser.add_argument("--family", choices=FAMILIES)
    parser.add_argument("--reflection", action="store_true")
    parser.add_argument("--font", type=int, default=12)
    parser.add_argument("--angles", type=numbers, default=list(range(8)))
    parser.add_argument("--columns", type=numbers)
    options = parser.parse_args()
    font = xp.Font(ENGINE / f"assets/fonts/cp437_{options.font}x{options.font}.png")
    options.out.mkdir(parents=True, exist_ok=True)
    default = {"attack": [0, 1, 2, 3, 4], "wolf-attack-rider": [0, 1, 2, 3, 4], "wolf-rider": [0, 1, 5], "bee-rider": [0, 1]}
    for skin in [options.skin] if options.skin else PAINT:
        for family in [options.family] if options.family else FAMILIES:
            image = contact(font, skin, family, options.reflection, options.angles, options.columns or default[family])
            path = options.out / f"{skin}-{family}{'-reflection' if options.reflection else ''}.png"
            image.save(path)
            print(path, image.size)


if __name__ == "__main__":
    main()
