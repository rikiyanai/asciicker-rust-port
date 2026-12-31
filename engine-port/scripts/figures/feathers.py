"""Feathers: a penguin with a red rubber glove on its head, small eyes, an orange beak, a long neck, a
white belly, flippers and flat pink feet.

Drawn from pictures of the model that the operator gave. Places are (column, row) from the crown, which
is where the fingers of the glove end. Everything to the left is what is to the right in a mirror.
"""

from common import *  # noqa: F403
from figure import Figure

RUBBER = (204, 0, 0)
COAT, FLIPPER = (51, 51, 51), (0, 0, 0)
BELLY, EYE, BEAK, FEET = (255, 255, 255), (255, 255, 255), (255, 153, 0), (255, 102, 102)

TO_THE_RIGHT = {W: E, SW: SE, NW: NE}


def hand(angle, is_right):
    return 2 if is_right else -2


def glove(cells):
    cells.part = "G"
    cells[-1, 0], cells[1, 0] = halves(LEFT, RUBBER), halves(RIGHT, RUBBER)
    cells[0, 0] = text("║", RUBBER)
    cells[-1, 1], cells[0, 1], cells[1, 1] = halves(RIGHT, RUBBER), full(RUBBER), halves(LEFT, RUBBER)


def body(cells, angle, eyes='"'):
    """Head, neck and trunk, without flippers and feet."""
    glove(cells)
    cells.part = "H"
    for y in (2, 3):
        cells[-1, y], cells[0, y], cells[1, y] = halves(RIGHT, COAT), full(COAT), halves(LEFT, COAT)
    cells.part = "T"
    cells[-1, 4], cells[0, 4], cells[1, 4] = full(COAT), full(COAT), full(COAT)
    for y in (5, 6, 7):
        for x in (-1, 0, 1):
            cells[x, y] = full(COAT)
    if angle in (S, SE):
        cells.part = "H"
        cells[0, 2] = text(eyes, EYE, COAT)
        if angle == S:
            cells[0, 3] = text("▼", BEAK, COAT)
        else:
            cells[1, 2] = halves(LEFT, COAT)
            cells[1, 3] = halves(LEFT, BEAK)
        cells.part = "T"
        if angle == S:
            cells[0, 4] = halves(LOWER, BELLY, COAT)
            for y in (5, 6):
                cells[-1, y], cells[0, y] = halves(RIGHT, BELLY, COAT), full(BELLY)
                cells[1, y] = halves(LEFT, BELLY, COAT)
            cells[0, 7] = halves(UPPER, BELLY, COAT)
        else:
            cells[1, 4] = halves(LOWER, BELLY, COAT)
            for y in (5, 6):
                cells[0, y], cells[1, y] = halves(RIGHT, BELLY, COAT), full(BELLY)
            cells[1, 7] = halves(UPPER, BELLY, COAT)
    elif angle == E:
        cells.part = "H"
        cells[0, 2] = text("∙", EYE, COAT)
        cells[1, 3] = text("►", BEAK)
        cells.part = "T"
        cells[1, 4] = halves(LEFT, COAT)
        for y in (5, 6):
            cells[1, y] = halves(RIGHT, BELLY, COAT)
    elif angle == NE:
        cells.part = "H"
        cells[1, 3] = text("-", BEAK)


def flipper(cells, angle, is_right, is_out):
    """Hangs beside the trunk, or stands out from it."""
    side = 1 if is_right else -1
    cells.part = "F"
    x = 2 * side
    half, other = (LEFT, RIGHT) if is_right else (RIGHT, LEFT)
    if is_out:
        cells[x, 5] = full(FLIPPER)
        cells[x, 6], cells[3 * side, 6] = halves(other, FLIPPER), halves(half, FLIPPER)
    else:
        cells[x, 5], cells[x, 6], cells[x, 7] = (
            halves(half, FLIPPER), full(FLIPPER), halves(half, FLIPPER))


def side_flipper(cells, swing):
    """The one in front of the trunk; `swing` is 1 when it is ahead."""
    cells.part = "F"
    cells[0, 5] = full(FLIPPER)
    cells[swing, 6] = full(FLIPPER)


def feet(cells, angle, step):
    """`step` is 1 or -1 while the right or the left foot is off the ground."""
    cells.part = "L"
    if angle == E and step == 0:
        cells[0, 8], cells[1, 8] = halves(UPPER, FEET), halves(UPPER, FEET)
        return
    for x, is_up in ((-1, step < 0), (1, step > 0)):
        if is_up:
            cells[x, 7] = halves(LOWER, FEET, cells[x, 7][1])
        else:
            cells[x, 8] = halves(UPPER, FEET)


def standing(angle, step=0, swing=0, eyes='"'):
    if angle in TO_THE_RIGHT:
        return mirrored(standing(TO_THE_RIGHT[angle], -step, swing, eyes))
    cells = Cells()
    body(cells, angle, eyes)
    if angle == E:
        side_flipper(cells, swing)
    else:
        flipper(cells, angle, False, swing != 0)
        flipper(cells, angle, True, swing != 0)
    feet(cells, angle, step)
    return cells


# It waddles: a foot goes up, the flippers go out, and then the other foot.
STEPS = (1, 1, 0, 0, -1, -1, 0, 0)
SWINGS = (1, 1, 1, 0, -1, -1, -1, 0)


def waddling(angle, frame):
    if frame == 0:
        return standing(angle)
    return standing(angle, STEPS[frame - 1], SWINGS[frame - 1])


