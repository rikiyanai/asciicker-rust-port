"""Records what the original sprite editor does, for tests/original.rs.

    python record_reference.py ORIGINAL SPRITES OUT.jsonl.gz

ORIGINAL is a checkout of the C++ game with scripts/pipeline/xp_tool.py, SPRITES the folder with
the sheets. The editor runs without a window: Tk is replaced, its events come from random
scripts. Mistakes of the original that the port does not repeat are corrected here first, see
FIXES; everything else is its own code. Needs Pillow and NumPy.
"""

import contextlib
import copy
import functools
import gc
import gzip
import hashlib
import importlib.util
import io
import base64
import json
import os
import random
import sys
import types
from pathlib import Path

# Its threads reserve hundreds of megabytes.
os.environ["OPENBLAS_NUM_THREADS"] = "1"

FIXES = [
    # A background covered a line of pixels of the next cells.
    ("[x * cw, y * ch, (x+1)*cw, (y+1)*ch]", "[x * cw, y * ch, (x+1)*cw-1, (y+1)*ch-1]", 1),
    ("[x*cw, y*ch, (x+1)*cw, (y+1)*ch]", "[x*cw, y*ch, (x+1)*cw-1, (y+1)*ch-1]", 2),
    # Undo and redo switched the layer of a cell window without telling.
    ("        self.active_layer = self.parent.active_layer_idx\n        self.render()",
     "        self.render()", 1),
    # The reflections could be opened, but not reached with the buttons.
    ("total_frames = sum(meta['anims'])", "total_frames = sum(meta['anims']) * meta['projs']", 1),
    # A selection that was dragged to the upper left could not shrink again.
    ("self.selection = (x, y, x, y)", "self.selection = self.anchor = (x, y, x, y)", 1),
    ("x1, y1, _, _ = self.selection", "x1, y1, _, _ = self.anchor", 1),
    # After the dropper the same drag painted, and Flood Repl went on from cell to cell.
    ("""        self.parent.commit_action()
        scale = 32
""", """        self.goes_on = self.tool not in ('dropper', 'replace')
        self.parent.commit_action()
        scale = 32
""", 1),
    ("""paint tool continuously.\"\"\"
        scale = 32
""", """paint tool continuously.\"\"\"
        if not self.goes_on:
            return
        scale = 32
""", 1),
    # A turned selection could reach out of the layer.
    ("(x1, y1, x1 + new_w - 1, y1 + new_h - 1)",
     "(x1, y1, min(x1 + new_w, layer.width) - 1, min(y1 + new_h, layer.height) - 1)", 1),
]


class Widget:
    """Any widget: takes everything, shows nothing."""

    def __init__(self, *args, **options):
        self.text = ""
        self.exists = True

    def __getattr__(self, name):
        if name.startswith("__") or name in ("raw_image", "tk_img", "server"):
            raise AttributeError(name)
        return lambda *args, **options: None

    def insert(self, at, text):
        self.text += text

    def delete(self, *range):
        self.text = ""

    def get(self):
        return self.text

    def canvasx(self, x):
        return x

    canvasy = canvasx

    def winfo_children(self):
        return []

    def winfo_exists(self):
        return self.exists

    def destroy(self):
        self.exists = False

    def after(self, time, call=None, *args):
        # The animation asks for its next frame this way.
        if time == 0:
            call()


class Variable:
    def __init__(self, value=None):
        self.value = value

    def get(self):
        return self.value

    def set(self, value):
        self.value = value


class Answers(types.ModuleType):
    """Dialogs of the system: they answer what the script wants, and note what they say."""

    def __init__(self, name):
        super().__init__(name)
        self.answer = None
        self.said = []

    def __getattr__(self, name):
        if name.startswith("__"):
            raise AttributeError(name)
        if name.startswith("show"):
            return lambda title, text: self.said.append(text)
        return lambda *args, **options: self.answer


def install_tk():
    tk = types.ModuleType("tkinter")
    for name in ("Tk Frame Button Label Entry Scale Radiobutton Checkbutton PanedWindow "
                 "Scrollbar Toplevel Canvas Menu").split():
        setattr(tk, name, Widget)
    for name in "IntVar BooleanVar StringVar".split():
        setattr(tk, name, Variable)
    for name in ("TOP LEFT RIGHT BOTTOM X Y BOTH W NW CENTER RAISED SUNKEN HORIZONTAL VERTICAL "
                 "END NORMAL DISABLED").split():
        setattr(tk, name, name)
    for name in "filedialog messagebox colorchooser simpledialog".split():
        answers = Answers("tkinter." + name)
        setattr(tk, name, answers)
        sys.modules["tkinter." + name] = answers
    sys.modules["tkinter"] = tk
    # The only part of Pillow that needs Tk.
    image_tk = types.ModuleType("PIL.ImageTk")
    image_tk.PhotoImage = lambda image: image
    sys.modules["PIL.ImageTk"] = image_tk
    import PIL
    PIL.ImageTk = image_tk
    return tk


