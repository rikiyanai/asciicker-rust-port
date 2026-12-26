#!/usr/bin/env python3
"""Fetches the maps that only the Y92 repository has, from a checkout of it.

    python scripts/import_y92_maps.py ../../asciicker-Y9-2 [--revision R] [--shallot CHECKOUT]

- CASTLE ISLAND: the original map with an island in the north. Y92 keeps the castle, its bridge,
  the lighthouse and two statues beside the map; here they become meshes of the map. So do the
  church, the cathedral, the rocks and the chapel with its garden, of which Y92 has the shapes
  without their materials: those are in y92_materials.json, in the order of the faces. They and
  the crowns of the trees come from trueff-shallot, where all of that is drawn; with a checkout of
  it the trees get their crowns.
- SCULPTURE GARDEN, if it was built in the checkout (Y92 does not have it in git).
- STATUE GARDEN: Y92 has a second, older script for a map of the same name, with six statues around
  the pool of the chapel. This runs it, in a folder for the time being. It needs trueff-shallot, for
  the scans, and the Python package numpy.

Y92 shows its maps as a mirror sees them: its south is the north of the map. The gardens, which are
made there, are turned back as a whole. On the castle island, where the ground is that of the
original map, everything keeps its place on it, and only the figures are turned back.

All go to assets/a3d, which is not in git. Some statues are for non-commercial use only and need
their authors named: see the folders *.licenses before showing the maps to others.
Only reads the checkouts. Needs git and Python; numpy for the last one only.
"""

import argparse
import importlib.util
import io
import json
import math
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ASSETS = "godot_project/assets"
TARGET = Path(__file__).resolve().parent.parent / "assets/a3d"
PATCH_BYTES, MATERIAL_BYTES = 188, 256 * 512
CELLS = 8  # width of a patch
HEIGHT_SCALE = 16
# Drawn, in the tree of the map, no story.
FLAGS, NO_STORY = 3, -1
UNSEEN = 2


def srgb(*linear: float) -> tuple:
    curve = lambda v: 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055
    return tuple(round(255 * curve(v)) for v in linear)


# How Y92 and trueff-shallot paint them.
COLORS = {
    # Material 203 in the light, in assets/terrain/*.published_matlib.bin of trueff-shallot.
    "stone": (204, 189, 168),
    # boulder_rock and boulder_moss in DebugPaletteField.gd of Y92.
    "rock": (158, 158, 143),
    "moss": (117, 120, 56),
    # true_ff_surface_paint.glslinc of Y92: fixtures, and what lies in the place of leaves.
    "wood": (107, 92, 71),
    "roof": (118, 101, 79),
    "floor light": (204, 189, 168),
    # build_sculpture_garden.py of Y92, which has the same chapel and statues.
    "wall": srgb(0.42, 0.4, 0.37),
    "statue": srgb(0.74, 0.72, 0.68),
    "plinth": srgb(0.4, 0.39, 0.38),
    "trunk": srgb(0.2, 0.14, 0.09),
    "pool": srgb(0.34, 0.34, 0.33),
    "water": srgb(0.05, 0.16, 0.3),
    "leaves": srgb(0.06, 0.34, 0.04),
    "lawn": srgb(0.12, 0.3, 0.11),
    # Its window over the door is part of the wall there.
    "glass": srgb(0.42, 0.4, 0.37),
}
# Players are three times as wide here as in Y92 and do not fit through these doors. Within these
# bounds, west and east, south and north, below and above, the walls block no way.
DOORS = {
    "generated_cliff_church": [((-2.2, 2.2), (-5, 1), (0.41, 6.2))],
    "generated_cathedral": [((-2.5, 2.5), (-1.5, 1), (0.51, 7.4))],
    "native_chapel_garden": [((-2.5, 2.5), (26.5, 28), (0.46, 6))],
    # The gate and the door of a tower. The one of the other tower is behind a gap of one unit.
    "castle_interior": [
        ((-2.5, 2.5), (-2.5, -1.5), (0.02, 6)),
        ((12.5, 13.5), (-5.9, -2.1), (0.02, 6)),
    ],
}
# Buildings with ramps that people walk up, and the height of the strips of these.
WITH_RAMPS = {"castle_interior"}
STRIP = 0.5
# In the units of the house, which is 2.5 times as large on the map.
WALL_STRIP = 0.8
# Y92 leaves out all loose rocks of this map. This one closes the ramp to the chapel, the others
# stay.
ROCK_ON_RAMP = ("rock-1.akm", (-2.1, 226.5))
# Y92 lets players into these two houses, which stand in the sea. The stones that lead there are
# still on this map, but the houses are at an angle, so the boxes around their walls reach far
# into the rooms. They block no way here. Unseen copies do, whose walls are in strips.
HOUSE = "house-3.akm"
HOUSES_IN_THE_SEA = [(-414.7, 148.7), (-404.2, 162.4)]
# Which way they look, in degrees from the north to the east.
IN_STATUES = {"mary": 0, "pieta": 0, "hand": 24, "laocoon": -12, "nike": 20}
LANDMARK_STATUES = {"pieta_statue": 0, "female_hand": 0}
MATERIALS = {210: COLORS["rock"], 211: COLORS["moss"]}
# Wood, leaves in the light, in between and in the shadow, moss: _tree_paint in
# WebAsciiProductBackend.gd of Y92. Flowers: true_ff_surface_paint.glslinc.
TREE = {
    240: (36, 29, 19),
    241: (46, 77, 36),
    242: (31, 59, 28),
    243: (19, 37, 37),
    244: (77, 140, 33),
    245: (219, 199, 158),
}
# Turn and size of the plants around the church, and the file of their faces.
FIR = "d438a0204ac51ddc04f862d09f6a81b2e8f04ead2b62da31d59fc13893e0b518"
PINE = "29aaba4dfb130ef60ec7b3718e009f4520b59968c9898a17bb483896d39137f2"
SHRUB = "3263da8dd997b0b5174455bed44ea7b83d702f756577c5197c6440b7801a9d2d"
TREES = {
    "companion_t4_tree_w": (0.8, 1.7, FIR),
    "companion_t4_tree_n1": (2.2, 2.0, PINE),
    "companion_t4_tree_n2": (5.1, 1.9, FIR),
    "companion_t4_tree_e1": (3.6, 1.9, PINE),
    "companion_t4_tree_e2": (1.2, 2.0, FIR),
    "companion_t4_tree_e3": (4.4, 1.6, SHRUB),
    "companion_t4_tree_nave": (2.9, 1.6, PINE),
}
# These are bushes of the map itself.
BUSH, BUSH_SIZE = "bush-1.akm", (1.3524, 1.1952, 1.2294)
BUSHES = {
    "companion_t4_bush_w1": (0.3, 1.2),
    "companion_t4_bush_w2": (1.9, 1.35),
    "companion_t4_bush_w3": (4.1, 1.05),
    "companion_t4_bush_w4": (2.7, 1.3),
    "companion_t4_bush_e": (0.6, 1.2),
}

