"""Records the screens of the original Python viewers for tests/screens.rs.

Usage: python record_reference.py INSPECTOR_DIR [--screens DIR] [--only NAME]

INSPECTOR_DIR is a private copy of the repository
AsciickerY92-normalized-xp-sprite-inspector; this script puts files into its output/ folder.
The real programs run in this process: their main functions, their key loops and their
drawing. Replaced are only the terminal (size, keys, clock) and the defects listed in
fix_known_defects, which the Rust programs do not have.

Each line of tests/golden/*.jsonl is one run: arguments, terminal size, events (seconds
passed, key or null) and a hash of the output before each event and at the end. "setup" names
the files beside the sheets: "body map" or "skins". --screens writes the output itself, to compare when a hash differs.
"""
import argparse
import contextlib
import gzip
import hashlib
import io
import json
import os
import random
import re
import select
import shutil
import signal
import struct
import sys
import time
import types
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
FIXTURES = HERE / "tests" / "fixtures"
GOLDEN = HERE / "tests" / "golden"


class Terminal:
    """Stands in for the terminal: scripted keys, a fixed size and a clock that waits."""

    def __init__(self):
        self.columns, self.rows, self.now = 120, 40, 1000.0
        self.events, self.outputs = [], []
        self.stream = io.StringIO()

    def start(self, columns, rows, events):
        self.columns, self.rows, self.now = columns, rows, 1000.0
        self.events = list(events)
        self.outputs = []
        self.stream = io.StringIO()

    def cut(self):
        self.outputs.append(self.stream.getvalue())
        self.stream.seek(0)
        self.stream.truncate()

    def key(self, *_):
        self.cut()
        seconds, key = self.events.pop(0)
        self.now += seconds
        return key


terminal = Terminal()


class Stdin:
    pending = None

    def isatty(self):
        return True

    def fileno(self):
        return 0

    def read(self, _count):
        return self.pending


class Stdout:
    def isatty(self):
        return True

    def write(self, text):
        return terminal.stream.write(text)

    def flush(self):
        pass


def install_terminal():
    for name in ("termios", "tty"):
        stub = types.ModuleType(name)
        stub.tcgetattr = lambda *_: [0] * 7
        stub.tcsetattr = stub.setraw = stub.setcbreak = lambda *_: None
        stub.TCSADRAIN = stub.IXON = 1
        sys.modules[name] = stub
    signal.SIGWINCH = 28
    signal.signal = lambda *_: None
    time.monotonic = lambda: terminal.now
    time.monotonic_ns = lambda: int(terminal.now * 1_000_000_000)
    time.sleep = lambda _: None
    shutil.get_terminal_size = lambda fallback=None: os.terminal_size(
        (terminal.columns, terminal.rows)
    )

    def ready(*_):
        stdin.pending = terminal.key()
        return ([stdin] if stdin.pending is not None else [], [], [])

    select.select = ready


stdin = Stdin()


