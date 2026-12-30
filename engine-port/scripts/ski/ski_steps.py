#!/usr/bin/env python3
"""Write the steps on skis that both games are tested with.

    ski_steps.py FILE

The formulas are written here a second time, in double precision and apart from the ones of the
games (`crates/sim/src/movement/ski.rs` and `server/mp_ski.h` of the CP437 game), so that the file
does not only say what one of them does. Each line: speed x y, facing, wish x y, slope x y, then the
speed, the facing and whether the skier pushes after one step of 0.9 frames.
"""

import math
import random
import sys

FRAMES = 0.9


def wrap(angle):
    while angle > 180:
        angle -= 360
    while angle < -180:
        angle += 360
    return angle


def step(vx, vy, facing, wx, wy, sx, sy):
    def ways(angle):
        s, c = math.sin(math.radians(angle)), math.cos(math.radians(angle))
        return (s, -c), (c, s)

    wish = min(math.hypot(wx, wy), 1.0)
    ahead, _ = ways(facing)
    speed = vx * ahead[0] + vy * ahead[1]
    toward = (wx * ahead[0] + wy * ahead[1]) / math.hypot(wx, wy) if wish >= 0.01 else 0.0
    brakes = wish >= 0.01 and toward < -0.5 and speed >= 1.5
    if wish >= 0.01 and not brakes:
        turn = wrap(math.degrees(math.atan2(wy, wx)) + 90 - facing)
        most = (15 if speed < 1.5 else max(10 - 0.35 * speed, 3)) * FRAMES
        facing = wrap(facing + max(-most, min(most, turn)))
    ahead, side = ways(facing)
    along = vx * ahead[0] + vy * ahead[1]
    across = vx * side[0] + vy * side[1]
    kept = across * 0.75**FRAMES
    if along > 0 and not brakes:
        along += (abs(across) - abs(kept)) * 0.5
    rise = sx * ahead[0] + sy * ahead[1]
    pull = -rise / (1 + rise * rise)
    along += pull * FRAMES
    pushes = wish >= 0.01 and not brakes and toward > 0.5 and along < 10.5 * wish
    if pushes:
        along += wish * min(1 - along / (10.5 * wish), 1) * FRAMES
    if brakes:
        along = max(along - 0.6 * wish * FRAMES, 0)
    along *= 0.985**FRAMES
    along = math.copysign(max(abs(along) - 0.03 * FRAMES, 0), along)
    if wish < 0.01 and abs(along) < 0.5 and abs(kept) < 0.5 and abs(pull) <= 0.08:
        return 0.0, 0.0, facing, 0
    along = max(-20, min(20, along))
    x, y = (along * ahead[i] + kept * side[i] for i in (0, 1))
    return x, y, facing, int(pushes)


def main():
    rng = random.Random(605)
    lines = []

    def add(*start):
        start = [round(v, 4) for v in start]
        lines.append(" ".join(f"{v:.4f}" for v in [*start, *step(*start)[:3]]) + f" {step(*start)[3]}")

    for i in range(480):
        facing = rng.uniform(-180, 180)
        # Along the skis, as most of the time, or anywhere.
        way = math.radians(facing + (rng.uniform(-20, 20) if i % 3 else rng.uniform(-180, 180)))
        speed = rng.choice([0, rng.uniform(0, 2), rng.uniform(0, 20)])
        wish, to = rng.choice([0, 1, rng.uniform(0.05, 1)]), rng.uniform(-math.pi, math.pi)
        rise, up = rng.choice([0, rng.uniform(0, 0.1), rng.uniform(0, 1.5)]), rng.uniform(-math.pi, math.pi)
        add(speed * math.sin(way), -speed * math.cos(way), facing, wish * math.cos(to),
            wish * math.sin(to), rise * math.cos(up), rise * math.sin(up))
    with open(sys.argv[1], "w", encoding="ascii", newline="\n") as file:
        file.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
