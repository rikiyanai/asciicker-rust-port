#!/usr/bin/env python3
"""Put skis and poles on the body sheets that the game already has.

    build_ski_sheets.py SPRITES          write ski-gear.xp and the bodies on skis into SPRITES
    build_ski_sheets.py SPRITES --check  only compare what is there

Skis lie below a body; poles fill what a body leaves free. The cells of the bodies stay as they are.
Look and colours follow `ski-robot-draft.xp` (one frame for each of 8 angles, no reflections).

The game puts gear on these bodies. The sheets of the adventurer with gear, `ski-0001` and so on, come
from there too: after a change run `tests/gear_layers.rs` with `WRITE_GEAR=1`.
"""

import gzip
import itertools
import struct
import sys
from pathlib import Path

import numpy as np

CELL = np.dtype([("glyph", "<u4"), ("fg", "u1", 3), ("bg", "u1", 3)])
KEY = (255, 255, 85)
MAGENTA = (255, 0, 255)
BLACK = (0, 0, 0)
FULL, LOWER, LEFT, RIGHT, UPPER = 219, 220, 221, 222, 223
# Quarters of a cell that a glyph fills: upper left, upper right, lower left, lower right.
QUARTERS = {FULL: (0, 1, 2, 3), LOWER: (2, 3), LEFT: (0, 2), RIGHT: (1, 3), UPPER: (0, 1)}
OPPOSITE = {LOWER: UPPER, UPPER: LOWER, LEFT: RIGHT, RIGHT: LEFT}

# Not (0, 255, 255): that colour means the trail of a sword.
SKI, FAR_SKI, TIP = (0, 170, 170), (0, 85, 85), (85, 255, 255)
POLE, BASKET = (170, 170, 170), (85, 85, 85)

ANGLES, WIDTH, HEIGHT = 8, 11, 9
# Frames of sheets on skis have at least this height, even without gear. Both games take the frames
# of the largest sheet for the whole picture, and the upper row of a helmet or sword has to fit.
LEAST = 10
# How the skis and poles are held in each frame, by the lengths of the animations: gliding and one
# stride with each leg, or gliding through a swing.
STATES = {(1, 8): "G" + "AAGBBBGA", (8,): "G" * 8}

BODIES = {
    "ski-0000": "player-0000",
    "ski-wallace": "2026-08-12-030327-wallace",
    "ski-grandma": "2026-10-08-grandma-body",
    "ski-dracula": "2026-10-08-dracula-body",
    "ski-witch": "2026-10-08-witch-body",
    "ski-attack-adventurer": "skins/adventurer/attack",
    "ski-attack-wallace": "skins/wallace/attack",
    "ski-attack-grandma": "skins/grandma/attack",
    "ski-attack-dracula": "skins/dracula/attack",
    "ski-attack-witch": "skins/witch/attack",
}


def read(path):
    data = gzip.decompress(Path(path).read_bytes())
    version, count = struct.unpack_from("<ii", data)
    at, layers = 8, []
    for _ in range(count):
        width, height = struct.unpack_from("<ii", data, at)
        cells = np.frombuffer(data, CELL, width * height, at + 8)
        layers.append(cells.reshape(width, height).copy())
        at += 8 + cells.nbytes
    return version, layers


def written(layers):
    data = struct.pack("<ii", -1, len(layers))
    for layer in layers:
        data += struct.pack("<ii", *layer.shape) + layer.tobytes()
    # A fixed header, so that the same picture always gives the same bytes.
    packed = gzip.compress(data, 9, mtime=0)
    return packed[:9] + b"\xff" + packed[10:]


def quarters(cell):
    """Colours of the quarters of a cell, None where it is transparent."""
    glyph, fg, bg = int(cell["glyph"]), tuple(map(int, cell["fg"])), tuple(map(int, cell["bg"]))
    if bg == MAGENTA:
        return [None] * 4
    fg, bg = (None if colour == KEY else colour for colour in (fg, bg))
    return [fg if i in QUARTERS.get(glyph, ()) else bg for i in range(4)]


def cell_of(colours):
    """The cell that shows these quarters. More than two colours do not fit into one."""
    kinds = sorted(set(colours), key=lambda colour: (-colours.count(colour), str(colour)))
    if kinds == [None]:
        return 32, BLACK, MAGENTA
    if len(kinds) == 1:
        return FULL, kinds[0], kinds[0]
    for glyph, filled in QUARTERS.items():
        inside = {colours[i] for i in filled}
        outside = {colours[i] for i in range(4) if i not in filled}
        if len(inside) == 1 and len(outside) == 1:
            fg, bg = inside.pop(), outside.pop()
            # A transparent colour goes to the background, as in the bodies.
            if fg is None:
                glyph, fg, bg = OPPOSITE[glyph], bg, fg
            return glyph, fg, bg or KEY
    return None


