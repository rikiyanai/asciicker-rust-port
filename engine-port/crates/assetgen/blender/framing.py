# The view of --fit: one for all pictures of a sheet, so that the figure neither jumps nor is cut off.
import math

import bpy
import numpy as np

MARGIN = 1.1
SURFACES = {"MESH", "CURVE", "SURFACE", "FONT", "META"}
OTHERS = {"CURVES", "GPENCIL", "GREASEPENCIL", "POINTCLOUD", "VOLUME"}


def points_of(target):
    """What the object and its children show at the current keyframe, as rows of world positions."""
    family = {target, *target.children_recursive}
    depsgraph = bpy.context.evaluated_depsgraph_get()
    found = [np.empty((0, 3))]
    for instance in depsgraph.object_instances:
        obj = instance.object
        owner = instance.parent or obj
        if owner.original not in family or obj.original.hide_render:
            continue
        if obj.type in SURFACES:
            mesh = obj.to_mesh()
            points = np.empty(len(mesh.vertices) * 3, dtype=np.float32)
            mesh.vertices.foreach_get("co", points)
            obj.to_mesh_clear()
        elif obj.type in OTHERS:
            points = np.array([tuple(corner) for corner in obj.bound_box])
        else:
            continue
        matrix = np.array(instance.matrix_world)
        found.append(points.reshape(-1, 3) @ matrix[:3, :3].T + matrix[:3, 3])
    return np.concatenate(found)


def view_of(target, keyframes, angles, rise, axis, scale):
    """The point to look at and the height of the view for a camera that goes around the object.

    `rise` is the height of the camera above that point for each unit of distance. The camera keeps
    going around the vertical `axis` (x, y) if the object stands there, and shows at least `scale`.
    """
    scene = bpy.context.scene
    before = scene.frame_current
    # Of each keyframe the outermost points would do, but all of them are few enough.
    shown = []
    for keyframe in sorted(set(keyframes)):
        scene.frame_set(keyframe)
        shown.append(points_of(target))
    scene.frame_set(before)
    points = np.concatenate(shown)
    if not len(points):
        raise ValueError(f"Object '{target.name}' has nothing to show")

    low, high = points.min(axis=0), points.max(axis=0)
    if not all(low[i] <= axis[i] <= high[i] for i in range(2)):
        axis = (low + high)[:2] / 2
    points = points - (*axis, 0)
    norm = math.hypot(1, rise)
    side, bottom, top = 0.0, math.inf, -math.inf
    for angle in range(angles):
        theta = math.radians(angle * 360 / angles)
        across = points @ (math.cos(theta), math.sin(theta), 0)
        upward = points @ (-math.sin(theta) * rise / norm, math.cos(theta) * rise / norm, 1 / norm)
        side = max(side, abs(across).max())
        bottom, top = min(bottom, upward.min()), max(top, upward.max())
    center = (float(axis[0]), float(axis[1]), float(bottom + top) / 2 * norm)
    return center, max(scale, float(max(2 * side, top - bottom)) * MARGIN)
