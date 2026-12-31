"""Cooker: a cream stove on casters, with an antenna, a coin meter that lights up, a gauge, a row of
knobs, an oven door and two thin arms in white gloves that come out of hatches in its sides.

Drawn from pictures of the model that the operator gave. Places are (column, row) from the crown, which
is the rod of the antenna; its ball is above, and the stove begins one row below.
"""

from common import *  # noqa: F403
from figure import Figure

LID, CREAM, SIDE = (255, 255, 255), (255, 255, 204), (204, 204, 153)
LINE, SIDE_LINE = (153, 153, 102), (102, 102, 51)
METER, LAMP, DIAL = (51, 51, 51), (255, 255, 0), (51, 51, 51)
RED, KNOB = (204, 0, 0), (0, 0, 0)
HATCH, ROD, GLOVE = (51, 51, 51), (102, 102, 51), (255, 255, 255)
STEEL, BASE = (102, 102, 102), (51, 51, 51)
TYRE, HUB = (0, 0, 0), (204, 204, 204)
# Its skis are painted wood in a dull red, bent up at a gray tip.
WOOD, FAR_WOOD, BEND = (153, 102, 102), (102, 51, 51), (204, 204, 204)

# Columns of the front or back, and of the side that shows beside it.
FRONT = {S: (-2, 2), N: (-2, 2), SE: (-1, 2), NW: (-1, 2), NE: (-2, 1), SW: (-2, 1)}
BESIDE = {SE: -2, NW: -2, NE: 2, SW: 2}
CASTERS = {S: (-2, 0, 2), N: (-2, 0, 2), E: (-1, 1), W: (-1, 1),
           SE: (-2, 0, 2), SW: (-2, 0, 2), NE: (-2, 0, 2), NW: (-2, 0, 2)}
TURNS = {S: 1, SE: 1, E: 1, NE: 1, N: -1, NW: -1, W: -1, SW: -1}


def hand(angle, is_right):
    side = 1 if is_right else -1
    return (2 if angle in SIDES else 3) * side


def stove(cells, angle, lamp=":"):
    """Rows 1 to 6 with the antenna above and the base below."""
    if angle == W:
        for place, cell in mirrored(only(stove, E, lamp)).items():
            cells[place] = cell
        return
    cells.part = "H"
    cells[0, 0], cells[0, -1] = text("│", STEEL), text("•", STEEL)
    if angle == E:
        for y in range(1, 7):
            for x in (-1, 0, 1):
                cells[x, y] = full(SIDE) if y > 1 else halves(UPPER, LID, SIDE)
            cells[-2, y] = halves(RIGHT, SIDE if y > 1 else LID)
            cells[2, y] = halves(LEFT, CREAM if y > 1 else LID)
        # What stands out of the front: lamp, knobs and the handle of the door.
        cells[2, 2] = halves(LEFT, LAMP)
        cells[2, 3] = halves(LEFT, RED)
        cells[2, 5] = halves(LEFT, METER)
        cells[0, 3] = text("■", HATCH, SIDE)
    else:
        first, last = FRONT[angle]
        is_front = angle in (S, SE, SW)
        for x in range(first, last + 1):
            for y in range(1, 7):
                cells[x, y] = full(CREAM)
            cells[x, 1] = halves(UPPER, LID, CREAM)
        if is_front:
            face(cells, first, last, lamp)
        else:
            for x in range(first + 1, last):
                cells[x, 2] = text("≡", LINE, CREAM)
        # The door, or the plate at the back.
        for y, line in ((4, "┌─┐"), (5, "│ │"), (6, "└─┘")):
            for x in range(first, last + 1):
                char = line[0] if x == first else line[2] if x == last else line[1]
                cells[x, y] = text(char, LINE, CREAM)
        if is_front:
            for x in range(first + 1, last):
                if angle != S or x == 0:
                    cells[x, 5] = halves(UPPER, METER, CREAM)
        if angle in BESIDE:
            x = BESIDE[angle]
            for y in range(1, 7):
                cells[x, y] = full(SIDE) if y > 1 else halves(UPPER, LID, SIDE)
            cells[x, 3] = text("■", HATCH, SIDE)
    cells.part = "B"
    for x in (-1, 0, 1):
        cells[x, 7] = full(BASE)
    cells[-2, 7], cells[2, 7] = halves(RIGHT, BASE), halves(LEFT, BASE)


def face(cells, first, last, lamp):
    """The meter with its lamps, the gauge and the knobs."""
    cells[first, 2] = text(lamp, LAMP, METER)
    cells[first + 1, 2] = text("│", STEEL, METER)
    cells[last, 2] = text("Θ", DIAL, LID)
    for x in range(first, last + 1):
        cells[x, 3] = text("•", RED if x < last else KNOB, CREAM)