STATUES = """Pieta (pieta_statue.akm): "Pieta" by re1monsen, CC BY 4.0, reduced and colored anew,
https://sketchfab.com/3d-models/pieta-1c7dfd9f5f68492a80700c30ea124d2c

Hand (female_hand.akm): "Female hand" by deep3dstudio, CC BY-NC 4.0, not for commercial use,
reduced and colored anew,
https://sketchfab.com/3d-models/female-hand-3e9b8ad1942048e3a267d92fb1124d46

In the garden of the chapel: both again (chapel_pieta.akm, chapel_hand.akm), and

Laocoon (chapel_laocoon.akm): "Laocoon and His Sons" by Scan the World, CC BY-NC-SA 4.0, not for
commercial use, reduced, https://zenodo.org/records/21165416

Nike (chapel_nike.akm): "Winged Victory of Samothrace" by Cosmo Wenman, CC BY 4.0, reduced,
https://sketchfab.com/3d-models/4edd6459f2834e7ab0b395e71cee2513
"""

STATUE_GARDEN = """Laocoon (garden_laocoon.akm): "Laocoon and His Sons" by Scan the World, CC BY-NC-SA 4.0, not for
commercial use, reduced and colored anew, https://zenodo.org/records/21165416

Thinker (garden_thinker.akm): "Study of The Thinker", CC BY-NC-SA 4.0, not for commercial use,
reduced and colored anew, https://doi.org/10.5281/zenodo.21415861

Nike (garden_nike.akm): "Winged Victory of Samothrace" by Cosmo Wenman, CC BY 4.0, reduced and
colored anew, https://sketchfab.com/3d-models/4edd6459f2834e7ab0b395e71cee2513

David (garden_david.akm): "David" by Maxider, CC BY 4.0, reduced and colored anew,
https://zenodo.org/records/10328768

Veiled bust (garden_veiled_bust.akm): "Pieta" by re1monsen, CC BY 4.0, reduced and colored anew,
https://sketchfab.com/3d-models/pieta-1c7dfd9f5f68492a80700c30ea124d2c

Hand (garden_hand.akm): "Female hand" by deep3dstudio, CC BY-NC 4.0, not for commercial use,
reduced and colored anew,
https://sketchfab.com/3d-models/female-hand-3e9b8ad1942048e3a267d92fb1124d46
"""
# What its script needs of Y92.
STATUE_GARDEN_FOLDERS = "scripts", "shared", "docs/agent/cli-anything", "addons/io_asciicker/scene"
STATUE_GARDEN_FILES = (
    "maps/game_map_y8.a3d",
    "world_mesh/pieta_statue_mossy_faces.json",
    "world_mesh/female_hand_statue_mossy_faces.json",
)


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


