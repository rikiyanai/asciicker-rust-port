#!/usr/bin/env python3
"""Starts the map editor of the Numabe town, or one of its command line tools.

    numabe_editor.py [--port 8792]        the editor, a page for a browser
    numabe_editor.py a3d_edit list MAP E N RADIUS_M
    numabe_editor.py a3d_terrain_paint paint MAP ...

They work on assets/a3d/numabe_town, which fetch_numabe.sh --editor gets. The tools change
output.a3d there; the game shows the changes when it loads the map the next time. MAP can
be left out as '-'.
"""

import os
import subprocess
import sys
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
TOWN = SCRIPTS.parent / "assets/a3d/numabe_town"
TOOLS = TOWN / "artifacts/experiments/fl4876_manual_world"


def main():
    arguments = sys.argv[1:]
    if arguments[:1] in (["-h"], ["--help"]):
        sys.exit(__doc__)
    if not (TOOLS / "map_editor.py").is_file():
        sys.exit(f"The editor is not in {TOWN}. Get it with scripts/fetch_numabe.sh --editor")
    try:
        import numpy  # noqa: F401
        import PIL  # noqa: F401
    except ImportError:
        sys.exit(f"The editor needs numpy and Pillow: {sys.executable} -m pip install numpy Pillow")

    if arguments and not arguments[0].startswith("-"):
        tool, arguments = TOOLS / f"{arguments[0]}.py", arguments[1:]
        if not tool.is_file():
            sys.exit(f"There is no tool {tool.stem}")
        arguments = [str(TOWN / "output.a3d") if a == "-" else a for a in arguments]
    else:
        tool = TOOLS / "map_editor.py"
        arguments += ["--build", str(TOWN)]
    environment = dict(os.environ)
    if sys.platform == "win32":
        paths = [str(SCRIPTS / "windows"), environment.get("PYTHONPATH", "")]
        environment["PYTHONPATH"] = os.pathsep.join(filter(None, paths))
    # Without utf8 Windows reads the files of the editor in its own code page.
    command = [sys.executable, "-X", "utf8", str(tool), *arguments]
    try:
        sys.exit(subprocess.run(command, env=environment).returncode)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