def ski_cells(angle, state, columns=(4, 6)):
    """Colours by column and half row, seen from the front of the frame down to its ground.

    `columns` are the middles of the skis where they lie side by side."""
    # Along the skis in columns and half rows; the second one is the other ski.
    ahead = [(0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1)][angle]
    slide = {"G": (0, 0), "A": (1, -1), "B": (-1, 1)}[state]
    dx, dy = ahead
    cells = {}
    if dy == 0:
        skis = [((5, 15), FAR_SKI, 4), ((5, 17), SKI, 4)]
    else:
        skis = [((column, 15), SKI, 2) for column in columns]
    for ((x, y), colour, reach), moved in zip(skis, slide):
        for i in range(-reach, reach + 1):
            is_tip = i == reach
            at = (x + dx * (i + moved), y + dy * (i + moved) - (1 if is_tip and dy == 0 else 0))
            cells[at] = TIP if is_tip else colour
    return cells


def pole_cells(angle, state, hands=None):
    """Cells with a half that a pole fills: (column, row) to side and colour.

    `hands` gives the column and side of both poles where they are not seen from the side."""
    if angle in (2, 6):
        back = [(3, 5, RIGHT), (3, 6, LEFT), (2, 7, RIGHT)]
        front = [(7, y, RIGHT) for y in (4, 5, 6, 7)]
        cells = {"G": back, "A": front, "B": back}[state]
        if angle == 6:
            cells = [(WIDTH - 1 - x, y, OPPOSITE[side]) for x, y, side in cells]
        low = [cells[-1]]
    else:
        left = {0: (3, LEFT), 4: (3, LEFT), 1: (3, LEFT), 3: (3, LEFT)}.get(angle, (3, RIGHT))
        right = {1: (7, LEFT), 3: (7, LEFT)}.get(angle, (7, RIGHT))
        if hands:
            left, right = hands
        rows = {"G": (4, 4), "A": (3, 4), "B": (4, 3)}[state]
        poles = [[(*(hand[0], y), hand[1]) for y in range(top, top + 4)]
                 for hand, top in zip((left, right), rows)]
        cells = sum(poles, [])
        low = [pole[-1] for pole in poles]
    return {(x, y): (side, BASKET if (x, y, side) in low else POLE) for x, y, side in cells}


def animations(layers):
    digits = (chr(glyph) for glyph in layers[0]["glyph"][1:, 0])
    return tuple(int(digit) for digit in itertools.takewhile(lambda d: d in "123456789", digits))


def gear(anims, skis_at=ski_cells, poles_at=pole_cells):
    """Layer 2 has the skis, layer 3 the poles. Figures of another shape hold them elsewhere."""
    states, frames = STATES[anims], sum(anims)
    shape = (WIDTH * frames * 2, HEIGHT * ANGLES)
    empty = np.array((32, BLACK, MAGENTA), CELL)
    layers = [np.full(shape, np.array((32, BLACK, KEY), CELL)), np.full(shape, empty),
              np.full(shape, empty), np.full(shape, empty)]
    digits = [(0, 0, "8"), (0, 1, "2"), (1, 1, "2"), (0, 2, "1")]
    for x, y, digit in digits + [(1 + i, 0, str(length)) for i, length in enumerate(anims)]:
        layers[0][x, y]["glyph"] = ord(digit)
    for y in range(shape[1]):
        layers[1][:, y] = (ord("0") + HEIGHT - 1 - y % HEIGHT, BLACK, (255, 255, 255))
    for column in range(frames * 2):
        is_reflection = column >= frames
        for angle in range(ANGLES):
            state = states[column % frames]
            skis = skis_at(angle, state)
            poles = poles_at(angle, state)
            for x in range(WIDTH):
                for y in range(HEIGHT):
                    upper, lower = (skis.get((x, 2 * y + half)) for half in (0, 1))
                    put(layers[2], angle, column, is_reflection, x, y, [upper, upper, lower, lower])
                    if (x, y) in poles:
                        side, colour = poles[x, y]
                        filled = [colour if i in QUARTERS[side] else None for i in range(4)]
                        put(layers[3], angle, column, is_reflection, x, y, filled)
    return layers


