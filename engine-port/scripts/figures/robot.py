"""The gray robot of `ski-robot-draft.xp`, on two wheels.

The draft has one pose for each of 8 angles: a head with double lines, a chest with single ones, and
two legs. The wheels are new; the legs hold them. Places are (column, row) from the crown.
"""

from common import *  # noqa: F403
from figure import Figure

HEAD, FACE, EYE, GRID = (224, 224, 224), (48, 48, 96), (255, 255, 0), (80, 80, 80)
METAL, CHEST = (192, 192, 192), (64, 64, 64)
ARM, SHADE = (136, 136, 136), (80, 80, 80)
TYRE, MARK, HUB = (80, 80, 80), (224, 224, 224), (136, 136, 136)

# Columns of the box at each angle, and the column where its other side shows.
BOX = {S: (-2, 2), N: (-2, 2), E: (-1, 1), W: (-1, 1),
       SE: (-1, 2), NW: (-1, 2), NE: (-2, 1), SW: (-2, 1)}
SHADOW = {SE: -2, NW: -2, NE: 2, SW: 2}
# Middle of the wheel that is seen from its side, and columns of those seen from their edge.
DISC = {E: 0, W: 0, SE: -1, NW: -1, NE: 1, SW: 1}
EDGES = {S: (-2, 2), N: (-2, 2), SE: (2,), NW: (2,), NE: (-2,), SW: (-2,)}
TURNS = {E: 1, SE: 1, NE: 1, W: -1, SW: -1, NW: -1}
TREADS = {S: 1, SE: 1, SW: 1, N: -1, NE: -1, NW: -1}
# In columns of the frames of skis: below the wheels.
SKIS = {S: (3, 7), N: (3, 7), SE: (4, 7), NW: (4, 7), NE: (3, 6), SW: (3, 6)}
# Outside of the hands. Beside the other side of the box they are half a cell further in.
POLES = {angle: ((2, RIGHT if SHADOW.get(angle) == -2 else LEFT),
                 (8, LEFT if SHADOW.get(angle) == 2 else RIGHT))
         for angle in range(ANGLES) if angle not in SIDES}


def box(cells, angle, top, rows, lines, fg, bg):
    """A box with lines around it: left, right, upper, lower and the corners."""
    first, last = BOX[angle]
    across, down, corners = lines[0], lines[1], lines[2:]
    for x in range(first, last + 1):
        for y in range(top, top + rows):
            is_side, is_end = x in (first, last), y in (top, top + rows - 1)
            char = " "
            if is_side and is_end:
                char = corners[(x == last) + 2 * (y != top)]
            elif is_side or is_end:
                char = down if is_side else across
            cells[x, y] = text(char, fg, bg)
    if angle in SHADOW:
        side = RIGHT if SHADOW[angle] < 0 else LEFT
        for y in range(top, top + rows):
            cells[SHADOW[angle], y] = halves(side, SHADE)


def head(cells, angle, top=0, eye="o"):
    cells.part = "H"
    box(cells, angle, top, 4, "═║╔╗╚╝", HEAD, FACE)
    first, last = BOX[angle]
    inside = range(first + 1, last)
    # The draft has a plain line above the diagonals too; the corners alone are double there.
    if angle in SIDES:
        front = last if angle == E else first
        cells[front, top + 1] = text(eye, EYE, FACE)
    elif angle in (N, NE, NW):
        for x in inside:
            for y in (1, 2):
                cells[x, top + y] = text("░", GRID, FACE)
    else:
        for x in inside:
            cells[x, top + 2] = text("─", HEAD, FACE)
        for x in (inside[0], inside[-1]):
            cells[x, top + 1] = text(eye, EYE, FACE)
        if angle == S:
            for x in (-1, 1):
                cells[x, top + 2] = text(" ", HEAD, FACE)


def chest(cells, angle, top=4, rows=3):
    cells.part = "C"
    box(cells, angle, top, rows, "─│┌┐└┘", METAL, CHEST)


