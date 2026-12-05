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


def own_stack(stack: str, action: str) -> None:
    repo = Path(__file__).resolve().parents[2].resolve()
    tools = shared_root(repo) / ".tools"
    owner = tools / f"stack.{stack}.owner"

    def running() -> bool:
        return stack == "backend" and bool(
            subprocess.run(["docker", "ps", "-q", "--filter", "label=com.docker.compose.project=kodosi-local"], capture_output=True, text=True, check=True).stdout.strip()
        )

    with file_lock(tools / f"stack.{stack}.lock"):
        current = owner.read_text(encoding="utf-8").strip() if owner.is_file() else ""
        other_alive = bool(current) and current != str(repo) and Path(current).is_dir() and running()
        if action == "claim":
            if other_alive:
                raise SystemExit(f"Local {stack} stack is already owned by {current}.")
            owner.write_text(f"{repo}\n", encoding="utf-8")
        elif action == "release":
            if other_alive:
                raise SystemExit(f"Refusing to stop {stack} stack owned by {current}.")
            owner.unlink(missing_ok=True)


def main() -> None:
    args = sys.argv[1:]
    if args == ["root"]:
        print(shared_root(Path(__file__).resolve().parents[2]).as_posix())
    elif len(args) == 3 and args[0] == "own":
        own_stack(args[1], args[2])
    elif len(args) >= 3 and args[0] == "lock":
        with file_lock(Path(args[1])) as handle:
            if os.name == "posix":
                # The installer owns the lock even if its caller is interrupted.
                os.set_inheritable(handle.fileno(), True)
                os.execvp(args[2], args[2:])
            sys.exit(subprocess.run(args[2:], check=False).returncode)
    else:
        raise SystemExit("usage: worktree.py root | own <stack> <claim|release> | lock <file> <cmd>...")


if __name__ == "__main__":
    main()
