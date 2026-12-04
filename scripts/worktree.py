#!/usr/bin/env python3
# Xcode runs scripts that import this module with Python 3.9.
from __future__ import annotations

import contextlib
import errno
import os
import shutil
import signal
import subprocess
import sys
import time
from collections.abc import Callable, Iterable, Iterator
from pathlib import Path
from typing import IO, Any

TURN = "KODOSI_CHECK_TURN"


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


def _lock_handle(handle: IO[bytes], *, shared: bool = False) -> bool:
    try:
        if sys.platform == "win32":
            import msvcrt
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(handle.fileno(), (fcntl.LOCK_SH if shared else fcntl.LOCK_EX) | fcntl.LOCK_NB)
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
def file_lock(path: Path, waiting: Callable[[], None] | None = None) -> Iterator[None]:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a+b") as handle:
        while not _lock_handle(handle):
            if waiting:
                waiting()
                waiting = None
            time.sleep(0.2)
        try:
            yield
        finally:
            _unlock_handle(handle)


@contextlib.contextmanager
def try_file_lock(path: Path, *, shared: bool = False) -> Iterator[bool]:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a+b") as handle:
        if not _lock_handle(handle, shared=shared):
            yield False
            return
        try:
            yield True
        finally:
            _unlock_handle(handle)


def _descendant_pids(root_pids: Iterable[int]) -> list[int]:
    if sys.platform == "win32":
        return []
    ps = subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True, check=False)
    if ps.returncode != 0:
        return []
    children: dict[int, list[int]] = {}
    for line in ps.stdout.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[0].isdigit() and parts[1].isdigit():
            children.setdefault(int(parts[1]), []).append(int(parts[0]))
    ordered: list[int] = []
    stack = list(root_pids)
    seen = set(stack)
    while stack:
        for child in children.get(stack.pop(), ()):
            if child not in seen:
                seen.add(child)
                ordered.append(child)
                stack.append(child)
    ordered.reverse()
    return ordered


def _pid_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def _kill_pids(pids: Iterable[int], sig: int) -> None:
    for pid in pids:
        try:
            os.kill(pid, sig)
        except OSError:
            pass


class _Terminated(BaseException):
    def __init__(self, signum: int) -> None:
        super().__init__(signum)
        self.signum = signum


def terminate_tree(procs: Iterable[subprocess.Popen[Any]], *, timeout: float = 2.0) -> None:
    active = [p for p in procs if p.returncode is None]
    if not active:
        return
    if sys.platform == "win32":
        for p in active:
            p.terminate()
        deadline = time.monotonic() + timeout
        for p in active:
            try:
                p.wait(timeout=max(0.0, deadline - time.monotonic()))
            except subprocess.TimeoutExpired:
                p.kill()
        return

    descendants = _descendant_pids(p.pid for p in active)
    _kill_pids(descendants, signal.SIGTERM)
    _kill_pids((p.pid for p in active), signal.SIGTERM)
    deadline = time.monotonic() + timeout
    for p in active:
        try:
            p.wait(timeout=max(0.0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            pass
    while time.monotonic() < deadline and any(_pid_alive(pid) for pid in descendants):
        time.sleep(0.05)
    _kill_pids(_descendant_pids(p.pid for p in active) + descendants, signal.SIGKILL)
    for p in active:
        if p.returncode is None:
            _kill_pids([p.pid], signal.SIGKILL)
            try:
                p.wait(timeout=1.0)
            except subprocess.TimeoutExpired:
                pass


def _run_forwarded(command: list[str], env: dict[str, str] | None = None) -> int:
    proc = subprocess.Popen(command, env=env)
    sigs = [signal.SIGINT, signal.SIGTERM] + ([signal.SIGHUP] if hasattr(signal, "SIGHUP") else [])
    prev = {s: signal.signal(s, lambda signum, _f: (_ for _ in ()).throw(_Terminated(signum))) for s in sigs}
    try:
        return proc.wait()
    except _Terminated as exc:
        for s in sigs:
            signal.signal(s, signal.SIG_IGN)
        terminate_tree([proc])
        return 128 + exc.signum
    finally:
        for s, handler in prev.items():
            signal.signal(s, handler)


def take_turn(command: list[str], lane: str = "turn") -> int:
    if os.environ.get(TURN) == lane or os.environ.get("KODOSI_NO_TURN") == "1":
        return _run_forwarded(command)
    tools = shared_root(Path(__file__).resolve().parents[1]) / ".tools"
    lock_name = "check.turn" if lane == "turn" else f"check.{lane}.turn"
    holder = tools / f"{lock_name}.holder"
    with file_lock(tools / lock_name, lambda: print(f"[*] Waiting for {lane} lane...", file=sys.stderr, flush=True)):
        holder.write_text(f"{' '.join(command)} in {Path.cwd()} (pid {os.getpid()})\n", encoding="utf-8")
        return _run_forwarded(command, env={**os.environ, TURN: lane})


def clone_or_copy(source: Path, destination: Path) -> None:
    destination.parent.mkdir(parents=True, exist_ok=True)
    tmp = destination.with_name(f".{destination.name}.tmp.{os.getpid()}")
    try:
        if sys.platform == "darwin" and subprocess.run(
            ["/bin/cp", "-c", str(source), str(tmp)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False
        ).returncode == 0:
            os.replace(tmp, destination)
            return
        shutil.copy2(source, tmp)
        os.replace(tmp, destination)
    finally:
        tmp.unlink(missing_ok=True)


def own_stack(stack: str, action: str) -> None:
    repo = Path(__file__).resolve().parents[1].resolve()
    tools = shared_root(repo) / ".tools"
    owner = tools / f"stack.{stack}.owner"

    def running() -> bool:
        return stack == "backend" and bool(
            subprocess.run(["docker", "compose", "-p", "kodosi-local", "ps", "-q"], capture_output=True, text=True, check=False).stdout.strip()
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
        print(shared_root(Path(__file__).resolve().parents[1]).as_posix())
    elif len(args) == 3 and args[0] == "own":
        own_stack(args[1], args[2])
    elif len(args) >= 2 and args[0] == "turn":
        lane = "turn"
        rest = args[1:]
        if len(rest) >= 3 and rest[0] == "--lane":
            lane, rest = rest[1], rest[2:]
        sys.exit(take_turn(rest, lane=lane))
    elif len(args) >= 3 and args[0] == "lock":
        with file_lock(Path(args[1])):
            sys.exit(_run_forwarded(args[2:]))
    else:
        raise SystemExit("usage: worktree.py root | own <stack> <claim|release> | turn [--lane <name>] <cmd>... | lock <file> <cmd>...")


if __name__ == "__main__":
    main()
