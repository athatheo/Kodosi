#!/usr/bin/env python3
"""Build the live-documents view bundle when its sources change and copy it to <output-dir>."""

# Xcode runs this with its own Python 3.9.
from __future__ import annotations

import argparse
import filecmp
import hashlib
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from bun import bun
from worktree import file_lock, shared_root

ROOT = Path(__file__).resolve().parent.parent
VIEWS = ROOT / "documents" / "views"
BUILT = VIEWS / "dist"
CACHE = shared_root(ROOT) / ".tools" / "document-views"
NOT_SOURCES = {"node_modules", "dist"}
KEEP_CACHED = 4


def source_digest() -> str:
    hasher = hashlib.sha256()
    hasher.update((ROOT / ".bun-version").read_bytes())
    entries: list[tuple[str, Path]] = []
    for folder, folders, files in os.walk(VIEWS):
        folders[:] = sorted(name for name in folders if name not in NOT_SOURCES)
        for name in sorted(files):
            path = Path(folder) / name
            entries.append((path.relative_to(VIEWS).as_posix(), path))
    for relative, path in entries:
        hasher.update(relative.encode("utf-8"))
        hasher.update(b"\0")
        hasher.update(path.read_bytes())
        hasher.update(b"\0")
    return hasher.hexdigest()[:16]


def ensure_built(digest: str) -> Path:
    """Give the cached bundle of these sources, built now if no worktree built it before. Call under the lock."""
    cached = CACHE / digest
    if (cached / "index.html").is_file():
        # The newest use keeps a bundle, so a worktree that builds often does not lose its own.
        os.utime(cached)
        return cached
    program = bun()
    subprocess.run([program, "ci"], cwd=VIEWS, check=True)
    subprocess.run([program, "run", "build"], cwd=VIEWS, check=True)
    staging = Path(tempfile.mkdtemp(prefix=".stage-", dir=CACHE))
    try:
        shutil.copytree(BUILT, staging / "dist")
        os.replace(staging / "dist", cached)
    finally:
        shutil.rmtree(staging, ignore_errors=True)
    prune_cache(digest)
    return cached


def prune_cache(keep: str) -> None:
    entries = sorted(
        (path for path in CACHE.iterdir() if path.is_dir() and not path.name.startswith(".") and path.name != keep),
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
    parser.add_argument("--output-dir", type=Path, required=True)
    arguments = parser.parse_args()
    digest = source_digest()
    with file_lock(CACHE / ".lock"):
        sync_tree(ensure_built(digest), arguments.output_dir)


if __name__ == "__main__":
    main()