def load_tool(original):
    path = original / "scripts" / "pipeline" / "xp_tool.py"
    text = path.read_text(encoding="utf8")
    for wrong, right, count in FIXES:
        assert text.count(wrong) == count, wrong
        text = text.replace(wrong, right)
    sys.path.insert(0, str(original))
    spec = importlib.util.spec_from_loader("scripts.pipeline.xp_tool", loader=None)
    module = importlib.util.module_from_spec(spec)
    module.__file__ = str(path)
    module.__package__ = "scripts.pipeline"
    exec(compile(text, str(path), "exec"), module.__dict__)
    module.XPServer.start = lambda server: None
    module.copy = types.SimpleNamespace(deepcopy=snapshot)
    editor = module.SpriteEditor
    # A step counts once something changes; every click was a step.
    def commit_action(self):
        self.before = snapshot(self.xp)

    def settle(self):
        if getattr(self, "before", None) and cells(self.before) != cells(snapshot(self.xp)):
            self.undo_stack.append(self.before)
            del self.undo_stack[:-30]
            self.redo_stack.clear()
            self.before = None

    editor.commit_action = commit_action
    editor.settle = settle
    # Drawing after each step takes too long; it is done when a picture is wanted.
    editor.draw = editor.render_sheet
    editor.render_sheet = lambda self: None
    # The zoomed copy for the window; of the largest sheets it has 171 million pixels.
    editor.update_view = lambda self, _=None: None
    module.CellEditor.draw = module.CellEditor.render
    module.CellEditor.render = lambda self: None
    return module


def with_rows(xp, change):
    result = copy.copy(xp)
    result.layers = [copy.copy(layer) for layer in xp.layers]
    for layer in result.layers:
        layer.data = [change(row) for row in layer.data]
    return result


# Rows and cells of the steps that are kept, each only once.
SHARED = {}


def snapshot(xp):
    """In place of copy.deepcopy, which takes seconds and as much memory as the sheet."""
    def share(row):
        row = tuple(row)
        return SHARED.setdefault(row, row)
    return with_rows(xp, share)


def editable(xp):
    return with_rows(xp, list)


def cells(xp):
    return [layer.data for layer in xp.layers]


def digest(data):
    return hashlib.sha256(data).hexdigest()[:12]


def digest_cells(xp):
    data = bytearray()
    for layer in xp.layers:
        data += b"%d %d " % (layer.width, layer.height)
        for row in layer.data:
            for glyph, fg, bg in row:
                data += bytes((glyph, *fg, *bg))
    return digest(data)


def digest_picture(image):
    return [image.width, image.height, digest(image.convert("RGB").tobytes())]


