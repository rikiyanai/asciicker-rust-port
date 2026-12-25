#!/usr/bin/env python3
"""Fetches the maps that only the Y92 repository has, from a checkout of it.

    python scripts/import_y92_maps.py ../../asciicker-Y9-2 [REVISION]

- CASTLE ISLAND: the original map with an island in the north. Y92 keeps the castle, its bridge,
  the lighthouse and two statues beside the map; here they become meshes of the map.
- SCULPTURE GARDEN, if it was built in the checkout (Y92 does not have it in git).

Both go to assets/a3d, which is not in git. Some statues are for non-commercial use only and need
their authors named: see the folders *.licenses before showing the maps to others.
Only reads the checkout. Needs git and nothing but Python.
"""

import json
import shutil
import struct
import subprocess
import sys
from pathlib import Path

ASSETS = "godot_project/assets"
TARGET = Path(__file__).resolve().parent.parent / "assets/a3d"
PATCH_BYTES, MATERIAL_BYTES = 188, 256 * 512
CELLS = 8  # width of a patch
HEIGHT_SCALE = 16
# Drawn, in the tree of the map, no story.
FLAGS, NO_STORY = 3, -1
# Rock and moss, for meshes that only name them.
MATERIALS = {210: (0.4, 0.385, 0.365), 211: (0.33, 0.44, 0.22)}

STATUES = """Pieta (pieta_statue.akm): "Pieta" by re1monsen, CC BY 4.0, reduced and colored anew,
https://sketchfab.com/3d-models/pieta-1c7dfd9f5f68492a80700c30ea124d2c

Hand (female_hand.akm): "Female hand" by deep3dstudio, CC BY-NC 4.0, not for commercial use,
reduced and colored anew,
https://sketchfab.com/3d-models/female-hand-3e9b8ad1942048e3a267d92fb1124d46
"""


class Terrain:
    """Heights of a map. Y92 counts places from its middle."""

    def __init__(self, data: bytes):
        self.header, count = struct.unpack_from("<II", data, 4)
        self.patches = {}
        for i in range(count):
            at = self.header + i * PATCH_BYTES
            x, y = struct.unpack_from("<ii", data, at)
            self.patches[x, y] = struct.unpack_from("<25H", data, at + 136)
        self.end = self.header + count * PATCH_BYTES
        ends = [(min(axis), max(axis)) for axis in zip(*self.patches)]
        self.middle = [(low + (high - low + 1) / 2) * CELLS for low, high in ends]

    def height(self, x: float, y: float) -> float:
        px, py = int(x // CELLS), int(y // CELLS)
        fx, fy = [(v / CELLS - p) * 4 for v, p in ((x, px), (y, py))]
        i, j = min(int(fx), 3), min(int(fy), 3)
        fx, fy = fx - i, fy - j
        at = lambda dx, dy: self.patches[px, py][(j + dy) * 5 + i + dx]
        below = at(0, 0) * (1 - fx) + at(1, 0) * fx
        above = at(0, 1) * (1 - fx) + at(1, 1) * fx
        return (below * (1 - fy) + above * fy) / HEIGHT_SCALE


def akm(points: list, faces: list) -> bytes:
    """A mesh: points with their colors, faces of three."""
    lines = ["ply", "format ascii 1.0", "comment engine-port/scripts/import_y92_maps.py"]
    lines += [f"element vertex {len(points)}"]
    lines += [f"property float {axis}" for axis in "xyz"]
    lines += [f"property uchar {color}" for color in ("red", "green", "blue", "alpha")]
    lines += [f"element face {len(faces)}", "property list uchar uint vertex_indices", "end_header"]
    lines += ["%.4f %.4f %.4f %d %d %d 0" % (*place, *color) for place, color in points]
    lines += ["3 %d %d %d" % tuple(face) for face in faces]
    return ("\n".join(lines) + "\n").encode()


def mesh_of(product: dict) -> bytes:
    """Four corners for a face, x, height, y and a number each: the first is the material."""
    mats = product["mats"]
    colors = MATERIALS if isinstance(mats, dict) else {mat["id"]: mat["color"] for mat in mats}
    points, faces = [], []
    index = {}
    rows = product["rows"]
    for face in range(0, len(rows), 16):
        color = colors[round(rows[face + 3])]
        color = tuple(round(255 * v) for v in color)
        corners = []
        for corner in range(face, face + 16, 4):
            x, z, y, _ = rows[corner : corner + 4]
            point = ((round(x, 4), round(y, 4), round(z, 4)), color)
            corners.append(index.setdefault(point, len(index)))
        for triangle in (corners[:3], [corners[0], *corners[2:]]):
            if len(set(triangle)) == 3:
                faces.append(triangle)
    return akm(list(index), faces)


def boxes(parts: list) -> bytes:
    points, faces = [], []
    for part in parts:
        first = len(points)
        color = (round(255 * part["shade"] / 15),) * 3
        low, high = [
            [part["center"][i] + side * part["size"][i] / 2 for i in range(3)] for side in (-1, 1)
        ]
        for i in range(8):
            x, z, y = [(high if i >> axis & 1 else low)[axis] for axis in range(3)]
            points.append(((x, y, z), color))
        # Bits of a corner: x, height, y.
        for a, b, c, d in ((0, 1, 5, 4), (2, 6, 7, 3), (0, 2, 3, 1), (4, 5, 7, 6), (0, 4, 6, 2), (1, 3, 7, 5)):
            faces += [[first + a, first + b, first + c], [first + a, first + c, first + d]]
    return akm(points, faces)


def instance(mesh: str, name: str, x: float, y: float, height: float) -> bytes:
    """As it stands in a map: the matrix is column by column."""
    matrix = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, HEIGHT_SCALE, 0, x, y, height * HEIGHT_SCALE, 1]
    texts = [struct.pack("<i", len(text)) + text.encode() for text in (mesh, name)]
    return b"".join(texts) + struct.pack("<16dii", *matrix, FLAGS, NO_STORY)