def skiing(angle, frame):
    if angle in TO_THE_RIGHT:
        state = ski.STATES[1, 8][frame]
        # The strides of the poles are not mirrored, so the flippers must not be.
        if angle != W:
            state = {"A": "B", "B": "A"}.get(state, state)
        return mirrored(gliding(TO_THE_RIGHT[angle], state))
    return gliding(angle, ski.STATES[1, 8][frame])


def gliding(angle, state):
    cells = Cells()
    body(cells, angle)
    cells.part = "F"
    if angle == E:
        if state == "A":
            cells[0, 5], cells[1, 5] = full(FLIPPER), full(FLIPPER)
        else:
            cells[0, 5], cells[-1, 6] = full(FLIPPER), full(FLIPPER)
    else:
        for side, raised in ((-1, "A"), (1, "B")):
            half = LEFT if side > 0 else RIGHT
            top = 4 if state == raised else 5
            cells[2 * side, top] = halves(half, FLIPPER)
            cells[2 * side, top + 1] = halves(half, FLIPPER)
    return cells


def striking(angle, frame, grips, is_locked=False):
    grip = grips.get((angle, frame))
    if angle in TO_THE_RIGHT:
        there = {(TO_THE_RIGHT[angle], frame): (-grip[0], grip[1])} if grip else {}
        return mirrored(striking(TO_THE_RIGHT[angle], frame, there, is_locked))
    cells = Cells()
    body(cells, angle)
    if not is_locked:
        feet(cells, angle, 0)
    x, y = grip or (0, 6)
    cells.part = "F"
    if angle == E:
        cells[0, 5] = full(FLIPPER)
        way = (x > 0) - (x < 0)
        for row in range(min(y, 5), max(y, 5) + 1):
            if way:
                cells[way, row] = full(FLIPPER)
        cells[x, y] = full(FLIPPER)
        return cells
    for right in (False, True):
        if not grip or abs(x) < 2 or right != (x > 0):
            flipper(cells, angle, right, False)
    if not grip:
        return cells
    cells.part = "F"
    if abs(x) < 2:
        for place in range(-2, x + 1):
            cells[place, min(y, 6)] = full(FLIPPER)
        return cells
    half = LEFT if x > 0 else RIGHT
    for row in range(min(y, 5), max(y, 5) + 1):
        cells[x, row] = full(FLIPPER) if row == y else halves(half, FLIPPER)
    return cells


def falling(angle, frame):
    """It sinks onto its feet and falls on its back."""
    if frame == 4:
        return standing(angle)
    if frame == 3:
        return moved(standing(angle, 0, 1), 1, without=(7,))
    if frame == 2:
        return moved(standing(angle, 0, 1), 2, without=(4, 7))
    if frame == 1:
        return moved(standing(angle, 0, 1, eyes="-"), 4, without=(4, 5, 7, 8))
    if angle in TO_THE_RIGHT:
        return mirrored(falling(TO_THE_RIGHT[angle], 0))
    cells = Cells()
    cells.part = "L"
    cells[-4, 7], cells[-4, 6] = halves(RIGHT, FEET), halves(RIGHT, FEET)
    cells.part = "T"
    for x in range(-3, 1):
        cells[x, 7], cells[x, 8] = full(COAT), full(COAT)
    cells[-3, 8] = halves(UPPER, COAT)
    for x in range(-3, 1):
        cells[x, 6] = halves(LOWER, BELLY if x > -3 else COAT)
        if x in (-2, -1):
            cells[x, 7] = halves(UPPER, BELLY, COAT)
    cells[0, 6] = halves(LOWER, COAT)
    cells.part = "F"
    cells[-1, 8], cells[0, 8] = full(FLIPPER), full(FLIPPER)
    cells.part = "H"
    cells[1, 7], cells[2, 7] = full(COAT), text("x", EYE, COAT)
    cells[1, 8], cells[2, 8] = halves(UPPER, COAT), halves(UPPER, COAT)
    cells[2, 6] = text("▲", BEAK)
    cells.part = "G"
    cells[3, 7], cells[3, 8] = full(RUBBER), halves(UPPER, RUBBER)
    cells[4, 7] = text("═", RUBBER)
    cells[4, 6], cells[4, 8] = halves(LOWER, RUBBER), halves(UPPER, RUBBER)
    return cells


class Feathers(Figure):
    alias, skin, profile = "feathers", 109, 208
    parts = {"G": "red glove", "H": "head and beak", "T": "trunk", "F": "flipper", "L": "foot"}
    helmet_up, armour_up = -1, -2
    more_adjustments = (
        # The helmet goes over the palm of the glove, and the fingers are inside.
        {"item": "normal_helmet",
         "families": ["stand", "wolf-rider"], "covers": [[0, -1], [0, 1]]},
        {"item": "normal_helmet",
         "families": ["ski", "attack", "ski-attack", "wolf-attack-rider", "bee-rider"],
         "covers": [[-1, -1], [-1, 1]]},
        {"item": "normal_helmet", "families": ["death"], "frames": [4], "covers": [[0, -1], [0, 1]]},
    )
    hand = staticmethod(hand)
    walk = staticmethod(waddling)
    ski = staticmethod(skiing)
    strike = staticmethod(striking)
    fall = staticmethod(falling)

    @staticmethod
    def ride(angle, is_bee):
        return standing(angle)
