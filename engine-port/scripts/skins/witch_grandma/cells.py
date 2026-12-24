"""One cell of a sheet as (glyph, fg, bg), where a clear colour is None, and what can be done with it.

The pictures are made of half blocks, so a cell is handled as four quarters: top left, top right,
bottom left, bottom right. A cell can only show two colours, one per half: `encode` refuses the rest.
"""

BLOCKS = {
    219: (1, 1, 1, 1),
    220: (0, 0, 1, 1),
    223: (1, 1, 0, 0),
    221: (1, 0, 1, 0),
    222: (0, 1, 0, 1),
}
CLEAR = (32, None, None)
GLYPHS = {"█": 219, "▄": 220, "▀": 223, "▌": 221, "▐": 222, "▒": 177, "▲": 30, "·": 32}


def is_clear(cell):
    return cell[2] is None and (cell[1] is None or cell[0] in (0, 32))


def plain(cell):
    """Is it made of blocks, without a texture or a letter?"""
    return cell[0] in BLOCKS or cell[0] in (0, 32)


def quarters(cell):
    glyph, fg, bg = cell
    return [fg if inked else bg for inked in BLOCKS.get(glyph, (0, 0, 0, 0))]


def encode(q):
    a, b, c, d = q
    if a == b == c == d:
        return CLEAR if a is None else (219, a, a)
    if a == b and c == d:
        # The ink is never the clear half.
        return (223, a, c) if c is None else (220, c, a)
    if a == c and b == d:
        return (221, a, b) if b is None else (222, b, a)
    raise ValueError(f"a cell cannot show {q}")


def average(colours):
    colours = [c for c in colours if c is not None]
    return tuple(sum(c[i] for c in colours) // len(colours) for i in range(3)) if colours else None


def tone(cell):
    """The colour that the whole cell has from afar."""
    glyph, fg, bg = cell
    if glyph == 177:
        return average([fg, bg])
    return average(quarters(cell)) if plain(cell) else bg


def over(lower, upper):
    """Draws `upper` over `lower` as the engine does: a clear half shows the mean of what is below."""
    if is_clear(upper):
        return lower
    if is_clear(lower) or (upper[1] is not None and upper[2] is not None):
        return upper
    if not plain(upper):
        return (upper[0], upper[1], tone(lower))
    top = quarters(upper)
    below = quarters(lower) if plain(lower) else [tone(lower)] * 4
    hidden = [i for i in range(4) if top[i] is None]
    fill = average([below[i] for i in hidden])
    return encode([fill if q is None else q for q in top])


def cut(cell, gone, weave=None):
    """Takes the quarters `gone` (four flags) out of a cell, rounded to a half or to the whole cell.

    Half a cell has room for one colour: the ink (of an arm that is the hand), or `weave` for a texture.
    """
    if is_clear(cell) or sum(gone) < 2:
        return cell
    if sum(gone) > 2:
        return CLEAR
    halves = {(1, 1, 0, 0), (0, 0, 1, 1), (1, 0, 1, 0), (0, 1, 0, 1)}
    if tuple(int(g) for g in gone) not in halves:
        return cell
    q = quarters(cell) if plain(cell) else [weave if cell[0] == 177 and weave else tone(cell)] * 4
    left = {q[i] for i in range(4) if not gone[i]}
    colour = left.pop() if len(left) == 1 else cell[1] or cell[2]
    return encode([None if gone[i] else colour for i in range(4)])