def only(draw, *args):
    cells = Cells()
    draw(cells, *args)
    return cells


def casters(cells, angle, phase, is_locked=False):
    """The spoke turns by an eighth in each phase. Locked casters stand on something, and the base
    ends with whole cells there, so that a ski does not climb up beside it."""
    cells.part = "W"
    sign = "│/─\\"[phase * TURNS[angle] % 4]
    for x in CASTERS[angle]:
        cells[x, 8] = halves(UPPER, TYRE) if is_locked else text(sign, HUB, TYRE)
    if is_locked and angle not in SIDES:
        cells.part = "B"
        cells[-2, 7], cells[2, 7] = full(BASE), full(BASE)
    elif is_locked:
        del cells[-2, 7], cells[2, 7]


def arm(cells, angle, is_right, row):
    """A thin rod out of the hatch in row 3, and a glove in this row."""
    side = 1 if is_right else -1
    cells.part = "A"
    x = 3 * side
    if row == 3:
        cells[x, 3] = full(GLOVE)
        return
    down = row > 3
    cells[x, 3] = text(("┐" if is_right else "┌") if down else ("┘" if is_right else "└"), ROD)
    for y in range(min(row, 3) + 1, max(row, 3)):
        cells[x, y] = text("│", ROD)
    cells[x, row] = full(GLOVE)


def side_arm(cells, angle, swing):
    """The arm in front of the side. `swing` is 1 when the glove is ahead."""
    ahead = swing * (1 if angle == E else -1)
    cells.part = "A"
    cells[0, 4] = text({-1: "/", 0: "│", 1: "\\"}[ahead], SIDE_LINE, SIDE)
    cells[ahead, 5] = full(GLOVE)


def standing(angle, phase=0, swing=0, is_locked=False):
    cells = Cells()
    stove(cells, angle)
    casters(cells, angle, phase, is_locked)
    if angle in SIDES:
        side_arm(cells, angle, swing)
    else:
        arm(cells, angle, False, 5 - swing)
        arm(cells, angle, True, 5 + swing)
    return cells


SWINGS = (0, 1, 1, 1, 0, -1, -1, -1)


def rolling(angle, frame):
    return standing(angle) if frame == 0 else standing(angle, frame - 1, SWINGS[frame - 1])


def no_arms(angle, phase=0, is_locked=False):
    cells = Cells()
    stove(cells, angle)
    casters(cells, angle, phase, is_locked)
    return cells


# Where the gloves hold the poles, by the state of the stride: (column, row).
REACH = {"G": (3, 4), "A": (4, 3), "B": (3, 5)}


def skiing(angle, frame):
    """Both arms are out and hold the poles."""
    state = ski.STATES[1, 8][frame]
    cells = no_arms(angle, is_locked=True)
    cells.part = "A"
    if angle in SIDES:
        side = 1 if angle == E else -1
        x, y = REACH[state]
        for place in range(1, x):
            cells[place * side, y] = text("─", SIDE_LINE if place < 2 else ROD,
                                          SIDE if place < 2 else KEY)
        cells[x * side, y] = full(GLOVE)
        return cells
    for side, raised in ((-1, "A"), (1, "B")):
        y = 3 if state == raised else 4
        cells[3 * side, y] = text("─", ROD)
        cells[4 * side, y] = full(GLOVE)
    return cells


def skis(angle, state):
    paint = {ski.SKI: WOOD, ski.FAR_SKI: FAR_WOOD, ski.TIP: BEND}
    columns = {S: (3, 7), N: (3, 7)}.get(angle, (4, 6))
    return {at: paint[colour] for at, colour in ski.ski_cells(angle, state, columns).items()}


def poles(angle, state):
    """From the gloves to the ground, in columns of the frame."""
    cells = {}
    if angle in SIDES:
        side = 1 if angle == E else -1
        x, y = REACH[state]
        half = RIGHT if side > 0 else LEFT
        for row in range(y + 1, 8):
            cells[5 + x * side, row] = half, ski.BASKET if row == 7 else ski.POLE
        return cells
    for side, raised in ((-1, "A"), (1, "B")):
        top = 4 if state == raised else 5
        half = RIGHT if side > 0 else LEFT
        for row in range(top, 8):
            cells[5 + 4 * side, row] = half, ski.BASKET if row == 7 else ski.POLE
    return cells


def poles_in_swing(angle, _):
    """Below the hands at rest, or behind the back, while one hand has the sword."""
    if angle in SIDES:
        side = -1 if angle == E else 1
        half = RIGHT if side < 0 else LEFT
        return {(5 + 3 * side, row): (half, ski.BASKET if row == 7 else ski.POLE)
                for row in (4, 5, 6, 7)}
    return {(5 + 3 * side, row): (LEFT if side < 0 else RIGHT, ski.BASKET if row == 7 else ski.POLE)
            for side in (-1, 1) for row in (6, 7)}