def outside_out(points: list, faces: list) -> list:
    """The game shows only faces that turn counterclockwise, and Y92 has some the other way."""
    middle = [sum(place[i] for place, _ in points) / len(points) for i in range(3)]
    volume = 0
    for face in faces:
        a, b, c = ([points[i][0][k] - middle[k] for k in range(3)] for i in face)
        volume += a[0] * (b[1] * c[2] - b[2] * c[1])
        volume += a[1] * (b[2] * c[0] - b[0] * c[2])
        volume += a[2] * (b[0] * c[1] - b[1] * c[0])
    return faces if volume >= 0 else [face[::-1] for face in faces]


def cut(points: list, faces: list, bounds: tuple) -> tuple:
    """The faces outside of the bounds, and those inside, each with their points.

    The game stops players at the box around a face, as the Classic runtime does. So faces are
    split too that only reach around the bounds.
    """
    parts = ([], {}), ([], {})

    def add(part: tuple, corners: list) -> None:
        faces, index = part
        for corners in zip(corners[:1] * len(corners), corners[1:], corners[2:]):
            if len(set(corners)) == 3:
                faces.append([index.setdefault(corner, len(index)) for corner in corners])

    for face in faces:
        rest = whole = [points[i] for i in face]
        cut_off = []
        for axis, side in [(axis, side) for axis in range(3) for side in (0, 1)]:
            # How far inside a corner is.
            depth = lambda corner: (corner[0][axis] - bounds[axis][side]) * (1 - 2 * side)
            inside, outside = [], []
            for a, b in zip(rest, rest[1:] + rest[:1]):
                (inside if depth(a) > 0 else outside).append(a)
                if (depth(a) > 0) != (depth(b) > 0):
                    t = depth(a) / (depth(a) - depth(b))
                    place = tuple(round(v + (w - v) * t, 4) for v, w in zip(a[0], b[0]))
                    inside.append((place, a[1]))
                    outside.append((place, a[1]))
            cut_off.append(outside)
            rest = inside
        is_near = all(
            min(place[axis] for place, _ in whole) < bounds[axis][1]
            and max(place[axis] for place, _ in whole) > bounds[axis][0]
            for axis in range(3)
        )
        for corners in cut_off if is_near else [whole]:
            add(parts[0], corners)
        add(parts[1], rest)
    return tuple((list(index), faces) for faces, index in parts)


def ramps_in_steps(points: list, faces: list) -> tuple:
    """The same mesh with its slopes in strips. The box around a long ramp would block the way,
    those around strips are steps."""
    slopes, others = [], []
    for face in faces:
        a, b, c = (points[i][0] for i in face)
        u, v = ([q[i] - a[i] for i in range(3)] for q in (b, c))
        normal = [u[i - 2] * v[i - 1] - u[i - 1] * v[i - 2] for i in range(3)]
        is_slope = 0.5 < abs(normal[2]) / max(math.hypot(*normal), 1e-9) < 0.99
        (slopes if is_slope else others).append(face)
    return joined([(points, others), in_strips(points, slopes, 2, STRIP)])


def in_strips(points: list, faces: list, axis: int, width: float) -> tuple:
    parts, rest = [], (points, faces)
    first, last = (side(place[axis] for place, _ in points) for side in (min, max))
    for step in range(math.ceil((last - first) / width)):
        bounds = [(-math.inf, math.inf)] * 3
        bounds[axis] = (first + step * width, first + (step + 1) * width)
        rest, strip = cut(*rest, bounds)
        parts += [strip]
    return joined(parts + [rest])


