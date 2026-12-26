# Runs inside Blender, sent through the add-on; PARAMETERS is set before this text,
# and framing.py is put before it.
import base64
import math
import os
import tempfile

import bpy
import mathutils
import numpy as np

target = bpy.data.objects.get(PARAMETERS["object"])
if not target:
    raise ValueError(f"Object '{PARAMETERS['object']}' not found in scene")


def meshes_of(obj):
    found = [obj] if obj.type == "MESH" else []
    for child in obj.children:
        found += meshes_of(child)
    return found


corners = [
    obj.matrix_world @ mathutils.Vector(corner)
    for obj in meshes_of(target) or [target]
    for corner in obj.bound_box
]
low = mathutils.Vector([min(corner[i] for corner in corners) for i in range(3)])
high = mathutils.Vector([max(corner[i] for corner in corners) for i in range(3)])
center = (low + high) / 2
extent = max(high - low)
scale = extent * 1.2
if PARAMETERS["fit"]:
    fitted, scale = view_of(
        target, PARAMETERS["keyframes"], PARAMETERS["angles"], 0.5, tuple(center)[:2], scale
    )
    center = mathutils.Vector(fitted)
    extent = scale / 1.2

scene = bpy.context.scene
added = []


def add(name, data, location):
    obj = bpy.data.objects.new(name, data)
    scene.collection.objects.link(obj)
    obj.location = location
    added.append(obj)
    return obj


def light(name, kind, location, energy):
    data = bpy.data.lights.new(name, type=kind)
    data.energy = energy
    add(name, data, location)
    return data


far = extent * 2
light("MCP_Key", "POINT", center + mathutils.Vector((far, -far, far)), extent * 1000)
light("MCP_Fill", "POINT", center + mathutils.Vector((-far, -far, far / 2)), extent * 500)
light("MCP_Sun", "SUN", center, 2.0)
light("MCP_Area", "AREA", center + mathutils.Vector((0, 0, far)), extent * 200).size = far

camera_data = bpy.data.cameras.new("MCP_RenderCam")
camera_data.type = "ORTHO"
camera_data.ortho_scale = scale
if PARAMETERS["fit"]:
    camera_data.clip_end = max(camera_data.clip_end, extent * 10)
camera = add("MCP_RenderCam", camera_data, center)
track = camera.constraints.new("TRACK_TO")
track.target = add("MCP_Target", None, center)
track.track_axis = "TRACK_NEGATIVE_Z"
track.up_axis = "UP_Y"

render = scene.render
size = PARAMETERS["size"]
settings = [
    (scene, "camera", camera),
    (scene.view_settings, "view_transform", "Standard"),
    (render, "resolution_x", size),
    (render, "resolution_y", size),
    (render, "resolution_percentage", 100),
    (render, "film_transparent", True),
    (render, "filepath", render.filepath),
    (render.image_settings, "file_format", "PNG"),
    (render.image_settings, "color_mode", "RGBA"),
]
before = [(owner, name, getattr(owner, name)) for owner, name, _ in settings]
frame_before = scene.frame_current
for owner, name, value in settings:
    setattr(owner, name, value)

keyframes = PARAMETERS["keyframes"]
angles = PARAMETERS["angles"]
sheet = np.zeros((angles * size, len(keyframes) * size, 4), dtype=np.float32)
try:
    with tempfile.TemporaryDirectory() as folder:
        for angle in range(angles):
            theta = math.radians(angle * 360 / angles)
            camera.location = center + extent * 3 * mathutils.Vector(
                (math.sin(theta), -math.cos(theta), 0.5)
            )
            for column, keyframe in enumerate(keyframes):
                scene.frame_set(keyframe)
                render.filepath = os.path.join(folder, "frame.png")
                bpy.ops.render.render(write_still=True)
                image = bpy.data.images.load(render.filepath, check_existing=False)
                # Blender stores the lowest row first.
                pixels = np.array(image.pixels[:], dtype=np.float32).reshape(size, size, 4)
                bpy.data.images.remove(image)
                top, left = angle * size, column * size
                sheet[top : top + size, left : left + size] = pixels[::-1]
        result = bpy.data.images.new("MCP_Sheet", sheet.shape[1], sheet.shape[0], alpha=True)
        result.pixels = sheet[::-1].ravel()
        result.filepath_raw = os.path.join(folder, "sheet.png")
        result.file_format = "PNG"
        result.save()
        bpy.data.images.remove(result)
        with open(os.path.join(folder, "sheet.png"), "rb") as file:
            image = base64.b64encode(file.read()).decode()
finally:
    # The user's scene stays as it was.
    for owner, name, value in before:
        setattr(owner, name, value)
    scene.frame_set(frame_before)
    for obj in added:
        bpy.data.objects.remove(obj, do_unlink=True)
print(json.dumps({"image": image}))
