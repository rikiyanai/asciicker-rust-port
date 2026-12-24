"""Records the sheets that tests/sheets.rs compares with, from the original Python pipeline.

usage: record_reference.py ORIGINAL WORK

ORIGINAL holds `scripts` and `assets/fonts` of the C++ checkout (git archive); it is only read.
WORK gets a repaired copy and the colour table, whose first computation takes several minutes.
Needs pillow, numpy, jsonschema. The repairs are those that the Rust program has too; without them
the original finishes no run of the wizard.
"""
import contextlib
import io
import json
import os
import pathlib
import shutil
import sys

# numpy sorts equal counts differently with AVX2 and AVX-512.
os.environ["NPY_DISABLE_CPU_FEATURES"] = "X86_V3 X86_V4"

original, work = (pathlib.Path(argument).resolve() for argument in sys.argv[1:3])
tests = pathlib.Path(__file__).resolve().parent.parent / "tests"
tree = work / "repaired"
table = work / "table.npy"


def edit(name, *pairs):
    path = tree / "scripts/pipeline" / name
    text = path.read_bytes().decode("utf-8").replace("\r\n", "\n")
    for old, new in pairs:
        assert text.count(old) == 1, (name, old)
        text = text.replace(old, new)
    path.write_bytes(text.encode("utf-8"))


shutil.rmtree(tree, ignore_errors=True)
shutil.copytree(original, tree, ignore=shutil.ignore_patterns("__pycache__", "normalized", "xp"))
os.chdir(tree)
sys.path.insert(0, str(tree))
edit(
    "pipeline.py",
    # The number of projections in the picture is never set.
    (
        'int(getattr(self.asset_def, "source_projs", 1))',
        'int(getattr(self.asset_def, "source_projs", None) or 1)',
    ),
    # Auto-detect detects.
    (
        "            if bg_spec is None:\n",
        '            if bg_spec is None or getattr(bg_spec, "mode", None) == "auto":\n',
    ),
    # The animations of the user stay.
    (
        '"anims": [_semantic_anims],',
        '"anims": list(self.asset_def.frames) if sum(self.asset_def.frames) == _semantic_anims'
        " else [_semantic_anims],",
    ),
)
edit(
    "normalize_sheet.py",
    # Frames are whole cells.
    (
        "    frame_w, frame_h = _compute_uniform_frame_size(rows)\n",
        "    frame_w, frame_h = _compute_uniform_frame_size(rows)\n"
        "    _cell = 12 if max(frame_w, frame_h) <= 24 else 2\n"
        "    frame_w, frame_h = -(-frame_w // _cell) * _cell, -(-frame_h // _cell) * _cell\n",
    ),
)
edit(
    "generator.py",
    # "None" keeps the picture as it is.
    (
        'if analysis["distance_from_magenta"] > 30:',
        'if analysis["distance_from_magenta"] > 30 and asset_def.background.mode != "none":',
    ),
)
crop = "frame = image.crop((x, y, x + cell_w, y + cell_h))\n"
after = "                        result_frames.append(frame)\n                    col_offset"
edit(
    "slicer.py",
    # What a frame has outside the picture is empty, not black.
    (
        crop + after,
        'frame = Image.new("RGB", (cell_w, cell_h), (255, 0, 255))\n'
        "                        frame.paste(image, (-x, -y))\n" + after,
    ),
)
edit(
    "processor_subcell.py",
    (
        "    steps = 255 // step + 1\n    lut = np.zeros",
        f"    import os\n    if os.path.exists({str(table)!r}):\n"
        f"        return np.load({str(table)!r}), step\n"
        "    steps = 255 // step + 1\n    lut = np.zeros",
    ),
)

import numpy

from scripts.pipeline import processor_subcell
from scripts.pipeline.service.asset_service import AssetService
from scripts.pipeline.tui.state import TUIState

if not table.exists():
    numpy.save(table, processor_subcell.get_subcell_processor()._lut)

golden = tests / "golden"
shutil.rmtree(golden, ignore_errors=True)
golden.mkdir()
results = []
for line in (tests / "cases.txt").read_text().splitlines():
    name, picture, angles, frames, cell, background, *template = line.split()
    state = TUIState(
        name=name,
        source_path=str(tests / "pictures" / picture),
        angles=int(angles),
        frames=frames,
        cell_w=int(cell),
        cell_h=int(cell),
        bg_mode=background,
        template_name=template[0] if template else None,
    )
    job = state.to_job_config()
    error, score = "", ""
    with contextlib.redirect_stdout(io.StringIO()):
        try:
            try:
                output = AssetService().run(job)
            except ValueError as problem:
                if "anim_frames" not in str(problem):
                    raise
                # A layout the slicer rejects. The Rust program then cuts the grid of the user.
                job.pipeline_config = {"normalization_settings": {"normalize_input_mode": "off"}}
                output = AssetService().run(job)
        except ValueError as problem:
            error = str(problem).split(" XP file")[0]
    if not error:
        shutil.copy(output.xp_path, golden / f"{name}.xp")
        record = f"scripts/pipeline/staging/{output.metadata['manifest_job_id']}/manifest.json"
        with open(record, encoding="utf-8") as file:
            score = json.load(file)["branch_tree"]["nodes"][0]["quality_score"]
    results.append(f"{name} | {error} | {score}\n")
(golden / "results.txt").write_text("".join(results), newline="\n")
