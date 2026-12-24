"""Records what the original PNG import makes of generated images, for tests/imports.rs.

    python record_imports.py ORIGINAL OUT.jsonl.gz

ORIGINAL is a copy of the C++ game with scripts/ and assets/fonts, which the import writes its
intermediate files into. Mistakes that the port does not repeat are corrected here first, see
FIXES. Needs Pillow, NumPy and jsonschema, and some minutes for the color table of the original.
"""

import base64
import contextlib
import gzip
import hashlib
import importlib.util
import io
import json
import os
import random
import sys
import tempfile
from pathlib import Path

# Its threads reserve hundreds of megabytes.
os.environ["OPENBLAS_NUM_THREADS"] = "1"

EDGES = '''
def is_clear(pixel):
    return pixel[0] > 240 and pixel[1] < 15 and pixel[2] > 240


def edge_cell(src, processor):
    """Half a cell, or all if there is no transparent half."""
    tables = processor._pal, processor._hack, processor._lut, processor._step
    solid = [pixel for pixel in src if not is_clear(pixel)]
    mean = tuple(_enc(sum(_dec(pixel[c]) for pixel in solid) // len(solid)) for c in range(3))
    a, b, c, d = map(is_clear, src)
    for clear, glyph in ((a and b, 220), (c and d, 223), (a and c, 222), (b and d, 221)):
        if clear:
            r, g, b = ((part + processor._step // 2) // processor._step for part in mean)
            steps = 255 // processor._step + 1
            slot = int(processor._lut[r + g * steps + b * steps * steps])
            color = tuple(int(part) for part in processor._pal[slot >> 16 & 255])
            return glyph, color, (255, 0, 255)
    return _do_subcell([mean if is_clear(pixel) else pixel for pixel in src], *tables)[0]
'''

FIXES = {
    "scripts.pipeline.dispatch": [
        # Small frames that are not whole cells were refused.
        ("if _max_frame_dim > _auto_threshold:",
         "if _max_frame_dim > _auto_threshold or any("
         "f.width % CELL_SIZE or f.height % CELL_SIZE for f in frames):"),
    ],
    "scripts.pipeline.processor": [
        # Which of two equally frequent colors came first depended on the processor.
        ("np.argsort(counts)[::-1]", "np.argsort(counts, kind='stable')[::-1]"),
    ],
    "scripts.pipeline.processor_subcell": [
        # What was wrong with a cell also changed transparent pixels around the sprite.
        ("if 0 <= px < w and 0 <= py < h:",
         "if 0 <= px < w and 0 <= py < h and not is_clear(pixels[py, px]):"),
        # Transparent pixels in the cells of the edge were mixed with the others as pink.
        ("                cell, dev = _do_subcell(src",
         """                if any(map(is_clear, src)):
                    grid[y // 2][x // 2] = edge_cell(src, self)
                    continue
                cell, dev = _do_subcell(src"""),
        ("def _apply_atkinson_error(", EDGES + "\n\ndef _apply_atkinson_error("),
    ],
    # Last, because it takes functions of the others.
    "scripts.pipeline.pipeline": [
        # Frames with odd sizes lost a line, or got a black one.
        ("max(2, round(frame.width / 2) * 2)", "(frame.width + 1) // 2 * 2"),
        ("max(2, round(frame.height / 2) * 2)", "(frame.height + 1) // 2 * 2"),
        ("Image.new(frame.mode, (aligned_w, aligned_h))",
         "Image.new(frame.mode, (aligned_w, aligned_h), (255, 0, 255))"),
    ],
}


def fix(name, changes):
    """Import a module with corrections."""
    spec = importlib.util.find_spec(name)
    text = Path(spec.origin).read_text(encoding="utf8")
    for wrong, right in changes:
        assert text.count(wrong) == 1, wrong
        text = text.replace(wrong, right)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    exec(compile(text, spec.origin, "exec"), module.__dict__)