def walls_in_strips(data: bytes) -> bytes:
    """The same mesh with its walls in upright strips, whose boxes are not much thicker than the
    walls even if they stand at an angle."""
    lines = data.decode("ascii").splitlines()
    end = lines.index("end_header")
    count = next(int(line.split()[2]) for line in lines if line.startswith("element vertex"))
    rows = [line.split() for line in lines[end + 1 :] if line.strip()]
    points = [
        (tuple(float(v) for v in row[:3]), tuple(int(v) for v in row[3:6])) for row in rows[:count]
    ]
    # Without the lines between two points, which are only drawn.
    faces = [[int(v) for v in row[1:]] for row in rows[count:] if row[0] == "3"]
    walls, others = [], []
    for face in faces:
        a, b, c = (points[i][0] for i in face)
        u, v = ([q[i] - a[i] for i in range(3)] for q in (b, c))
        normal = [u[i - 2] * v[i - 1] - u[i - 1] * v[i - 2] for i in range(3)]
        is_wall = abs(normal[2]) < 0.1 * max(math.hypot(*normal), 1e-9)
        (walls if is_wall else others).append(face)
    walls = in_strips(*in_strips(points, walls, 0, WALL_STRIP), 1, WALL_STRIP)
    return akm(*joined([(points, others), walls]))


def joined(meshes: list) -> tuple:
    points, faces = [], []
    for more_points, more_faces in meshes:
        faces += [[i + len(points) for i in face] for face in more_faces]
        points += more_points
    return points, faces


def with_doors(name: str, mesh: tuple) -> dict:
    """The mesh of a building, and what blocks no way at its doors as a mesh of its own."""
    doors = []
    for bounds in DOORS.get(name, []):
        mesh, door = cut(*mesh, bounds)
        doors.append(door)
    return {"": mesh, "door": joined(doors)} if doors else {"": mesh}


def faces_of(rows: list, colors: list, both_sides: bool = False) -> tuple:
    """The points and faces of rows with four corners for a face, x, height, y and a number each,
    and one color for a face."""
    faces, index = [], {}
    for face, color in enumerate(colors):
        corners = []
        for corner in range(16 * face, 16 * face + 16, 4):
            x, z, y = rows[corner : corner + 3]
            point = ((round(x, 4), round(y, 4), round(z, 4)), color)
            corners.append(index.setdefault(point, len(index)))
        for triangle in (corners[:3], [corners[0], *corners[2:]]):
            if len(set(triangle)) == 3:
                faces.append(triangle)
    points = list(index)
    if both_sides:
        return points, faces + [face[::-1] for face in faces]
    return points, outside_out(points, faces)


def mesh_of(rows: list, colors: list, both_sides: bool = False) -> bytes:
    return akm(*faces_of(rows, colors, both_sides))


def true_figure(rows: list, looks: float) -> list:
    """What is left and right in a mirror changes sides, and the figure goes on looking the same way."""
    corners = [rows[i : i + 4] for i in range(0, len(rows), 4)]
    ends = [(min(axis), max(axis)) for axis in zip(*corners)]
    x0, y0 = ((ends[i][0] + ends[i][1]) / 2 for i in (0, 2))
    cos, sin = math.cos(math.radians(2 * looks)), math.sin(math.radians(2 * looks))
    turned = []
    for x, z, y, number in corners:
        x, y = x - x0, y - y0
        turned += [x0 - x * cos + y * sin, z, y0 + x * sin + y * cos, number]
    return turned


def landmark(product: dict, looks: float | None) -> tuple:
    """The first number of a face is its material."""
    mats, rows = product["mats"], product["rows"]
    if looks is not None:
        rows = true_figure(rows, looks)
    colors = MATERIALS
    if not isinstance(mats, dict):
        colors = {mat["id"]: tuple(round(255 * v) for v in mat["color"]) for mat in mats}
    return faces_of(rows, [colors[round(rows[face + 3])] for face in range(0, len(rows), 16)])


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
        sides = (0, 1, 5, 4), (2, 6, 7, 3), (0, 2, 3, 1), (4, 5, 7, 6), (0, 4, 6, 2), (1, 3, 7, 5)
        for a, b, c, d in sides:
            faces += [[first + a, first + b, first + c], [first + a, first + c, first + d]]
    return akm(points, outside_out(points, faces))


def instance(mesh: str, name: str, place: tuple, turn: float = 0, size: tuple = (1, 1, 1)) -> bytes:
    """As it stands in a map: the matrix is column by column."""
    x, y, height = place
    cos, sin = math.cos(turn), math.sin(turn)
    matrix = [size[0] * cos, -size[0] * sin, 0, 0, size[1] * sin, size[1] * cos, 0, 0]
    matrix += [0, 0, size[2] * HEIGHT_SCALE, 0, x, y, height * HEIGHT_SCALE, 1]
    texts = [struct.pack("<i", len(text)) + text.encode() for text in (mesh, name)]
    return b"".join(texts) + struct.pack("<16dii", *matrix, FLAGS, NO_STORY)