def wheels(cells, angle, phase, is_locked=False, row=7):
    """Wheels at one of four phases. Locked ones stand on something that covers their lowest part."""
    cells.part = "W"
    if angle in DISC:
        x, mark = DISC[angle], phase * TURNS[angle] % 4
        top, right, bottom, left = (MARK if i == mark else TYRE for i in range(4))
        # Round as far as half cells allow: the outer columns are half as high as the middle one.
        cells[x - 1, row], cells[x - 1, row + 1] = halves(LOWER, left), halves(UPPER, left)
        cells[x + 1, row], cells[x + 1, row + 1] = halves(LOWER, right), halves(UPPER, right)
        cells[x, row] = halves(UPPER, top, HUB)
        cells[x, row + 1] = halves(UPPER, HUB) if is_locked else halves(LOWER, bottom, HUB)
    for x in EDGES.get(angle, ()):
        mark = phase * TREADS[angle] % 4
        parts = [MARK if i == mark else TYRE for i in range(4)]
        cells[x, row] = halves(UPPER, parts[0], parts[1])
        if not is_locked:
            cells[x, row + 1] = halves(UPPER, parts[2], parts[3])
        # The leg beside the wheel.
        inner = x + (1 if x < 0 else -1)
        if (inner, row) not in cells:
            cells[inner, row] = halves(LEFT if x < 0 else RIGHT, METAL)


def arm(cells, angle, is_right, rows):
    """An arm beside the body, or beside the other side of the box where that shows."""
    x = hand(angle, is_right)
    cells.part = "A"
    for y in rows:
        if abs(x) == 2:
            cells[x, y] = halves(RIGHT if is_right else LEFT, ARM, SHADE)
        else:
            cells[x, y] = halves(LEFT if is_right else RIGHT, ARM)


def hand(angle, is_right):
    """The column of a hand."""
    side = 1 if is_right else -1
    return 2 * side if angle in SIDES or SHADOW.get(angle) == 2 * side else 3 * side


def without_arm(cells, angle, is_right):
    x = hand(angle, is_right)
    cells.part = "C"
    for y in (4, 5):
        if abs(x) == 2:
            cells[x, y] = halves(LEFT if is_right else RIGHT, SHADE)
        else:
            del cells[x, y]


def side_arm(cells, angle, swing):
    """`swing` is 1 when the hand is ahead and -1 when it is behind."""
    ahead = swing * TURNS[angle]
    cells.part = "A"
    cells[0, 5] = text({-1: "/", 0: "│", 1: "\\"}[ahead], METAL, CHEST)


def standing(angle, phase=0, swing=0, is_locked=False):
    cells = Cells()
    head(cells, angle)
    chest(cells, angle)
    wheels(cells, angle, phase, is_locked)
    if angle in SIDES:
        side_arm(cells, angle, swing)
    else:
        for is_right in (False, True):
            is_ahead = swing * (1 if is_right else -1) > 0
            is_back = swing * (1 if is_right else -1) < 0
            arm(cells, angle, is_right, (4, 5, 6) if is_ahead else (4,) if is_back else (4, 5))
    return cells


# Of the 8 frames of a walk: two turns of the wheels, and the arms once there and back.
SWINGS = (0, 1, 1, 1, 0, -1, -1, -1)


def rolling(angle, frame):
    return standing(angle) if frame == 0 else standing(angle, frame - 1, SWINGS[frame - 1])


def skiing(angle, frame):
    """On skis the wheels do not turn. Arms go with the poles, see `pole_cells`."""
    state = ski.STATES[1, 8][frame]
    cells = standing(angle, 0, 0, is_locked=True)
    if angle in SIDES:
        side_arm(cells, angle, {"G": -1, "A": 1, "B": -1}[state])
        if state == "A":
            ahead = TURNS[angle]
            for x in (0, ahead):
                cells[x, 5] = text("─", METAL, CHEST)
    else:
        for is_right, raised in ((False, "A"), (True, "B")):
            without_arm(cells, angle, is_right)
            arm(cells, angle, is_right, (3, 4) if state == raised else (4, 5))
    return cells


