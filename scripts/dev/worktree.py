#!/usr/bin/env python3
# Xcode runs scripts that import this module with Python 3.9.
from __future__ import annotations

import contextlib
import errno
import os
import shutil
import subprocess
import sys
import time
from collections.abc import Iterator
from pathlib import Path
from typing import IO


def shared_root(root: Path) -> Path:
    resolved = root.resolve()
    try:
        out = subprocess.run(
            ["git", "-C", str(resolved), "rev-parse", "--path-format=absolute", "--git-common-dir"],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return resolved
    common = Path(out)
    return common.parent if common.name == ".git" and common.parent.is_dir() else resolved


def _lock_handle(handle: IO[bytes]) -> bool:
    try:
        if sys.platform == "win32":
            import msvcrt
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError as error:
        if error.errno in (errno.EAGAIN, errno.EWOULDBLOCK, errno.EACCES):
            return False
        raise
    return True


def _unlock_handle(handle: IO[bytes]) -> None:
    if sys.platform == "win32":
        import msvcrt
        handle.seek(0)
        msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
    else:
        import fcntl
        fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


@contextlib.contextmanager
def file_lock(path: Path) -> Iterator[IO[bytes]]:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a+b") as handle:
        while not _lock_handle(handle):
            time.sleep(0.2)
        try:
            yield handle
        finally:
            _unlock_handle(handle)


@contextlib.contextmanager
def try_file_lock(path: Path) -> Iterator[bool]:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a+b") as handle:
        if not _lock_handle(handle):
            yield False
            return
        try:
            yield True
        finally:
            _unlock_handle(handle)


def clone_or_copy(source: Path, destination: Path) -> None:
    destination.parent.mkdir(parents=True, exist_ok=True)
    tmp = destination.with_name(f".{destination.name}.tmp.{os.getpid()}")
    try:
        if sys.platform == "darwin" and subprocess.run(
            ["/bin/cp", "-cp", str(source), str(tmp)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False
        ).returncode == 0:
            os.replace(tmp, destination)
            return
        shutil.copy2(source, tmp)
        os.replace(tmp, destination)
    finally:
        tmp.unlink(missing_ok=True)


def run_locked(handle: IO[bytes], command: list[str]) -> int:
    if os.name == "posix":
        # The command keeps the lock if its caller is interrupted.
        os.set_inheritable(handle.fileno(), True)
        os.execvp(command[0], command)
    return subprocess.run(command, check=False).returncode


def main() -> None:
    args = sys.argv[1:]
    if args == ["root"]:
        print(shared_root(Path(__file__).resolve().parents[2]).as_posix())
    elif len(args) >= 3 and args[0] == "lock":
        with file_lock(Path(args[1])) as handle:
            sys.exit(run_locked(handle, args[2:]))
    else:
        raise SystemExit("usage: worktree.py root | lock <file> <cmd>...")


if __name__ == "__main__":
    main()
