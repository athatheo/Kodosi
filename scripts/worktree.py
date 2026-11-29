#!/usr/bin/env python3
"""Share build caches between linked Git worktrees: the main checkout, a lock, and fast copies.

`worktree.py root` prints the main checkout for justfiles and shell scripts,
`worktree.py lock <lock-file> <command>` runs a command under the lock, and
`worktree.py turn <command>` runs a check when no other check of these worktrees runs."""

# Xcode runs scripts importing this module with its own Python 3.9.
from __future__ import annotations

import contextlib
import errno
import os
import shutil
import subprocess
import sys
import time
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import IO

TURN = "KODOSI_CHECK_TURN"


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


def _locked(handle: IO[bytes]) -> bool:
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


@contextlib.contextmanager
def file_lock(path: Path, waiting: Callable[[], None] | None = None) -> Iterator[None]:
    """Serialize work across parallel worktrees. `waiting` runs once if another process has the lock."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a+b") as handle:
        while not _locked(handle):
            if waiting:
                waiting()
                waiting = None
            time.sleep(0.2)
        try:
            yield
        finally:
            if sys.platform == "win32":
                import msvcrt

                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                import fcntl

                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


def take_turn(command: list[str]) -> int:
    """Run a check alone: checks that run together slow each other and fail tests that have time limits."""
    if os.environ.get(TURN):
        return subprocess.run(command, check=False).returncode
    tools = shared_root(Path(__file__).resolve().parents[1]) / ".tools"
    holder = tools / "check.turn.holder"

    def waiting() -> None:
        running = holder.read_text(encoding="utf-8").strip() if holder.is_file() else "another check"
        print(f"[*] Waiting for a turn. Running now: {running}", file=sys.stderr, flush=True)

    with file_lock(tools / "check.turn", waiting):
        holder.write_text(f"{' '.join(command)} in {Path.cwd()} (process {os.getpid()})\n", encoding="utf-8")
        return subprocess.run(command, env={**os.environ, TURN: "1"}, check=False).returncode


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
    if len(sys.argv) > 2 and sys.argv[1] == "turn":
        sys.exit(take_turn(sys.argv[2:]))
    if len(sys.argv) < 4 or sys.argv[1] != "lock":
        raise SystemExit("usage: worktree.py root | turn <command> [argument ...] | lock <lock-file> <command> [argument ...]")
    with file_lock(Path(sys.argv[2])):
        sys.exit(subprocess.run(sys.argv[3:], check=False).returncode)


if __name__ == "__main__":
    main()