def fix_known_defects(contract, body):
    """Paths with / as on the systems the tools run on, and the defects fixed in Rust."""
    body._read_key = body._read_anchor_key = terminal.key
    # The cell grid of the reflection showed the roles of the normal projection.
    review = contract.ContractData.cell_review_frame
    compose = contract.compose_screen

    def compose_screen(state, data):
        def review_frame(key, angle, frame):
            info = data.join(key)
            xp = state.xp_for_key(key, data)
            layout = contract.source_animation_layout(
                xp, xp.layers[info["raw_layer_index"]], info["frame_wh"]
            )
            shown = review(
                data, key, angle, contract.atlas_frame_index(layout, state.projection, frame)
            )
            shown["source_xp_path"] = shown["source_xp_path"].replace("\\", "/")
            return shown

        data.cell_review_frame = review_frame
        return compose(state, data)

    contract.compose_screen = compose_screen

    relative = body._relative_path
    body._relative_path = lambda path: relative(path).replace("\\", "/")
    # Glyphs 1-31 and 127 were sent to the terminal as control characters.
    decode = body._cp437_char
    body._cp437_char = lambda glyph: contract.CP437_GRAPHICAL_CONTROLS.get(glyph) or decode(glyph)
    body.original_cp437_char = decode
    # [v] stopped the program: the key handler used the sprite without having it.
    load = body._load_raw_asset

    def load_raw_asset(entry):
        asset = load(entry)
        if not hasattr(body, "asset"):
            body.asset = asset
        return asset

    body._load_raw_asset = load_raw_asset
    # The coordinates of the reflection were those of the normal projection.
    uv_map = body._anchor_render_uv_map

    def render_uv_map(state, asset, layer_index):
        meta = asset.entry.meta
        shift = state.proj_idx * meta.anim_sum if meta.projs > 1 else 0
        state.current_frame += shift
        try:
            return uv_map(state, asset, layer_index)
        finally:
            state.current_frame -= shift

    body._anchor_render_uv_map = render_uv_map

    # The first screen after an automatic turn still showed the cells of the last angle.
    compose_anchor = body._anchor_compose_screen

    def compose_anchor_screen(state, _cells, **rest):
        cells = body._load_composed_frame_cell_data_from_xp(
            state, rest["asset"], rest["layer_index"]
        )
        return compose_anchor(state, cells, **rest)

    body._anchor_compose_screen = compose_anchor_screen
    # For an animation or frame a skin does not have, cells of its other frames were shown.
    visibility = body._load_skin_visibility_grid

    def skin_visibility(state, skin, layer):
        lengths = skin.entry.meta.anim_lengths
        if state.current_anim < len(lengths) and state.current_frame < lengths[state.current_anim]:
            return visibility(state, skin, layer)
        return [[False] * state.frame_w for _ in range(state.frame_h)]

    body._load_skin_visibility_grid = skin_visibility
    # Reading a body map printed "Loading ..." over the terminal.
    read_sheet = body.XPFile

    def quiet_sheet(path):
        with contextlib.redirect_stdout(io.StringIO()):
            return read_sheet(path)

    body.XPFile = quiet_sheet


def run(program, arguments, columns, rows, events):
    """One run; returns its exit code and the output before each event and at the end."""
    terminal.start(columns, rows, events)
    errors = io.StringIO()
    keep = sys.stdin, sys.stdout
    sys.stdin, sys.stdout = stdin, Stdout()
    try:
        with contextlib.redirect_stderr(errors):
            code = program.main(arguments)
    finally:
        sys.stdin, sys.stdout = keep
    terminal.cut()
    if errors.getvalue():
        terminal.outputs.append("stderr: " + errors.getvalue())
    if terminal.events:
        raise SystemExit(f"{arguments}: events left over: {terminal.events}")
    return code, terminal.outputs


class Recorder:
    def __init__(self, name, program, root, screens):
        self.name, self.program, self.root = name, program, root
        self.lines, self.screens = [], screens
        self.setup = "sheets"
        if screens:
            screens.mkdir(parents=True, exist_ok=True)

    def record(self, arguments, columns=180, rows=60, events=()):
        events = [[seconds, key] for seconds, key in events]
        if not any(a.startswith(("--once", "--sprite=", "--anchor-once=")) for a in arguments):
            events.append([0.1, "q"])
        real = [a.replace("@", str(self.root) + os.sep).replace("$", str(FIXTURES) + os.sep)
                for a in arguments]
        code, outputs = run(self.program, real, columns, rows, events)
        outputs = [self.normal(text) for text in outputs]
        if self.screens:
            path = self.screens / f"{self.name}-{len(self.lines):04}.txt"
            path.write_text("\n=====\n".join(outputs), encoding="utf-8", newline="")
        self.lines.append(json.dumps({
            "setup": self.setup, "args": arguments, "columns": columns, "rows": rows, "events": events, "code": code,
            "hashes": [hashlib.sha256(text.encode()).hexdigest()[:12] for text in outputs],
        }, separators=(",", ":")))

    def normal(self, text):
        for folder in (self.root, FIXTURES):
            for spelling in (json.dumps(str(folder))[1:-1], str(folder)):
                text = text.replace(spelling, "@")
        # Only paths contain these.
        return re.sub(r"@[\w\\/.-]*", lambda m: re.sub(r"\\+", "/", m[0]), text)

    def save(self):
        (GOLDEN / f"{self.name}.jsonl").write_text(
            "\n".join(self.lines) + "\n", encoding="utf-8", newline="\n")
        print(self.name, len(self.lines), "runs")