def castle_island(read) -> None:
    data = read("maps/game_map_y8.a3d")
    terrain = Terrain(data)
    landmarks = json.loads(read("world_mesh/authored_landmarks.json"))
    folder = TARGET / "castle_island.meshes"
    folder.mkdir(parents=True, exist_ok=True)
    added = []
    for name, entry in landmarks["placements"].items():
        x, y = [v + middle for v, middle in zip(entry["xz"], terrain.middle)]
        base = entry["base_y"] if "base_y" in entry else terrain.height(x, y) - entry["sink"]
        if "mesh" in entry:
            mesh = mesh_of(json.loads(read(entry["mesh"].removeprefix("assets/"))))
        else:
            mesh = boxes(entry["boxes"])
        (folder / f"{name}.akm").write_bytes(mesh)
        added.append(instance(f"{name}.akm", name, x, y, base))
        print(f"  {name} at {x:.1f}, {y:.1f}")
    world = terrain.end + MATERIAL_BYTES
    version, count = struct.unpack_from("<ii", data, world)
    if version != -4:
        raise SystemExit(f"game_map_y8.a3d has version {version}, not -4")
    head = data[:world] + struct.pack("<ii", version, count + len(added))
    (TARGET / "castle_island.a3d").write_bytes(head + b"".join(added) + data[world + 8 :])
    licenses = TARGET / "castle_island.licenses"
    licenses.mkdir(exist_ok=True)
    (licenses / "STATUES.txt").write_text(STATUES, encoding="utf-8")


def sculpture_garden(assets: Path) -> bool:
    name = "sculpture_garden"
    if not (assets / f"maps/{name}.a3d").is_file():
        return False
    shutil.copy(assets / f"maps/{name}.a3d", TARGET)
    shutil.copy(assets / f"world_mesh/{name}.collision_passthrough.v1.json", TARGET)
    for folder, files in (("meshes", "*.akm"), ("licenses", "*")):
        target = TARGET / f"{name}.{folder}"
        target.mkdir(exist_ok=True)
        for file in (assets / f"world_mesh/{name}.{folder}").glob(files):
            shutil.copy(file, target)
    return True


def main() -> None:
    if len(sys.argv) not in (2, 3):
        raise SystemExit(__doc__)
    checkout = Path(sys.argv[1])
    revision = sys.argv[2] if len(sys.argv) == 3 else "HEAD"

    def read(file: str) -> bytes:
        command = ["git", "-C", str(checkout), "show", f"{revision}:{ASSETS}/{file}"]
        return subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout

    TARGET.mkdir(parents=True, exist_ok=True)
    print("CASTLE ISLAND")
    castle_island(read)
    has_garden = sculpture_garden(checkout / ASSETS)
    print("SCULPTURE GARDEN" if has_garden else "SCULPTURE GARDEN: not built in that checkout")


if __name__ == "__main__":
    main()