LUNGE = (0, 1, 2, 3, 3, 3, 2, 1)


def striking(angle, frame, grips, is_locked=False):
    cells = no_arms(angle, 0 if is_locked else LUNGE[frame], is_locked)
    grip = grips.get((angle, frame))
    x, y = grip or (0, 5)
    if angle in SIDES:
        cells.part = "A"
        way = (x > 0) - (x < 0)
        for place in range(1, abs(x)):
            cells[place * way, 3] = text("─", SIDE_LINE, SIDE)
        for row in range(min(y, 3) + 1, max(y, 3)):
            if (x, row) in cells and abs(x) < 2:
                cells[x, row] = text("│", SIDE_LINE, SIDE)
        cells[x, y] = full(GLOVE)
        return cells
    is_right = x > 0
    if abs(x) == 3 or not grip:
        for right in (False, True):
            arm(cells, angle, right, y if grip and right == is_right else 5)
        return cells
    # The arm comes round to the front.
    arm(cells, angle, True, 5)
    cells.part = "A"
    cells[-3, 3] = text("┌", ROD)
    for row in range(4, y):
        cells[-3, row] = text("│", ROD)
    if y > 3:
        cells[-3, y] = text("└", ROD)
    for place in range(-2, x):
        cells[place, y] = text("─", LINE, cells[place, y][2])
    cells[x, y] = full(GLOVE)
    return cells


def falling(angle, frame):
    """The casters give way, the stove sinks, and in the end it lies on its side."""
    if frame == 4:
        return standing(angle)
    if frame == 3:
        return moved(standing(angle, 1), 1, without=(8,))
    if frame == 2:
        return moved(standing(angle, 1), 2, without=(7, 8))
    if frame == 1:
        cells = Cells()
        stove(cells, angle, lamp="-")
        cells = moved(cells, 4, without=(1, 4, 7))
        cells.part = "W"
        for x in (-4, 4):
            cells[x, 8] = text("o", HUB, TYRE)
        cells.part = "A"
        for x in (-3, 3):
            cells[x, 8] = halves(LOWER, GLOVE)
        return cells
    return lying(angle)


def lying(angle):
    """Its base is at one end and the antenna at the other."""
    if angle in (W, SW, NW):
        return mirrored(lying({W: E, SW: SE, NW: NE}[angle]))
    cells = Cells()
    shows_front = angle in (S, SE)
    cells.part = "H"
    for y in range(5, 9):
        for x in range(-2, 4):
            cells[x, y] = full(CREAM if shows_front or angle == N or angle == NE else SIDE)
    for x in range(-2, 4):
        cells[x, 5] = halves(UPPER, LID, cells[x, 5][2])
    if shows_front:
        # Turned by a quarter: the door is beside the base, then the knobs, then the meter.
        for x, line in ((-2, "┌││└"), (-1, "─  ─"), (0, "┐││┘")):
            for y in range(5, 9):
                cells[x, y] = text(line[y - 5], LINE, CREAM)
        cells[-1, 6] = cells[-1, 7] = text("▌", METER, CREAM)
        for y in range(5, 9):
            cells[1, y] = text("•", RED if y < 8 else KNOB, CREAM)
        cells[2, 6] = text("x", LAMP, METER)
        cells[2, 7] = text("Θ", DIAL, LID)
    elif angle == E:
        cells[0, 6] = text("■", HATCH, SIDE)
    cells[4, 7] = text("─", STEEL)
    cells.part = "B"
    for y in (6, 7):
        cells[-3, y] = full(BASE)
    cells[-3, 5], cells[-3, 8] = halves(LOWER, BASE), halves(UPPER, BASE)
    cells.part = "W"
    for y in (6, 8):
        cells[-4, y] = text("o", HUB, TYRE)
    cells.part = "A"
    cells[4, 8] = text("─", ROD)
    cells[5, 8] = full(GLOVE)
    return cells


class Cooker(Figure):
    alias, skin, profile = "cooker", 107, 206
    parts = {"H": "stove and antenna", "B": "base", "A": "arm and glove", "W": "caster"}
    stand_width = 9
    armour_up, shield_up = -1, -1
    ski_widths = (11, 11)
    hand = staticmethod(hand)
    walk = staticmethod(rolling)
    ski = staticmethod(skiing)
    strike = staticmethod(striking)
    fall = staticmethod(falling)
    skis = staticmethod(skis)
    poles = staticmethod(poles)
    poles_in_swing = staticmethod(poles_in_swing)

    @staticmethod
    def ride(angle, is_bee):
        return standing(angle, is_locked=is_bee)