# While it strikes, the robot rolls forward and back again.
LUNGE = (0, 1, 2, 3, 3, 3, 2, 1)


def striking(angle, frame, grips, is_locked=False):
    """`grips` says where the handle of the sword is, once it has been fitted to the robot."""
    cells = standing(angle, 0 if is_locked else LUNGE[frame], 0, is_locked)
    grip = grips.get((angle, frame))
    if grip is None:
        return cells
    x, y = grip
    cells.part = "A"
    if angle in SIDES:
        reach = range(min(0, x), max(0, x) + 1)
        for place in reach:
            if place == x and abs(x) > 1:
                continue
            cells[place, 5] = text("─", METAL, CHEST)
        if abs(x) > 1:
            side = RIGHT if x < 0 else LEFT
            for row in range(min(y, 5), max(y, 5) + 1):
                cells[x, row] = halves(side, ARM)
        return cells
    if x != hand(angle, x > 0):
        for place in range(BOX[angle][0] + 1, x + 1):
            cells[place, 5] = text("─", METAL, CHEST)
        return cells
    without_arm(cells, angle, x > 0)
    arm(cells, angle, x > 0, range(min(y, 4), max(y, 4) + 1))
    return cells


def falling(angle, frame):
    """The last frame stands and the first one lies, as in the sheets of all skins. Rows are those of
    the sheet here, because the crown sinks."""
    if frame == 4:
        return standing(angle)
    cells = Cells()
    crown = (5, 4, 2, 1)[frame]
    first, last = BOX[angle]
    head(cells, angle, crown, "x" if frame == 0 else "-" if frame == 1 else "o")
    if frame == 3:
        chest(cells, angle, 5)
        cells.part = "W"
        for x, side in ((first - 1, RIGHT), (last + 1, LEFT)):
            cells[x, 8] = halves(side, TYRE)
            cells[x, 6] = cells[x, 7] = halves(side, ARM)
        cells[first, 8] = halves(UPPER, METAL)
        cells[last, 8] = halves(UPPER, METAL)
        return cells
    if frame == 2:
        chest(cells, angle, 6)
    elif frame == 1:
        # The chest has given way below the head.
        cells.part = "C"
        for x in range(first, last + 1):
            char = "└" if x == first else "┘" if x == last else "─"
            cells[x, 8] = text(char, METAL, CHEST)
    for x, away in ((first - 1, -1), (last + 1, 1)):
        # Wheels that lie on the ground, and arms.
        cells.part = "A"
        cells[x, 8] = halves(LOWER, ARM)
        cells.part = "W"
        cells[x + away, 8] = halves(LOWER, TYRE, MARK if frame == 0 else KEY)
        if frame == 0 and abs(x + 2 * away) <= 5:
            cells[x + 2 * away, 8] = halves(LOWER, TYRE)
    return cells


class Robot(Figure):
    alias, skin, profile = "robot", 108, 207
    parts = {"H": "head", "C": "chest", "A": "arm", "W": "wheel and its leg"}
    stand_width = 9
    helmet_up, armour_up, shield_up = 1, -1, -1
    hand = staticmethod(hand)
    walk = staticmethod(rolling)
    ski = staticmethod(skiing)
    strike = staticmethod(striking)
    fall = staticmethod(falling)

    @staticmethod
    def ride(angle, is_bee):
        return standing(angle, 0, 0, is_locked=is_bee)

    @staticmethod
    def skis(angle, state):
        return ski.ski_cells(angle, state, SKIS.get(angle, (4, 6)))

    @staticmethod
    def poles(angle, state):
        return ski.pole_cells(angle, state, POLES.get(angle))
