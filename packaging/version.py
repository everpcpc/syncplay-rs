"""Keep the desktop manifest, CLI, server crate and dependency locks in step."""

import json
import re
import sys
from pathlib import Path


def update_version(part):
    root = Path(__file__).resolve().parents[1]
    desktop = root / "apps/desktop"
    native = desktop / "ext/syncplay-native"
    server = root / "crates/server/Cargo.toml"
    manifest = desktop / "nsh.json"
    lock = desktop / "nsh.lock"
    config = json.loads(manifest.read_text())
    modules = json.loads(lock.read_text())
    current = config["version"]
    numbers = list(map(int, current.split(".")))
    index = ("major", "minor", "patch").index(part)
    numbers[index] += 1
    numbers[index + 1 :] = [0] * (2 - index)
    version = ".".join(map(str, numbers))
    config["version"] = version
    config["build"] += 1
    module = next(p for p in modules["packages"] if p["name"] == "syncplay-native")
    if module["version"] != current:
        raise SystemExit(f"{lock} is out of sync with {manifest}")
    module["version"] = version
    edits = {}
    for path in (native / "Cargo.toml", native / "Cargo.lock"):
        text, count = re.subn(
            rf'(?m)^name = "syncplay-native"\nversion = "{re.escape(current)}"$',
            f'name = "syncplay-native"\nversion = "{version}"',
            path.read_text(),
        )
        if count != 1:
            raise SystemExit(f"{path} is out of sync with {manifest}")
        edits[path] = text
    # syncplay-server's package version names its release tarballs.
    for path in (server, root / "Cargo.lock"):
        text, count = re.subn(
            rf'(?m)^name = "syncplay-server"\nversion = "{re.escape(current)}"$',
            f'name = "syncplay-server"\nversion = "{version}"',
            path.read_text(),
        )
        if count != 1:
            raise SystemExit(f"{path} is out of sync with {manifest}")
        edits[path] = text
    for path, data in ((manifest, config), (lock, modules)):
        edits[path] = json.dumps(data, indent=2) + "\n"
    for path, text in edits.items():
        path.write_text(text)
    print(f"Syncplay {current} → {version}")


if __name__ == "__main__":
    update_version(sys.argv[1])