def keys(text, seconds=0.1):
    """A key per character; ~ waits half a second without a key, long enough for autoplay."""
    return [(0.5, None) if key == "~" else (seconds, key) for key in text]


def write_contract_fixtures(root):
    maps = root / "docs/research/ascii/semantic_maps"
    ledger = maps / "upstream_xp_cell_contract"
    units = json.loads((ledger / "review_queue.json").read_text(encoding="utf-8"))["review_units"]
    records = {}
    for shard in ledger.glob("*.jsonl"):
        if "decisions" not in shard.name:
            for line in shard.read_text(encoding="utf-8").splitlines():
                record = json.loads(line)
                records[record["source_key"]] = record
    decisions = {}
    for line in (ledger / "cell_role_decisions.jsonl").read_text(encoding="utf-8").splitlines():
        decision = json.loads(line)
        decisions[decision["review_unit_id"]] = decision

    def spans(unit):
        return [[*a[:5], a[6]] for a in decisions[unit["review_unit_id"]]["cell_assignments"] if a[6]]

    for state in ("needs_cell_role_segmentation", "needs_source_contract"):
        unit = min((u for u in units if u["decision_state"] == state), key=lambda u: len(spans(u)))
        key = unit["representative_source_key"]
        changed = spans(unit)
        changed[0][5] = ["preview_only_role", *changed[0][5]]
        assignment = {
            "schema": "fl4162.upstream_xp_coordinate_assignment_input.v1",
            "source_key": key,
            "source_layer_sha256": unit["source_layer_sha256"],
            "semantic_spans": changed,
        }
        if state == "needs_source_contract":
            assignment["source_contract"] = {
                "source_xp_path": records[key]["source_xp"]["path"], "contract_decision": "test"}
        (FIXTURES / f"assignment-{state}.json").write_text(
            json.dumps(assignment, separators=(",", ":")) + "\n", encoding="utf-8", newline="\n")

    packet = {
        "authority": False, "group_name": "armor test group",
        "cards": [
            {"source_key": "player-1100-L3", "all_atlas_visible_count": 1458,
             "visible_glyph_set": [32, 177, 220],
             "frame_dump": {"angle": 0, "angle_count": 8, "frame": 0, "frame_count": 18,
                            "fw": 7, "fh": 10, "visible_cells": [1, 2, 3]},
             "cell_type_histogram": {"overlay_pixel": 12, "transparent": 58, "body_pixel": 0},
             "coordinate_index": {"0,0": {"cell_type": "transparent"},
                                  "0,1": {"cell_type": "overlay_pixel"}}},
            {"source_key": "wolack-1111-L5"},
        ],
        "engine_refs": {
            "upstream_engine_ref": {"merge": {"ranges": ["354-360", "529"], "summary": "folds"}},
            "local_engine_correspondence": {"merge": {"ranges": ["1029"], "summary": "folds"}},
        },
    }
    (FIXTURES / "microscope.json").write_text(
        json.dumps(packet, indent=1) + "\n", encoding="utf-8", newline="\n")