def tree(shallot: Path, file: str) -> tuple:
    """Its wood and its crown. Three corners, a number, nothing and the material for a face."""
    data = (shallot / f"assets/p0/{file}.triangles.v1.bin").read_bytes()
    parts = ([], []), ([], [])
    for x0, z0, y0, x1, z1, y1, x2, z2, y2, _, _, material in struct.iter_unpack("<9f3I", data):
        rows, colors = parts[material != 240]
        rows += [x0, z0, y0, 0, x1, z1, y1, 0, x2, z2, y2, 0, x2, z2, y2, 0]
        colors.append(TREE[material])
    return tuple(mesh_of(*part, both_sides=True) for part in parts)


def buildings(placement: dict, materials: list) -> dict:
    """The meshes of a building: the frame of its door, which blocks no way, and each statue on its
    own, so that few are drawn at a time."""
    names = [name for name, count in materials for _ in range(count)]
    rows = placement["rows"]
    if not len(names) == placement["face_count"] == len(rows) // 16:
        raise SystemExit(f"{placement['id']} has changed: y92_materials.json does not fit")
    parts = {}
    for face, name in enumerate(names):
        part, color = (name, "statue") if name in IN_STATUES else ("", name)
        of_part = parts.setdefault(part, ([], []))
        of_part[0].extend(rows[16 * face : 16 * face + 16])
        of_part[1].append(COLORS[color])
    for part in parts:
        if part:
            parts[part] = true_figure(parts[part][0], IN_STATUES[part]), parts[part][1]
    # The faces of the chapel turn either way.
    is_mixed = "mary" in parts
    meshes = {part: faces_of(*of_part, is_mixed and not part) for part, of_part in parts.items()}
    meshes |= with_doors(placement["id"], meshes[""])
    return {part: akm(*mesh) for part, mesh in meshes.items()}


def ground_of_chapel(read, origin: list) -> bytes:
    """Lawn, floor, stairs and ramp: Y92 has only what one can walk on, in stripes."""
    slabs = json.loads(read("world_mesh/bridge_deck_slabs.v1.json"))["slabs"]
    rows, colors = [], []
    for slab in slabs:
        owner, _, number = slab["id"].rpartition("/walkable/s")
        if owner != "native_chapel_garden":
            continue
        a, b, c, d = [[p[i] - origin[i] for i in range(3)] for p in slab["top"]]
        rows += [*a, 0, *b, 0, *d, 0, *c, 0]
        # The floor and three stairs, the lawn, the landing and the ramp.
        kind = "stone" if int(number) < 4 else "lawn" if int(number) < 14 else "wall"
        colors.append(COLORS[kind])
    if len(colors) != 16:
        raise SystemExit("the ground of the chapel has changed")
    return mesh_of(rows, colors, both_sides=True)


def leaves_of_chapel(shallot: Path) -> bytes:
    """The crowns of the trees in its garden: ellipsoids, each with a middle and radii."""
    scene = json.loads((shallot / "apps/chapel/dist/scene.json").read_text("utf-8"))
    around, rings = 10, 6
    points, faces = [], []
    for crown in scene["crowns"]:
        first = len(points)
        (x, z, y), (rx, rz, ry) = crown["c"], crown["r"]
        for ring in range(rings + 1):
            up, out = -math.cos(math.pi * ring / rings), math.sin(math.pi * ring / rings)
            for i in range(around):
                turn = 2 * math.pi * i / around
                at = x + rx * out * math.cos(turn), y + ry * out * math.sin(turn), z + rz * up
                points.append((at, COLORS["leaves"]))
        for ring in range(rings):
            for i in range(around):
                a, b = (first + ring * around + (i + k) % around for k in (0, 1))
                faces += [[a, b, b + around]] if ring else []
                faces += [[a, b + around, a + around]] if ring < rings - 1 else []
    return akm(points, outside_out(points, faces))


