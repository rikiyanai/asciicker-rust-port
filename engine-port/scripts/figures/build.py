#!/usr/bin/env python3
"""Draw the playable figures that have no other source: Cooker, the robot and Feathers.

    build.py SPRITES                 write the sheets and profiles into SPRITES
    build.py SPRITES --check         only compare what is there
    build.py SPRITES --contract DIR  write which part owns each cell, by coordinates
"""

import gzip
import json
import sys
from pathlib import Path

from common import contract
from cooker import Cooker
from feathers import Feathers
from robot import Robot


def content(name, raw):
    # Compressors differ, and so do the ends of lines; the contents must not.
    return gzip.decompress(raw) if name.endswith(".xp") else raw.replace(b"\r\n", b"\n")


def main():
    sprites, wrong = Path(sys.argv[1]), []
    for figure in (Cooker(), Robot(), Feathers()):
        sheets, files = figure.build(sprites)
        if "--contract" in sys.argv[2:]:
            folder = Path(sys.argv[sys.argv.index("--contract") + 1])
            parts = figure.parts | {"P": "pole", "K": "ski"}
            text = json.dumps(contract(sheets, files, parts), indent=1)
            (folder / f"{figure.alias}-contract.json").write_text(text, "utf8")
            continue
        for name, data in files.items():
            path = sprites / name
            if "--check" not in sys.argv[2:]:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
            elif not path.is_file() or content(name, path.read_bytes()) != content(name, data):
                wrong.append(name)
    if wrong:
        sys.exit(f"not what these scripts draw: {', '.join(wrong)}")
    print("figures: done")


if __name__ == "__main__":
    main()