def record_contract(recorder, contract, root):
    record = recorder.record
    data = contract.ContractData()
    contract.ContractData = lambda *_: data  # reading 70 MB once is enough
    stems = data.stems()
    layers = data.corpus_layer_map()

    def forget():
        data._expanded_cells.clear()
        data._cell_record_cache.clear()

    widths = (180, 80, 120, 240, 400)
    views = ("", "c", "cc", "h", "cch", "r", "v")
    for number, stem in enumerate(stems):
        steps = views[number % len(views)]
        for layer in range(len(layers[stem])):
            steps += ".n"[(number + layer) % 2] + "]"
        record([stem], widths[number % len(widths)], 60, keys(steps))
        record(["--source-key", layers[stem][number % len(layers[stem])], "--once"],
               widths[(number + 1) % len(widths)])
        forget()
    for key in ("player-1100-L3", "wolack-1111-L7", "bigbee-1112-L6", "plydie-0112-L0"):
        for flags in (["--compact"], ["--stack"], ["--unhighlighted"], ["--compact", "--stack"],
                      ["--compact", "--unhighlighted"]):
            record(["--source-key", key, *flags, "--once"])
            record(["--source-key", key, *flags], 100, 40, keys("nn.cvrg]fv"))
    record(["--once"])
    record(["wolfie", "--once"])
    record(["nothing", "--once"])
    record(["--source-key", "player-1100-L2", "player-0000", "--once"])
    for state in ("needs_cell_role_segmentation", "needs_source_contract"):
        record(["--assignment", f"$assignment-{state}.json"], events=keys("n.r]"))
        data.assignment_preview_key = data.assignment_preview_decision = None
    record(["--group", "$microscope.json"], events=keys("n]{f"))
    record(["--group", "$microscope.json", "--compact", "--once"])
    forget()
    chance = random.Random(4162)
    for _ in range(60):
        steps = "".join(chance.choices("[]nnnppp...,,,rxghvafc ~~~~}{z", k=30))
        record([chance.choice(stems)], chance.choice(widths), 60, keys(steps))
        forget()


def write_body_fixtures(root):
    """A map with a rider, its evidence cards, a body map; none of them exist in the repository."""
    maps = root / "docs/research/ascii/semantic_maps"
    anchors = json.loads((maps / "player-1100-anchors.json").read_text(encoding="utf-8"))
    for key in ("palette_roles", "schema_version"):
        anchors.pop(key)
    anchors["reference_xp"] = "../../../../assets/sprites/player-1100.xp"
    for frame in anchors["frames"].values():
        for region in frame["regions"]:
            region.pop("notes", None)
            if region["name"] == "armor":
                region["name"] = "rider"
            region["semantic_cells"] = [
                {"x": cell["x"], "y": cell["y"]} for cell in region["semantic_cells"]]
    # Outside the sheet folder, so the program finds the sheet only through --sprite-dir.
    (FIXTURES / "player-rider.json").write_text(
        json.dumps(anchors, separators=(",", ":")) + "\n", encoding="utf-8", newline="\n")

    width, height = 7 * 8, 10 * 12
    cells = b"".join(
        struct.pack("<I", 0 if (x + y) % 11 == 0 else 33 + (x * 7 + y) % 90)
        + bytes((x * 4, y * 2, 90, 20, x, 0))
        for x in range(width) for y in range(height))
    layer = struct.pack("<ii", width, height) + cells
    packed = gzip.compress(struct.pack("<iI", -1, 3) + layer * 3, mtime=0)
    (FIXTURES / "body_map.xp").write_bytes(packed)


SKINS = {
    "player-attack-1.xp": "attack-0111.xp",
    "player-attack-2.xp": "player-0101.xp",
    "player-mounted-rider.xp": "player-1112.xp",
    "player-mounted-rider-low.xp": "player-0000.xp",
}