def generated(read, middle: list, folder: Path, shallot: Path | None) -> tuple:
    """What stands on the map, and which meshes block no way."""
    materials = json.loads(Path(__file__).with_name("y92_materials.json").read_text("utf-8"))
    placements = json.loads(read("world_mesh/generated_structures.v1.json"))["placements"]
    added, open_ways = [], []
    trees = {}
    for placement in placements:
        name = placement["id"]
        x, z, y = placement["origin"]
        place = (x + middle[0], y + middle[1], z)
        if name in BUSHES:
            turn, size = BUSHES[name]
            added.append(instance(BUSH, name, place, turn, tuple(size * v for v in BUSH_SIZE)))
        elif name in TREES and shallot:
            turn, size, file = TREES[name]
            if file not in trees:
                trees[file] = f"tree_{file[:8]}.akm", f"crown_{file[:8]}.akm"
                open_ways.append(trees[file][1])
                for mesh, data in zip(trees[file], tree(shallot, file)):
                    (folder / mesh).write_bytes(data)
            for mesh in trees[file]:
                added.append(instance(mesh, name, place, turn, (size,) * 3))
        elif name in TREES:
            wood = [TREE[240]] * placement["face_count"]
            mesh = mesh_of(placement["rows"], wood, both_sides=True)
            (folder / f"{name}.akm").write_bytes(mesh)
            added.append(instance(f"{name}.akm", name, place))
        else:
            short = name.removeprefix("generated_").removeprefix("native_").removesuffix("_garden")
            parts = buildings(placement, materials[name])
            if name == "native_chapel_garden":
                parts["ground"] = ground_of_chapel(read, placement["origin"])
                if shallot:
                    parts["leaves"] = leaves_of_chapel(shallot)
            for part, data in parts.items():
                mesh = f"{short}_{part}.akm" if part else f"{short}.akm"
                if part in ("door", "leaves"):
                    open_ways.append(mesh)
                (folder / mesh).write_bytes(data)
                added.append(instance(mesh, mesh.removesuffix(".akm"), place))
        print(f"  {name} at {place[0]:.1f}, {place[1]:.1f}")
    return added, open_ways


def find(data: bytes, mesh: str, place: tuple) -> tuple:
    """Where the object of a map with this mesh at this place begins, its name, its matrix."""
    text = struct.pack("<i", len(mesh)) + mesh.encode()
    at = data.find(text)
    while at >= 0:
        name_at = at + len(text)
        matrix_at = name_at + 4 + max(struct.unpack_from("<i", data, name_at)[0], 0)
        found = struct.unpack_from("<2d", data, matrix_at + 12 * 8)
        if math.dist(found, place) < 0.1:
            return at, name_at, matrix_at
        at = data.find(text, name_at)
    raise SystemExit(f"{mesh} is not at {place} any more")


def without(data: bytes, mesh: str, place: tuple) -> bytes:
    """The objects of a map without the one that has this mesh and stands there."""
    at, _, matrix_at = find(data, mesh, place)
    return data[:at] + data[matrix_at + 16 * 8 + 2 * 4 :]


def with_unseen(data: bytes, mesh: str, place: tuple, name: str, unseen: str) -> tuple:
    """The objects of a map, where the one that has this mesh and stands there has another name
    for its mesh, and a copy of it that is not drawn and has a mesh of its own."""
    at, name_at, matrix_at = find(data, mesh, place)
    text = lambda text: struct.pack("<i", len(text)) + text.encode()
    flags_at = matrix_at + 16 * 8
    copy = text(unseen) + data[name_at:flags_at] + struct.pack("<ii", UNSEEN, NO_STORY)
    return data[:at] + text(name) + data[name_at:], copy


def castle_island(read, shallot: Path | None) -> None:
    data = read("maps/game_map_y8.a3d")
    terrain = Terrain(data)
    landmarks = json.loads(read("world_mesh/authored_landmarks.json"))
    folder = TARGET / "castle_island.meshes"
    folder.mkdir(parents=True, exist_ok=True)
    for old in folder.glob("*.akm"):
        old.unlink()
    added, open_ways = generated(read, terrain.middle, folder, shallot)
    for name, entry in landmarks["placements"].items():
        x, y = [v + middle for v, middle in zip(entry["xz"], terrain.middle)]
        base = entry["base_y"] if "base_y" in entry else terrain.height(x, y) - entry["sink"]
        if "mesh" in entry:
            product = json.loads(read(entry["mesh"].removeprefix("assets/")))
            mesh = landmark(product, LANDMARK_STATUES.get(name))
            if name in WITH_RAMPS:
                mesh = ramps_in_steps(*mesh)
            parts = with_doors(name, mesh)
            parts = {part: akm(*mesh) for part, mesh in parts.items()}
        else:
            parts = {"": boxes(entry["boxes"])}
        for part, mesh in parts.items():
            of_part = f"{name}_{part}" if part else name
            if part == "door":
                open_ways.append(f"{of_part}.akm")
            (folder / f"{of_part}.akm").write_bytes(mesh)
            added.append(instance(f"{of_part}.akm", of_part, (x, y, base)))
        print(f"  {name} at {x:.1f}, {y:.1f}")
    world = terrain.end + MATERIAL_BYTES
    version, count = struct.unpack_from("<ii", data, world)
    if version != -4:
        raise SystemExit(f"game_map_y8.a3d has version {version}, not -4")
    others = without(data[world + 8 :], *ROCK_ON_RAMP)
    house = (TARGET.parent / "meshes" / HOUSE).read_bytes()
    (folder / "sea_house.akm").write_bytes(house)
    (folder / "sea_house_walls.akm").write_bytes(walls_in_strips(house))
    open_ways.append("sea_house.akm")
    for place in HOUSES_IN_THE_SEA:
        others, walls = with_unseen(
            others, HOUSE, place, "sea_house.akm", "sea_house_walls.akm"
        )
        added.append(walls)
    head = data[:world] + struct.pack("<ii", version, count + len(added) - 1)
    (TARGET / "castle_island.a3d").write_bytes(head + b"".join(added) + others)
    walk_through = TARGET / "castle_island.collision_passthrough.v1.json"
    walk_through.write_text(json.dumps({"map_id": "castle_island", "meshes": open_ways}, indent=2))
    licenses = TARGET / "castle_island.licenses"
    licenses.mkdir(exist_ok=True)
    (licenses / "STATUES.txt").write_text(STATUES, encoding="utf-8")


