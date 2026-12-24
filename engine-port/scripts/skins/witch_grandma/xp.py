"""Reading, writing and drawing of REXPaint sheets (.xp) as numpy arrays.

A sheet is a list of layers. Each layer has three arrays, addressed [row, column]:
`glyph` (H, W), `fg` (H, W, 3) and `bg` (H, W, 3).
"""

import gzip
import struct
from dataclasses import dataclass
from pathlib import Path

import numpy as np

CELL = np.dtype([("glyph", "<u4"), ("fg", "u1", 3), ("bg", "u1", 3)])
MAGENTA = (255, 0, 255)
CYAN = (0, 255, 255)


@dataclass
class Layer:
    glyph: np.ndarray
    fg: np.ndarray
    bg: np.ndarray

    def copy(self):
        return Layer(self.glyph.copy(), self.fg.copy(), self.bg.copy())


def load(path):
    raw = Path(path).read_bytes()
    if raw[:2] == b"\x1f\x8b":
        raw = gzip.decompress(raw)
    version, count = struct.unpack_from("<iI", raw, 0)
    offset, layers = 8, []
    for _ in range(count):
        width, height = struct.unpack_from("<ii", raw, offset)
        cells = np.frombuffer(raw, CELL, width * height, offset + 8).reshape(width, height).T
        layers.append(Layer(cells["glyph"].copy(), cells["fg"].copy(), cells["bg"].copy()))
        offset += 8 + width * height * CELL.itemsize
    return version, layers


def save(path, version, layers):
    out = [struct.pack("<iI", version, len(layers))]
    for layer in layers:
        height, width = layer.glyph.shape
        cells = np.zeros((height, width), CELL)
        cells["glyph"], cells["fg"], cells["bg"] = layer.glyph, layer.fg, layer.bg
        out += [struct.pack("<ii", width, height), cells.T.tobytes()]
    # mtime=0: the same script always writes the same bytes.
    Path(path).write_bytes(gzip.compress(b"".join(out), 9, mtime=0))


def digit(glyph):
    character = chr(glyph) if glyph < 128 else " "
    if character.isdigit():
        return int(character)
    if character.isalpha():
        return ord(character.upper()) - 55
    return -1


@dataclass
class Geometry:
    angles: int
    anims: list
    width: int  # of a frame
    height: int

    @property
    def columns(self):
        return 2 * sum(self.anims)

    def origin(self, angle, column):
        return angle * self.height, column * self.width


def geometry(layers):
    meta = layers[0].glyph
    anims = []
    for column in range(1, meta.shape[1]):
        length = digit(int(meta[0, column]))
        if length <= 0:
            break
        anims.append(length)
    angles = digit(int(meta[0, 0]))
    columns = 2 * sum(anims)
    height, width = meta.shape
    assert angles > 0 and height % angles == 0 and width % columns == 0, (angles, anims, meta.shape)
    return Geometry(angles, anims, width // columns, height // angles)


def transparent(layers, index=2):
    """Masks (fg, bg) of the cells of one layer that the colour key makes transparent."""
    key, layer = layers[0].bg, layers[index]
    fg = (layer.fg == key).all(2)
    bg = (layer.bg == key).all(2)
    magenta = (layer.bg == MAGENTA).all(2)
    return fg | magenta, bg | magenta


class Font:
    def __init__(self, png):
        from PIL import Image

        image = np.asarray(Image.open(png).convert("RGBA")).astype(float)
        coverage = image[..., 3] if image[..., 3].min() < 255 else image[..., :3].mean(2)
        self.height, self.width = coverage.shape[0] // 16, coverage.shape[1] // 16
        self.masks = (
            coverage.reshape(16, self.height, 16, self.width).transpose(0, 2, 1, 3).reshape(256, self.height, self.width)
            / 255.0
        )


def draw(font, cells, backdrop=(88, 104, 88)):
    """Picture of a block of cells: a dict of glyph, fg, bg, fg_clear, bg_clear."""
    h, w = cells["glyph"].shape
    ground = np.broadcast_to(np.array(backdrop, float), (h, w, 3))
    fg = np.where(cells["fg_clear"][..., None], ground, cells["fg"])
    bg = np.where(cells["bg_clear"][..., None], ground, cells["bg"])
    masks = font.masks[cells["glyph"] & 255].transpose(0, 2, 1, 3)[..., None]
    picture = masks * fg[:, None, :, None, :] + (1 - masks) * bg[:, None, :, None, :]
    return picture.reshape(h * font.height, w * font.width, 3).astype(np.uint8)


def cut(layers, index, top, left, height, width):
    fg_clear, bg_clear = transparent(layers, index)
    part = (slice(top, top + height), slice(left, left + width))
    layer = layers[index]
    return {
        "glyph": layer.glyph[part].copy(),
        "fg": layer.fg[part].copy(),
        "bg": layer.bg[part].copy(),
        "fg_clear": fg_clear[part].copy(),
        "bg_clear": bg_clear[part].copy(),
    }