def record_body(recorder, body, root):
    record = recorder.record
    sprites = root / "assets/sprites"
    maps = root / "docs/research/ascii/semantic_maps"
    review = ["--sprite-dir=@assets/sprites",
              "--anchor-review=@docs/research/ascii/semantic_maps/player-1100-anchors.json"]
    once = [review[0], review[1].replace("review", "once")]
    names = {"U": "UP", "D": "DOWN", "L": "LEFT", "R": "RIGHT", "E": "ESCAPE", "S": "CTRL_S",
             "B": "BACKSPACE", "N": "ENTER"}
    sizes = ((240, 70), (180, 60), (120, 40), (100, 30), (80, 24), (400, 200))

    def named(text):
        return [(wait, names.get(key, key)) for wait, key in keys(text)]

    def reviews(arguments, seed, count):
        chance = random.Random(seed)
        for number in range(count):
            columns, rows = sizes[number % len(sizes)]
            steps = "".join(chance.choices(
                "UDLRUDLRDRDRadadwsws,.,.xxmmEhpbi[]cjkvrrfegtS1n0BN ~~z", k=40))
            record(arguments, columns, rows, named(steps))

    for columns in (240, 180, 120, 80, 40):
        record(once, columns, 24)
    reviews(review, 1, 60)
    record(review, 240, 200, named("rgdvv,s.ggfgivb[]]ip~~~~~~p"))

    (root / "output").mkdir(exist_ok=True)
    shutil.copy(FIXTURES / "body_map.xp", root / "output/player-1100-anchors_body_map.xp")
    recorder.setup = "body map"
    reviews(review, 2, 18)
    shutil.rmtree(root / "output")

    for skin, source in SKINS.items():
        shutil.copy(sprites / source, sprites / skin)
    recorder.setup = "skins"
    rider = maps / "player-rider.json"
    shutil.copy(FIXTURES / "player-rider.json", rider)
    reviews([review[0], "--anchor-review=@docs/research/ascii/semantic_maps/player-rider.json"], 3, 30)
    rider.unlink()
    for skin in SKINS:
        (sprites / skin).unlink()
    recorder.setup = "sheets"

    # The dump and the list of raw layers
    browse = [review[0]]
    chance = random.Random(4)
    names.update({"P": "PAGEUP", "Q": "PAGEDOWN", "E": "\x1b", "C": "\x03"})
    del names["S"], names["B"], names["N"]
    for number in range(40):
        columns, rows = sizes[number % len(sizes)]
        steps = "".join(chance.choices("LRLRjkadUDws,., [][]PQzxzxrfrfrfg~~~~~~y", k=40))
        record(browse, columns, rows, named(steps))
    body._cp437_char, shown = body.original_cp437_char, body._cp437_char
    for path in sorted(sprites.glob("*.xp")):
        entry = body._resolve_sprite_entry(path.name, sprites)
        asset = body._load_raw_asset(entry)
        meta = entry.meta
        for _ in range(4):
            anim = chance.randrange(len(meta.anim_lengths))
            top, left = chance.randrange(meta.fr_height), chance.randrange(meta.fr_width)
            arguments = [review[0], f"--sprite={path.name}",
                         f"--layer={chance.randrange(asset.layer_count)}", f"--anim={anim}",
                         f"--frame={chance.randrange(meta.anim_lengths[anim])}",
                         f"--angle={chance.randrange(meta.angles)}"]
            if chance.random() < 0.7:
                arguments += [f"--row-lo={top}", f"--row-hi={chance.randrange(top, meta.fr_height)}",
                              f"--col-lo={left}", f"--col-hi={chance.randrange(left, meta.fr_width)}"]
            record(arguments)
    body._cp437_char = shown


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inspector", type=Path)
    parser.add_argument("--screens", type=Path)
    parser.add_argument("--only", choices=("contract", "body"))
    options = parser.parse_args()
    root = options.inspector.resolve()
    FIXTURES.mkdir(parents=True, exist_ok=True)
    GOLDEN.mkdir(parents=True, exist_ok=True)
    sys.path[:0] = [str(root / "scripts"), str(root)]
    install_terminal()
    import source_layer_contract_viewer as contract
    from scripts import xp_uv_body_viewer as body
    fix_known_defects(contract, body)
    if options.only != "body":
        write_contract_fixtures(root)
        recorder = Recorder("contract", contract, root, options.screens)
        record_contract(recorder, contract, root)
        recorder.save()
    if options.only != "contract":
        write_body_fixtures(root)
        recorder = Recorder("body", body, root, options.screens)
        record_body(recorder, body, root)
        recorder.save()


if __name__ == "__main__":
    main()