def put(layer, angle, column, is_reflection, x, y, colours):
    # Reflections are upside down.
    if is_reflection:
        y, colours = HEIGHT - 1 - y, colours[2:] + colours[:2]
    cell = cell_of(colours)
    assert cell, colours
    layer[column * WIDTH + x, angle * HEIGHT + y] = cell


def flattened(layers):
    """The picture as both games merge it."""
    picture = layers[2].copy()
    for layer in layers[3:]:
        shows = (layer["bg"] != MAGENTA).any(-1)
        picture[shows] = layer[shows]
    return picture


def on_skis(body, skis):
    """`body` with skis. Cells of the body change only where they let the ground through."""
    picture = flattened(body)
    anims = animations(body)
    frames = sum(anims)
    width, own_height = (n // d for n, d in zip(picture.shape, (frames * 2, ANGLES)))
    height = max(own_height, LEAST)
    above = height - own_height
    left = (WIDTH - width) // 2
    assert left >= 0 and (WIDTH - width) % 2 == 0
    shape = (WIDTH * frames * 2, height * ANGLES)
    result = [np.full(shape, np.array((32, BLACK, KEY), CELL)),
              np.full(shape, np.array((32, BLACK, (255, 255, 255)), CELL)),
              np.full(shape, np.array((32, BLACK, MAGENTA), CELL))]
    # The digits at the corner say how the sheet is cut and where its ground is.
    result[0][:3, :3] = body[0][:3, :3]
    result[0][1, 1]["glyph"] += 2 * above
    for y in range(shape[1]):
        row = y % height - above
        result[1][:, y] = body[1][0, max(row, 0)]
        result[1][:, y]["glyph"] += max(-row, 0)
    for column in range(frames * 2):
        is_reflection = column >= frames
        for angle in range(ANGLES):
            for x in range(WIDTH):
                for y in range(height):
                    # All sheets stand on the same ground, and higher ones have more above it.
                    source = y if is_reflection else y - (height - HEIGHT)
                    below = [None] * 4
                    pole = [None] * 4
                    if 0 <= source < HEIGHT:
                        place = column * WIDTH + x, angle * HEIGHT + source
                        below, pole = (quarters(skis[i][place]) for i in (2, 3))
                    here = column * WIDTH + x, angle * height + y
                    top = None
                    row = y if is_reflection else y - above
                    if 0 <= x - left < width and 0 <= row < own_height:
                        top = picture[column * width + x - left, angle * own_height + row]
                    result[2][here] = laid_over(top, pole, below)
    return result


def laid_over(top, pole, below):
    own = quarters(top) if top is not None else [None] * 4
    gear_colours = [p or b for p, b in zip(pole, below)]
    if all(colour is None for colour in gear_colours):
        return top if top is not None else np.array((32, BLACK, MAGENTA), CELL)
    if all(colour is None for colour in own):
        cell = cell_of(gear_colours) or cell_of(below)
        return np.array(cell, CELL)
    free = [i for i in range(4) if own[i] is None]
    if not free or int(top["glyph"]) not in QUARTERS:
        return top
    # One colour fits into the free half: the one that most of it has.
    colours = [gear_colours[i] for i in free if gear_colours[i]]
    if not colours:
        return top
    colour = max(colours, key=colours.count)
    cell = top.copy()
    if tuple(cell["fg"]) == KEY:
        cell["fg"] = colour
    if tuple(cell["bg"]) == KEY:
        cell["bg"] = colour
    return cell


def build(sprites):
    files = {"ski-gear": written(gear((1, 8))), "ski-gear-attack": written(gear((8,)))}
    for name, body in BODIES.items():
        layers = read(sprites / f"{body}.xp")[1]
        files[name] = written(on_skis(layers, gear(animations(layers))))
    return files


def main():
    sprites = Path(sys.argv[1])
    is_check = "--check" in sys.argv[2:]
    wrong = []
    for name, data in build(sprites).items():
        path = sprites / f"{name}.xp"
        if is_check:
            # Compressors differ; the cells must not.
            if not path.is_file() or gzip.decompress(path.read_bytes()) != gzip.decompress(data):
                wrong.append(name)
        else:
            path.write_bytes(data)
    if wrong:
        sys.exit(f"not what the bodies and the skis give: {', '.join(wrong)}")
    print("ski sheets:", "all match" if is_check else "written")


if __name__ == "__main__":
    main()