def map_turned_back(data: bytes) -> bytes:
    """The map as it is without the mirror: north and south change places."""
    header, count = struct.unpack_from("<II", data, 4)
    patches = []
    for i in range(count):
        patch = struct.unpack_from("<ii64H25HH", data, header + i * PATCH_BYTES)
        x, y, visual, heights, diagonals = patch[0], patch[1], patch[2:66], patch[66:91], patch[91]
        visual = [v for row in range(7, -1, -1) for v in visual[row * 8 : row * 8 + 8]]
        heights = [v for row in range(4, -1, -1) for v in heights[row * 5 : row * 5 + 5]]
        rows = [~diagonals >> row * 4 & 15 for row in range(3, -1, -1)]
        diagonals = sum(row << i * 4 for i, row in enumerate(rows))
        patches.append(struct.pack("<ii64H25HH", x, -1 - y, *visual, *heights, diagonals))
    at = header + count * PATCH_BYTES + MATERIAL_BYTES
    version, objects = struct.unpack_from("<ii", data, at)
    result = [data[:header], *patches, data[at - MATERIAL_BYTES : at + 8]]
    at += 8
    for _ in range(objects):
        start = at
        for _ in ("mesh", "name"):
            length = struct.unpack_from("<i", data, at)[0]
            if length < 0:
                raise SystemExit("this map has more than meshes")
            at += 4 + length
        matrix = list(struct.unpack_from("<16d", data, at))
        for i in range(4):
            matrix[4 + i] *= -1
            matrix[4 * i + 1] *= -1
        result += [data[start:at], struct.pack("<16d", *matrix), data[at + 128 : at + 136]]
        at += 136
    has_start, x, y, z, yaw, direction, enemies, markers = struct.unpack("<i5fii", data[at:])
    if (version, has_start, yaw, direction, enemies, markers) != (-4, 1, 0, 0, 0, 0):
        raise SystemExit("this map ends in another way than expected")
    return b"".join(result) + struct.pack("<i5fii", 1, x, -y, z, yaw, direction, 0, 0)


def mesh_turned_back(lines: list) -> list:
    """The points of such a map."""
    end = lines.index("end_header")
    count = next(int(line.split()[2]) for line in lines if line.startswith("element vertex"))
    points = [line.split() for line in lines[end + 1 : end + 1 + count]]
    points = [" ".join([x, "%.4f" % -float(y), *rest]) for x, y, *rest in points]
    turned = "comment turned back by engine-port/scripts/import_y92_maps.py"
    return [*lines[:end], turned, "end_header", *points, *lines[end + 1 + count :]]


def sculpture_garden(assets: Path) -> bool:
    name = "sculpture_garden"
    if not (assets / f"maps/{name}.a3d").is_file():
        return False
    data = (assets / f"maps/{name}.a3d").read_bytes()
    (TARGET / f"{name}.a3d").write_bytes(map_turned_back(data))
    shutil.copy(assets / f"world_mesh/{name}.collision_passthrough.v1.json", TARGET)
    for folder, files in (("meshes", "*.akm"), ("licenses", "*")):
        target = TARGET / f"{name}.{folder}"
        target.mkdir(exist_ok=True)
        for file in (assets / f"world_mesh/{name}.{folder}").glob(files):
            shutil.copy(file, target)
    for file in (TARGET / f"{name}.meshes").glob("*.akm"):
        lines = mesh_turned_back(file.read_text("ascii").splitlines())
        # The game shows only faces that turn counterclockwise.
        if "comment winding outward" not in lines:
            for i in range(lines.index("end_header"), len(lines)):
                if lines[i].startswith("3 ") and lines[i].count(" ") == 3:
                    lines[i] = " ".join(["3", *lines[i].split()[:0:-1]])
        file.write_text("\n".join(lines) + "\n", "ascii", newline="\n")
    return True


