#!/usr/bin/env python3
"""Make moving pictures of the films that `write_films` of tests/figure_pictures.rs has written.

    gifs.py FILMS OUT    one GIF for each folder of FILMS, and a slow one of the motions

Needs Pillow.
"""

import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from PIL import Image

FRAMES = 192
CELL = 12
ACROSS = 4
GAP = 4
FONT = Path(__file__).parents[2] / "assets/fonts/cp437_12x12.png"
# The game shows 30 ticks per second, and a GIF counts hundredths of a second.
SPEEDS = {"": [30, 30, 40], "-slow": [100, 100, 100]}


def write(picture, text, x, y, font):
    for i, letter in enumerate(text):
        column, row = ord(letter) % 16 * CELL, ord(letter) // 16 * CELL
        letter = font.crop((column, row, column + CELL, row + CELL))
        picture.paste((255, 255, 255), (x + i * CELL, y), letter)


def frames(folder):
    """The frames of a folder: its films side by side, each with its name above it."""
    films = sorted(folder.glob("*.png"))
    strips = [Image.open(film).convert("RGB") for film in films]
    width, height = strips[0].width, strips[0].height // FRAMES
    font = Image.open(FONT).convert("RGBA")
    # Either the letters are the opaque part or the bright one.
    font = font.getchannel("A") if font.getextrema()[3][0] < 255 else font.convert("L")
    across, down = ACROSS, -(-len(strips) // ACROSS)
    step = (width + GAP, height + 2 * CELL + GAP)
    blank = Image.new("RGB", (across * step[0] - GAP, down * step[1] - GAP), (16, 16, 24))
    places = [(i % across * step[0], i // across * step[1]) for i in range(len(strips))]
    for film, (x, y) in zip(films, places):
        write(blank, film.stem.split(" ", 1)[1], x + CELL // 2, y + CELL // 2, font)
    for i in range(FRAMES):
        frame = blank.copy()
        for strip, (x, y) in zip(strips, places):
            part = strip.crop((0, i * height, width, (i + 1) * height))
            frame.paste(part, (x, y + 2 * CELL))
        yield frame


def make(folder, out):
    """Write the GIFs of a folder and tell about them."""
    # Most frames come more than once; colours and pixels are looked up once for each.
    known, pictures, colors = {}, [], set()
    for picture in frames(folder):
        raw = picture.tobytes()
        if raw not in known:
            known[raw] = picture
            colors.update(color for _, color in picture.getcolors(1 << 24))
        pictures.append(raw)
    if len(colors) > 256:
        raise ValueError(f"{folder.name}: {len(colors)} colours are too many for a GIF")
    palette = Image.new("P", (1, 1))
    palette.putpalette([part for color in sorted(colors) for part in color])
    for raw, picture in known.items():
        known[raw] = picture.quantize(palette=palette, dither=Image.Dither.NONE)
        if known[raw].convert("RGB").tobytes() != raw:
            raise ValueError(f"{folder.name}: the colours change")
    pictures = [known[raw] for raw in pictures]
    told = []
    for speed, times in SPEEDS.items():
        if speed and not folder.name.endswith("-motion"):
            continue
        path = out / f"{folder.name}{speed}.gif"
        times = [times[i % 3] for i in range(FRAMES)]
        pictures[0].save(path, save_all=True, append_images=pictures[1:], duration=times, loop=0)
        told.append(f"{path.name} {pictures[0].size} {len(colors)} colours {path.stat().st_size // 1024} KB")
    return "\n".join(told)


def main():
    films, out = map(Path, sys.argv[1:])
    out.mkdir(parents=True, exist_ok=True)
    folders = sorted(path for path in films.iterdir() if path.is_dir())
    with ProcessPoolExecutor(max_workers=6) as pool:
        for told in pool.map(make, folders, [out] * len(folders)):
            print(told)


if __name__ == "__main__":
    main()