class Run:
    """One sheet, and what is done with it."""

    def __init__(self, tool, tk, path, dice):
        self.tool, self.tk, self.path, self.dice = tool, tk, path, dice
        self.app = tool.SpriteEditor(Widget())
        tk.filedialog.answer = str(path)
        self.app.load_file()
        SHARED.clear()
        self.app.xp = with_rows(
            self.app.xp, lambda row: [SHARED.setdefault(cell, cell) for cell in row])
        assert self.app.font.glyphs, "the font was not loaded"
        self.app.font.render = functools.lru_cache(4096)(self.app.font.render)
        self.steps = []
        self.digested = None
        self.layer = 1
        self.colors = sorted({color for layer in self.app.xp.layers
                              for row in layer.data for _, fg, bg in row for color in (fg, bg)})
        meta = self.app.meta
        self.columns = sum(meta["anims"]) * meta["projs"]
        # Some maps are a single frame. Its zoomed pictures would need gigabytes.
        size = self.app.xp.layers[1]
        self.is_large = size.width * size.height > 10000 * max(self.columns, 1) * meta["angles"]

    def event(self, x, y, size):
        at = types.SimpleNamespace()
        at.x, at.y = [v * size + self.dice.randrange(size) for v in (x, y)]
        return at

    def color(self):
        return self.dice.choice(self.colors)

    def glyph(self):
        dice = self.dice
        rows = self.app.xp.layers[self.layer].data
        # Half of the time one that is there, or a line that turns.
        return dice.choice([dice.randrange(256), dice.choice([179, 196, 218, 191, 194, 180]),
                            dice.choice(dice.choice(rows))[0]])

    def random_step(self):
        app, dice = self.app, self.dice
        first = app.xp.layers[1]
        actions = ["layer", "select", "select", "zoom", "undo", "undo", "redo"]
        if app.canvas_selection:
            actions += ["rotate", "rotate", "fill", "replace", "replace", "escape"]
        editors = [ed for ed in app.active_editors if ed.winfo_exists()]
        if self.columns and len(editors) < 2:
            actions += ["cells"] * 3
        if editors:
            actions += ["draw"] * 8 + ["tool"] * 6 + ["glyph", "color", "color", "close"]
            actions += ["copy", "paste", "navigate", "navigate"]
            if editors[-1].tool == "select":
                actions += ["draw"] * 6 + ["copy"] * 8
            if editors[-1].clipboard:
                actions += ["paste"] * 10
        action = dice.choice(actions)
        if action == "layer":
            i = dice.randrange(1, len(app.xp.layers))
            app.active_layer_var.set(i)
            app.on_layer_change()
            self.layer = i
            return [action, i]
        if action == "zoom":
            zoom = dice.randrange(1, 9)
            app.zoom_var.set(zoom)
            return [action, zoom]
        if action == "select":
            if not app.selection_mode:
                app.toggle_selection_mode()
            size = 12 * app.zoom_var.get()
            x, y = dice.randrange(first.width), dice.randrange(first.height)
            way = [[x, y]]
            for _ in range(dice.randrange(4)):
                x = min(max(x + dice.randrange(-8, 9), 0), first.width - 1)
                y = min(max(y + dice.randrange(-8, 9), 0), first.height - 1)
                way.append([x, y])
            app.on_canvas_click(self.event(*way[0], size))
            for at in way[1:]:
                app.on_canvas_drag(self.event(*at, size))
            app.on_canvas_release(None)
            return [action, way]
        if action in ("undo", "redo"):
            app.before = None
            getattr(app, action)()
            app.xp = editable(app.xp)
            return [action]
        if action == "escape":
            app.clear_selection()
            return [action]
        if action == "rotate":
            clockwise = dice.random() < 0.5
            app.rotate_selection(clockwise)
            return [action, clockwise]
        if action == "fill":
            dialog = self.tool.FillSelectionDialog(app)
            used = [dice.random() < 0.5 for _ in range(3)]
            glyph, fg, bg = dice.randrange(256), self.color(), self.color()
            for variable, value in zip(
                    (dialog.change_glyph_var, dialog.change_fg_var, dialog.change_bg_var), used):
                variable.set(value)
            dialog.glyph_entry.text = str(glyph)
            dialog.fill_fg, dialog.fill_bg = fg, bg
            return [action, used, [glyph, fg, bg], self.say(dialog._do_fill)]
        if action == "replace":
            dialog = self.tool.FindReplaceDialog(app)
            used = [dice.random() < 0.4 for _ in range(3)]
            x1, y1, x2, y2 = app.canvas_selection
            layer = app.xp.layers[app.active_layer_idx]
            x, y = dice.randrange(x1, x2 + 1), dice.randrange(y1, y2 + 1)
            find = layer.data[y][x] if y < layer.height and x < layer.width else (0, (0,) * 3, (0,) * 3)
            with_ = (dice.randrange(256), self.color(), self.color())
            for variable, value in zip(
                    (dialog.match_glyph_var, dialog.match_fg_var, dialog.match_bg_var), used):
                variable.set(value)
            dialog.find_glyph_entry.text, dialog.repl_glyph_entry.text = str(find[0]), str(with_[0])
            dialog.find_fg, dialog.find_bg = find[1:]
            dialog.replace_fg, dialog.replace_bg = with_[1:]
            return [action, used, find, with_, self.say(dialog._do_replace)]
        if action == "cells":
            if app.selection_mode:
                app.toggle_selection_mode()
            x, y = dice.randrange(first.width), dice.randrange(first.height)
            app.on_canvas_dblclick(self.event(x, y, 12 * app.zoom_var.get()))
            return [action, [x, y]]
        ed = editors[-1]
        if action == "close":
            ed.destroy()
            return [action]
        if action == "tool":
            name = dice.choice(["paint", "half", "dropper", "select", "select", "eraser", "replace"])
            ed.set_tool(name)
            return [action, name]
        if action == "glyph":
            glyph = self.glyph()
            ed.select_char(chr(glyph))
            return [action, glyph]
        if action == "color":
            which, color = dice.choice(["fg", "bg"]), self.color()
            self.tk.colorchooser.answer = (color, "")
            ed.pick_color(which)
            return [action, which, color]
        if action == "navigate":
            way = dice.choice([[1, 0], [-1, 0], [0, 1], [0, -1]])
            ed.navigate(*way)
            return [action, way]
        if action == "copy":
            ed.copy_selection()
            return [action]
        if action == "paste":
            ed.paste_selection()
            return [action]
        way = [[dice.randrange(ed.cw), dice.randrange(ed.ch)]
               for _ in range(dice.randrange(1, 5))]
        ed.on_click(self.event(*way[0], 32))
        for at in way[1:]:
            ed.on_drag(self.event(*at, 32))
        return ["draw", way]

    def say(self, do):
        self.tk.messagebox.said.clear()
        do()
        return self.tk.messagebox.said[0]

    def state(self):
        app = self.app
        editors = [ed for ed in app.active_editors if ed.winfo_exists()]
        # Most steps change nothing.
        now = cells(snapshot(app.xp))
        if self.digested is None or self.digested[0] != now:
            self.digested = [now, digest_cells(app.xp)]
        state = {"cells": self.digested[1], "selection": app.canvas_selection}
        if editors:
            ed = editors[-1]
            state["editor"] = [ed.active_layer, ed.angle, ed.frame, ed.tool, ed.selection,
                               [ed.selected_glyph, ed.selected_fg, ed.selected_bg]]
        return state

    def step(self):
        step = self.random_step()
        self.app.settle()
        self.steps.append([step, self.state()])

    def pictures(self):
        """The sheet and the cell window with some layers hidden."""
        app, dice = self.app, self.dice
        visible = [True] + [dice.random() < 0.8 for _ in app.xp.layers[1:]]
        for i, variable in app.show_layers.items():
            variable.set(visible[i])
        app.draw()
        result = {"visible": visible, "sheet": digest_picture(app.raw_image)}
        editors = [ed for ed in app.active_editors if ed.winfo_exists()]
        if editors and not self.is_large:
            editors[-1].draw()
            result["frame"] = digest_picture(editors[-1].tk_img)
        return result

    def commands(self):
        """Commands of the server, and their answers."""
        server, dice = self.tool.XPServer(self.app), self.dice
        commands = [{"type": "get_state"}, {"type": "nothing"}]
        for name in ("get_preview_frame", "get_preview_frame", "get_preview_sequence",
                     "analyze_sequence", "analyze_sequence"):
            command = {"type": name}
            for key, values in (("anim_idx", range(-1, 4)), ("frame_idx", range(-3, 12)),
                                ("angle_idx", range(-2, 12)), ("proj", range(-1, 3)),
                                ("scale", range(0, 4)), ("include_image", (True, False))):
                if dice.random() < 0.7:
                    command[key] = dice.choice(values)
            commands.append(command)
        return [[command, self.without_png(server._execute(command))] for command in commands]

    def without_png(self, answer):
        """Pictures as hashes of their pixels, and the path as the name of the file."""
        from PIL import Image
        if isinstance(answer, dict):
            answer = {key: self.without_png(value) for key, value in answer.items()}
            if answer.get("filepath"):
                answer["filepath"] = Path(answer["filepath"]).name
            if "image_png_b64" in answer:
                png = io.BytesIO(base64.b64decode(answer["image_png_b64"]))
                answer["image_png_b64"] = digest_picture(Image.open(png))
        elif isinstance(answer, list):
            answer = [self.without_png(value) for value in answer]
        return answer


def record(run):
    for _ in range(40):
        run.step()
    entry = {"sheet": run.path.name, "steps": run.steps, "pictures": run.pictures()}
    if run.columns and not run.is_large:
        entry["commands"] = run.commands()
    return entry


def main():
    original, sprites, out = map(Path, sys.argv[1:])
    sys.dont_write_bytecode = True
    tool = load_tool_with_tk(original)
    # Each sheet is written when it is done, and nothing of it is kept.
    with open(out, "wb") as file, gzip.GzipFile(fileobj=file, mode="wb", mtime=0) as packed:
        for number, path in enumerate(sorted(sprites.glob("*.xp"))):
            with contextlib.redirect_stdout(io.StringIO()):
                entry = record(Run(*tool, path, random.Random(number)))
            packed.write(json.dumps(entry, separators=(",", ":")).encode() + b"\n")
            # The windows of the original refer to each other.
            gc.collect()
            print(path.name, file=sys.stderr)


def load_tool_with_tk(original):
    tk = install_tk()
    return load_tool(original), tk


if __name__ == "__main__":
    main()
