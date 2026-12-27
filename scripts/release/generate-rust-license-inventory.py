#!/usr/bin/env python3
"""Collects the license texts of the Rust crates that ship with a program. A crate without a text of
its own takes the one that the overrides file names for it."""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NOTICE = re.compile(r"^(?:licen[cs]e|copying|notice)", re.I)


def fail(message: str) -> None:
    raise SystemExit(f"Rust license inventory error: {message}")


def identity(package: dict) -> tuple[str, str, str]:
    return package["name"], package["version"], package["source"]


def shipped(metadata: dict, root_names: list[str]) -> list[dict]:
    """The crates of others that the roots need when they run."""
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    pending = [name for name, package in packages.items() if package["source"] is None and package["name"] in root_names]
    if len(pending) != len(root_names):
        fail(f"the roots {', '.join(root_names)} were not all resolved")
    closure: set[str] = set()
    while pending:
        package = pending.pop()
        if package not in closure:
            closure.add(package)
            pending += [
                dependency["pkg"]
                for dependency in nodes[package]["deps"]
                if any(kind["kind"] is None for kind in dependency["dep_kinds"])
            ]
    external = (packages[package] for package in closure if packages[package]["source"] is not None)
    return sorted(external, key=lambda package: (package["name"].casefold(), package["version"], package["source"]))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", required=True, type=Path)
    parser.add_argument("--target", required=True)
    parser.add_argument("--no-default-features", action="store_true")
    parser.add_argument("--features", help="additional Cargo features")
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--overrides", type=Path, default=ROOT / "scripts/licenses/rust-license-overrides.json")
    parser.add_argument(
        "--root",
        action="append",
        help="a package of the manifest whose dependencies ship; the runtime and its C API by default",
    )
    arguments = parser.parse_args()
    root_names = sorted(arguments.root or ["kodosi-ffi-c", "kodosi-runtime"])
    overrides = {
        identity(override): override
        for override in json.loads(arguments.overrides.read_text(encoding="utf-8"))["overrides"]
    }
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", arguments.target,
               "--manifest-path", str(arguments.manifest)]
    if arguments.no_default_features:
        command.append("--no-default-features")
    if arguments.features:
        command += ["--features", arguments.features]
    metadata = json.loads(subprocess.run(command, stdout=subprocess.PIPE, check=True).stdout)

    output = arguments.output_dir
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    inventory = []
    for package in shipped(metadata, root_names):
        about = f"{package['name']} {package['version']}"
        crate = Path(package["manifest_path"]).parent
        texts = {
            path.relative_to(crate): path
            for path in sorted(crate.rglob("*"))
            if NOTICE.match(path.name) and path.is_file() and not path.is_symlink()
        }
        if not texts:
            override = overrides.get(identity(package))
            if override is None:
                fail(f"{about} has no LICENSE, COPYING or NOTICE text")
            if override["license"] != package["license"]:
                fail(f"{about} has another license than its override")
            source = arguments.overrides.parent / override["file"]
            texts = {Path(source.name): source}
        # Two sources can have a crate with the same name and version.
        origin = hashlib.sha256(package["id"].encode("utf-8")).hexdigest()[:16]
        folder = Path("licenses") / f"{package['name']}-{package['version']}-{origin}"
        for name, source in texts.items():
            destination = output / folder / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, destination)
        inventory.append(
            {
                "name": package["name"],
                "version": package["version"],
                "license": package["license"] or fail(f"{about} has no declared license"),
                "source": package["source"],
                "repository": package["repository"],
                "licenseFiles": [{"path": str(folder / name)} for name in texts],
            }
        )
    document = {"target": arguments.target, "roots": root_names, "dependencies": inventory}
    (output / "rust-dependency-licenses.json").write_text(
        json.dumps(document, ensure_ascii=False, indent=1) + "\n", encoding="utf-8"
    )
    print(f"Rust dependency licenses: {len(inventory)} packages")


if __name__ == "__main__":
    main()
