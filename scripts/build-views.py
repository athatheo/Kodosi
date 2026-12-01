#!/usr/bin/env python3
"""Build the view bundle of a library when its sources change and copy it to <output-dir>."""

# Xcode runs this with its own Python 3.9.
from __future__ import annotations

import argparse
import filecmp
import hashlib
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

from bun import bun
from worktree import file_lock, shared_root

ROOT = Path(__file__).resolve().parent.parent
LIBRARIES = ("documents", "notes")
NOT_SOURCES = {"node_modules", "dist"}
KEEP_CACHED = 4
SCRIPTS = {".ts", ".tsx", ".js", ".mjs", ".css"}
RELATIVE_IMPORT = re.compile(r"""\b(?:from|import)\s*\(?\s*["'](\.{1,2}/[^"']+)["']""")


def source_digest(views: Path) -> str:
    """A digest of the sources of the views and of the files outside them that they import, such as
    the schema of a document's crate."""
    hasher = hashlib.sha256()
    hasher.update((ROOT / ".bun-version").read_bytes())
    entries: list[tuple[str, Path]] = []
    imported: set[Path] = set()
    for folder, folders, files in os.walk(views):
        folders[:] = sorted(name for name in folders if name not in NOT_SOURCES)
        for name in sorted(files):
            path = Path(folder) / name
            entries.append((path.relative_to(views).as_posix(), path))
            if path.suffix in SCRIPTS:
                for target in RELATIVE_IMPORT.findall(path.read_text(encoding="utf-8", errors="replace")):
                    imported.add((path.parent / target).resolve())
    inside, root = views.resolve(), ROOT.resolve()
    for path in sorted(imported):
        if path.is_file() and inside not in path.parents and root in path.parents:
            entries.append((path.relative_to(root).as_posix(), path))
    for relative, path in entries:
        hasher.update(relative.encode("utf-8"))
        hasher.update(b"\0")
        hasher.update(path.read_bytes())
        hasher.update(b"\0")
    return hasher.hexdigest()[:16]


def ensure_built(views: Path, cache: Path) -> Path:
    """Give the cached bundle of these sources, built now if no worktree built it before. Call under the lock."""
    digest = source_digest(views)
    cached = cache / digest
    if (cached / "index.html").is_file():
        # The newest use keeps a bundle, so a worktree that builds often does not lose its own.
        os.utime(cached)
        return cached
    program = bun()
    subprocess.run([program, "ci"], cwd=views, check=True)
    subprocess.run([program, "run", "build"], cwd=views, check=True)
    staging = Path(tempfile.mkdtemp(prefix=".stage-", dir=cache))
    try:
        shutil.copytree(views / "dist", staging / "dist")
        os.replace(staging / "dist", cached)
    finally:
        shutil.rmtree(staging, ignore_errors=True)
    prune_cache(cache, digest)
    return cached


def prune_cache(cache: Path, keep: str) -> None:
    entries = sorted(
        (path for path in cache.iterdir() if path.is_dir() and not path.name.startswith(".") and path.name != keep),
        key=lambda path: path.stat().st_mtime,
        reverse=True,
    )
    for stale in entries[KEEP_CACHED - 1 :]:
        shutil.rmtree(stale, ignore_errors=True)


def sync_tree(source: Path, destination: Path) -> None:
    destination.mkdir(parents=True, exist_ok=True)
    expected: set[Path] = set()
    for folder, _, files in os.walk(source):
        relative_folder = Path(folder).relative_to(source)
        target_folder = destination / relative_folder
        target_folder.mkdir(parents=True, exist_ok=True)
        expected.add(target_folder)
        for name in files:
            src = Path(folder) / name
            dst = target_folder / name
            expected.add(dst)
            if not dst.is_file() or not filecmp.cmp(src, dst, shallow=False):
                shutil.copy2(src, dst)
    for folder, folders, files in os.walk(destination, topdown=False):
        for name in files:
            path = Path(folder) / name
            if path not in expected:
                path.unlink()
        for name in folders:
            path = Path(folder) / name
            if path not in expected:
                shutil.rmtree(path, ignore_errors=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("library", choices=LIBRARIES)
    parser.add_argument("--output-dir", type=Path, required=True)
    arguments = parser.parse_args()
    cache = shared_root(ROOT) / ".tools" / "views" / arguments.library
    with file_lock(cache / ".lock"):
        sync_tree(ensure_built(ROOT / arguments.library / "views", cache), arguments.output_dir)


if __name__ == "__main__":
    main()