def images(dice):
    """Blobs on a transparent or plain background, alone or in rows."""
    from PIL import Image, ImageDraw
    for number in range(48):
        columns, rows = dice.choice([(1, 1), (1, 1), (1, 1), (2, 1), (3, 1), (2, 2), (4, 3)])
        w, h = dice.choice([(12, 12), (24, 24), (16, 20), (dice.randrange(9, 60),
                                                           dice.randrange(9, 60))])
        gap = dice.choice([0, 1, 4, 9])
        mode = ["RGBA", "RGB", "RGB", "P", "L", "LA"][number % 6]
        plain = tuple(dice.randrange(256) for _ in range(3))
        size = (columns * (w + gap) + gap, rows * (h + gap) + gap)
        image = Image.new("RGBA", size, plain + (0 if "A" in mode else 255,))
        pen = ImageDraw.Draw(image)
        for row in range(rows):
            for column in range(columns):
                x, y = gap + column * (w + gap), gap + row * (h + gap)
                for _ in range(dice.randrange(1, 6)):
                    left, right = sorted(dice.randrange(w) for _ in range(2))
                    top, bottom = sorted(dice.randrange(h) for _ in range(2))
                    color = tuple(dice.randrange(256) for _ in range(3)) + (255,)
                    draw = dice.choice([pen.ellipse, pen.rectangle])
                    draw([x + left, y + top, x + right, y + bottom], fill=color)
        if dice.random() < 0.3:
            for _ in range(size[0] * size[1] // 5):
                at = dice.randrange(size[0]), dice.randrange(size[1])
                old = image.getpixel(at)
                noise = tuple(min(max(v + dice.randrange(-30, 31), 0), 255) for v in old[:3])
                image.putpixel(at, noise + old[3:])
        yield image.convert(mode) if mode != "P" else image.convert("RGB").quantize(32)
    yield Image.new("RGBA", (20, 20), (9, 9, 9, 0))


def digest(layer):
    data = bytearray()
    for row in layer.data:
        for glyph, fg, bg in row:
            data += bytes((glyph, *fg, *bg))
    return [layer.width, layer.height, hashlib.sha256(data).hexdigest()[:12]]


def nearest(image, w, h):
    from PIL import Image
    small = Image.new("RGB", (w, h))
    for y in range(h):
        for x in range(w):
            at = (2 * x + 1) * image.width // (2 * w), (2 * y + 1) * image.height // (2 * h)
            small.putpixel((x, y), image.getpixel(at))
    return small


def half_blocks(tool, image, size, folder, XPFile):
    path = tool["raw_pixel_import"](image, "raw", size, folder)
    # The first two layers are not compared: they have the metadata in the wrong one.
    return digest(XPFile(path).layers[2])


def main():
    original, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    sys.dont_write_bytecode = True
    os.chdir(original)
    sys.path.insert(0, str(original))
    from PIL import Image
    for name, changes in FIXES.items():
        fix(name, changes)
    from scripts.pipeline.quality_gates import run_output_quality_gates
    from scripts.pipeline.service.adapters import ImportRequest
    from scripts.pipeline.service.asset_service import AssetService
    from scripts.pipeline.xp_core import XPFile, XPLayer
    text = (original / "scripts/pipeline/xp_tool.py").read_text(encoding="utf8")
    start = text.index("def raw_pixel_import(")
    tool = {"os": os, "Image": Image, "XPFile": XPFile, "XPLayer": XPLayer,
            "nearest": nearest}
    text = text[start:text.index("\nclass ", start)]
    # Pillow adds up rounding errors, so that it misses pixels that are exactly in the middle.
    wrong = "src.resize((chars_w, chars_h), Image.NEAREST)"
    assert text.count(wrong) == 1
    exec(text.replace(wrong, "nearest(src, chars_w, chars_h)"), tool)
    service = AssetService()
    with open(out, "wb") as file, gzip.GzipFile(fileobj=file, mode="wb", mtime=0) as packed, \
            tempfile.TemporaryDirectory() as folder:
        for number, image in enumerate(images(random.Random(1))):
            path = Path(folder) / f"{number}.png"
            image.save(path)
            entry = {"mode": image.mode, "png": base64.b64encode(path.read_bytes()).decode()}
            # The background is always detected: with an alpha channel that was not used the
            # dialog told the import not to look for one.
            request = ImportRequest(
                name=f"{Path(folder).name}-{number}", source_path=str(path), source_type="file",
                angles=1, frames=[1], render_resolution=24, import_mode="as_is", source_projs=1,
                reflection_policy="generate", downscale_policy="off", background=None)
            said = io.StringIO()
            with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
                try:
                    try:
                        xp_path = service.import_png_to_xp(request).xp_path
                    except ValueError as error:
                        # The file is there, but the result was found doubtful.
                        if "quality gate" not in str(error):
                            raise
                        entry["doubt"] = str(error).split(": ")[1].split(".")[0]
                        xp_path = str(error).split("XP file: ")[1]
                    xp = XPFile(str(xp_path))
                    entry["metadata"] = xp.get_metadata()
                    entry["layers"] = [digest(layer) for layer in xp.layers]
                except Exception as error:
                    entry["error"] = str(error)
                size = 1 + number % 3
                entry["half_blocks"] = [size, half_blocks(tool, image, size, folder, XPFile)]
            packed.write(json.dumps(entry, separators=(",", ":")).encode() + b"\n")
            print(number, image.mode, image.size, entry.get("metadata"), entry.get("error"),
                  entry.get("doubt"), file=sys.stderr)


if __name__ == "__main__":
    main()
