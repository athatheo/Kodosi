#!/usr/bin/env python3
"""Share build caches between linked Git worktrees: the main checkout, a lock, and fast copies.

`worktree.py root` prints the main checkout for justfiles and shell scripts, and
`worktree.py lock <lock-file> <command>` runs a command under the lock."""

# Xcode runs scripts importing this module with its own Python 3.9.
from __future__ import annotations

import contextlib
import os
import shutil
import subprocess
import sys
import time
from collections.abc import Iterator
from pathlib import Path


def shared_root(root: Path) -> Path:
    """Return the main checkout root for linked Git worktrees, or root itself."""
    resolved = root.resolve()
    try:
        result = subprocess.run(
            ["git", "-C", str(resolved), "rev-parse", "--path-format=absolute", "--git-common-dir"],
            check=True,
            capture_output=True,
            text=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return resolved
    common = Path(result.stdout.strip())
    if common.name == ".git" and common.parent.is_dir():
        return common.parent
    return resolved


@contextlib.contextmanager
def file_lock(path: Path) -> Iterator[None]:
    """Serialize shared cache writes across parallel worktrees."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a+b") as handle:
        if sys.platform == "win32":
            import msvcrt

            while True:
                handle.seek(0)
                try:
                    msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                    break
                except OSError:
                    time.sleep(0.2)
            try:
                yield
            finally:
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
        else:
            import fcntl

            fcntl.flock(handle.fileno(), fcntl.LOCK_EX)
            try:
                yield
            finally:
                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


def clone_or_copy(source: Path, destination: Path) -> None:
    """Copy a file, preferring APFS copy-on-write clones on macOS to save disk space."""
    destination.parent.mkdir(parents=True, exist_ok=True)
    temporary = destination.with_name(f".{destination.name}.tmp.{os.getpid()}")
    try:
        if sys.platform == "darwin":
            cloned = subprocess.run(
                ["/bin/cp", "-c", str(source), str(temporary)],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=False,
            )
            if cloned.returncode == 0:
                os.replace(temporary, destination)
                return
        shutil.copy2(source, temporary)
        os.replace(temporary, destination)
    finally:
        if temporary.exists():
            temporary.unlink()


def main() -> None:
    if sys.argv[1:] == ["root"]:
        print(shared_root(Path(__file__).resolve().parents[1]).as_posix())
        return
    if len(sys.argv) < 4 or sys.argv[1] != "lock":
        raise SystemExit("usage: worktree.py root | lock <lock-file> <command> [argument ...]")
    with file_lock(Path(sys.argv[2])):
        sys.exit(subprocess.run(sys.argv[3:], check=False).returncode)


if __name__ == "__main__":
    main()