def each_outside_out(data: bytes) -> bytes:
    """A mesh of several bodies, every one of which shows its outside."""
    lines = mesh_turned_back(data.decode("ascii").splitlines())
    end = lines.index("end_header")
    count = next(int(line.split()[2]) for line in lines if line.startswith("element vertex"))
    points = [tuple(float(v) for v in line.split()[:3]) for line in lines[end + 1 : end + 1 + count]]
    faces = [[int(v) for v in line.split()[1:4]] for line in lines[end + 1 + count :]]
    body = list(range(count))

    def of(i: int) -> int:
        while body[i] != i:
            body[i] = i = body[body[i]]
        return i

    for a, b, c in faces:
        body[of(a)] = body[of(b)] = of(c)
    volumes = {}
    for a, b, c in faces:
        # From a corner of the body, which matters where a body is not closed.
        first = points[of(a)]
        u, v, w = ([p - q for p, q in zip(points[i], first)] for i in (a, b, c))
        volume = u[0] * (v[1] * w[2] - v[2] * w[1])
        volume += u[1] * (v[2] * w[0] - v[0] * w[2])
        volume += u[2] * (v[0] * w[1] - v[1] * w[0])
        volumes[of(a)] = volumes.get(of(a), 0) + volume
    faces = [face if volumes[of(face[0])] >= 0 else face[::-1] for face in faces]
    turned = ["3 %d %d %d" % tuple(face) for face in faces]
    return ("\n".join(lines[: end + 1 + count] + turned) + "\n").encode()


def statue_garden(checkout: Path, revision: str, read, shallot: Path) -> None:
    name = "statue_garden"
    with tempfile.TemporaryDirectory(prefix=name) as folder:
        root = Path(folder)
        for part in STATUE_GARDEN_FOLDERS:
            command = ["git", "-C", str(checkout), "archive", f"--prefix={part}/"]
            packed = subprocess.run([*command, f"{revision}:{part}"], check=True, stdout=subprocess.PIPE)
            with tarfile.open(fileobj=io.BytesIO(packed.stdout)) as files:
                files.extractall(root, [f for f in files if f.isfile()], filter="data")
        for file in STATUE_GARDEN_FILES:
            target = root / ASSETS / file
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(read(file))
        script = root / "scripts/build_sculpture_garden.py"
        # The tables that only Godot reads.
        text, flag = script.read_text("utf-8"), ', "--rebuild-products"'
        if text.count(flag) != 1:
            raise SystemExit("build_sculpture_garden.py has changed")
        script.write_text(text.replace(flag, ""), "utf-8")
        command = [sys.executable, "-X", "utf8", str(script), "--shallot", str(shallot.resolve())]
        done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if done.returncode:
            raise SystemExit(done.stdout.decode("utf-8", "replace"))
        assets = root / ASSETS
        data = (assets / "maps/sculpture_garden.a3d").read_bytes()
        (TARGET / f"{name}.a3d").write_bytes(map_turned_back(data))
        meshes = TARGET / f"{name}.meshes"
        meshes.mkdir(exist_ok=True)
        for file in (assets / "world_mesh/sculpture_garden.meshes").glob("garden_*.akm"):
            (meshes / file.name).write_bytes(each_outside_out(file.read_bytes()))
    licenses = TARGET / f"{name}.licenses"
    licenses.mkdir(exist_ok=True)
    (licenses / "STATUES.txt").write_text(STATUE_GARDEN, encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("checkout", type=Path, help="the Y92 repository")
    parser.add_argument("--revision", default="HEAD", help="which state of it")
    parser.add_argument("--shallot", type=Path, help="the trueff-shallot repository, for trees")
    options = parser.parse_args()

    def read(file: str) -> bytes:
        what = f"{options.revision}:{ASSETS}/{file}"
        command = ["git", "-C", str(options.checkout), "show", what]
        return subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout

    TARGET.mkdir(parents=True, exist_ok=True)
    print("CASTLE ISLAND")
    castle_island(read, options.shallot)
    if not options.shallot:
        print("  Without --shallot the trees around church and chapel have no crowns.")
    has_garden = sculpture_garden(options.checkout / ASSETS)
    print("SCULPTURE GARDEN" if has_garden else "SCULPTURE GARDEN: not built in that checkout")
    if not options.shallot:
        print("STATUE GARDEN: left out, it needs --shallot")
    elif not importlib.util.find_spec("numpy"):
        print("STATUE GARDEN: left out, it needs the Python package numpy")
    else:
        statue_garden(options.checkout, options.revision, read, options.shallot)
        print("STATUE GARDEN")


if __name__ == "__main__":
    main()
