#!/usr/bin/env python3
"""Fetch the exact Sculpture Garden assets and notices used by the CP437 runtime."""
import argparse
import hashlib
import json
import re
from pathlib import Path
from urllib.parse import quote
from urllib.request import urlopen

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true", help="verify installed files without downloading")
    parser.add_argument("--featured", action="store_true", help="install the CP437 Moon and SBU maps")
    args = parser.parse_args()
    manifest = "featured-source.json" if args.featured else "garden-source.json"
    source = json.loads((HERE / manifest).read_text(encoding="utf-8"))
    for entry in source["files"]:
        path = ROOT / entry["path"]
        if path.exists():
            data = path.read_bytes()
        elif args.check:
            raise SystemExit(f"Missing {path}")
        else:
            revision = source["revision"]
            if not re.fullmatch(r"[0-9a-f]{40}", revision):
                raise SystemExit("Garden source revision must be a reviewed commit")
            remote = entry.get("source", entry["path"])
            url = f"https://raw.githubusercontent.com/{source['repository']}/{revision}/{quote(remote)}"
            with urlopen(url, timeout=60) as response:
                data = response.read()
        if hashlib.sha256(data).hexdigest() != entry["sha256"]:
            raise SystemExit(f"Unexpected content: {path}")
        if not args.check and not path.exists():
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("xb") as output:
                output.write(data)
    print(f"Verified {len(source['files'])} files from {manifest}")


if __name__ == "__main__":
    main()
