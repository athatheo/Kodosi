#!/usr/bin/env python3

import json
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LIBS = ROOT / "libs"


def dependencies(manifest: Path):
    if manifest.name == "Cargo.toml":
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        for table in (data, data.get("workspace", {}), *data.get("target", {}).values()):
            for kind in ("dependencies", "dev-dependencies", "build-dependencies"):
                for name, spec in table.get(kind, {}).items():
                    if isinstance(spec, dict) and "path" in spec:
                        yield name, spec["path"]
    else:
        data = json.loads(manifest.read_text(encoding="utf-8"))
        for kind in ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies"):
            for name, spec in data.get(kind, {}).items():
                if spec.startswith(("file:", "link:", "./", "../", "/")):
                    yield name, spec.removeprefix("file:").removeprefix("link:")


def main() -> int:
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard",
         "--", "libs/**/Cargo.toml", "libs/**/package.json"], cwd=ROOT, text=True,
    )
    failed = False
    for file in files.split("\0"):
        manifest = ROOT / file
        if not manifest.is_file():
            continue
        for name, path in dependencies(manifest):
            if not (manifest.parent / path).resolve().is_relative_to(LIBS):
                print(f"{file}: {name} depends on a path outside libs/ ({path})", file=sys.stderr)
                failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
