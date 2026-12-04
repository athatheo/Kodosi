#!/usr/bin/env python3

# Xcode runs scripts that import this module with its own Python 3.9.
from __future__ import annotations

import contextlib
import errno
import glob
import json
import os
import re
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


def _lock_handle(handle: IO[bytes], *, shared: bool = False) -> bool:
    try:
        if sys.platform == "win32":
            import msvcrt

            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            mode = fcntl.LOCK_SH if shared else fcntl.LOCK_EX
            fcntl.flock(handle.fileno(), mode | fcntl.LOCK_NB)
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
        pid = stack.pop()
        for child in children.get(pid, ()):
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


class _Terminated(BaseException):
    def __init__(self, signum: int) -> None:
        super().__init__(signum)
        self.signum = signum


def terminate_tree(procs: Iterable[subprocess.Popen[Any]], *, timeout: float = 2.0) -> None:
    """Terminate child processes and all descendants (deepest first) before returning."""
    active = [proc for proc in procs if proc.returncode is None]
    if not active:
        return
    if sys.platform == "win32":
        for proc in active:
            try:
                proc.terminate()
            except OSError:
                pass
        deadline = time.monotonic() + timeout
        for proc in active:
            try:
                proc.wait(timeout=max(0.0, deadline - time.monotonic()))
            except subprocess.TimeoutExpired:
                try:
                    proc.kill()
                except OSError:
                    pass
        return

    # Terminate deepest descendants before direct children so lane locks stay held until builds stop.
    descendants = _descendant_pids(proc.pid for proc in active)
    for pid in descendants:
        try:
            os.kill(pid, signal.SIGTERM)
        except OSError:
            pass
    for proc in active:
        try:
            os.kill(proc.pid, signal.SIGTERM)
        except OSError:
            pass

    deadline = time.monotonic() + timeout
    for proc in active:
        try:
            proc.wait(timeout=max(0.0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            pass
    while time.monotonic() < deadline and any(_pid_alive(pid) for pid in descendants):
        time.sleep(0.05)

    for pid in _descendant_pids(proc.pid for proc in active) + descendants:
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass
    for proc in active:
        if proc.returncode is None:
            try:
                os.kill(proc.pid, signal.SIGKILL)
                proc.wait(timeout=1.0)
            except (OSError, subprocess.TimeoutExpired):
                pass


def _run_forwarded(command: list[str], env: dict[str, str] | None = None) -> int:
    proc = subprocess.Popen(command, env=env)
    previous: dict[int, Any] = {}
    signals = [signal.SIGINT, signal.SIGTERM]
    if hasattr(signal, "SIGHUP"):
        signals.append(signal.SIGHUP)

    def handle(signum: int, _frame: object) -> None:
        raise _Terminated(signum)

    for sig in signals:
        previous[sig] = signal.signal(sig, handle)
    try:
        return proc.wait()
    except _Terminated as exc:
        for sig in signals:
            signal.signal(sig, signal.SIG_IGN)
        terminate_tree([proc])
        return 128 + exc.signum
    finally:
        for sig, prev in previous.items():
            signal.signal(sig, prev)


def take_turn(command: list[str], lane: str = "turn") -> int:
    if os.environ.get(TURN) == lane or os.environ.get("KODOSI_NO_TURN") == "1":
        return _run_forwarded(command)
    tools = shared_root(Path(__file__).resolve().parents[1]) / ".tools"
    lock_name = "check.turn" if lane == "turn" else f"check.{lane}.turn"
    holder = tools / f"{lock_name}.holder"

    def waiting() -> None:
        running = holder.read_text(encoding="utf-8").strip() if holder.is_file() else "another check"
        print(f"[*] Waiting for {lane} lane. Running now: {running}", file=sys.stderr, flush=True)

    with file_lock(tools / lock_name, waiting):
        holder.write_text(f"{' '.join(command)} in {Path.cwd()} (process {os.getpid()})\n", encoding="utf-8")
        return _run_forwarded(command, env={**os.environ, TURN: lane})


def clone_or_copy(source: Path, destination: Path) -> None:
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


def _parse_manifest_names_and_refs(manifest: Path) -> tuple[str | None, list[Path]]:
    """Python 3.9-compatible Cargo.toml scanner returning (package_name, referenced_dirs)."""
    text = manifest.read_text(encoding="utf-8", errors="replace")
    pkg_name: str | None = None
    refs: list[Path] = []
    folder = manifest.parent

    # Package name inside [package] section
    pkg_match = re.search(r"(?m)^\[package\]\s*(.*?)(?=^\[|\Z)", text, re.S)
    if pkg_match:
        name_match = re.search(r'(?m)^\s*name\s*=\s*"([^"]+)"', pkg_match.group(1))
        if name_match:
            pkg_name = name_match.group(1)

    # Workspace members (with glob support like "crates/*")
    ws_match = re.search(r"(?m)^\[workspace\]\s*(.*?)(?=^\[|\Z)", text, re.S)
    if ws_match:
        members_match = re.search(r"members\s*=\s*\[(.*?)\]", ws_match.group(1), re.S)
        if members_match:
            for raw in re.findall(r'"([^"]+)"', members_match.group(1)):
                if any(ch in raw for ch in "*?["):
                    for expanded in glob.glob(str(folder / raw)):
                        refs.append(Path(expanded).resolve())
                else:
                    refs.append((folder / raw).resolve())

    # Local path dependencies anywhere in the manifest
    for raw_path in re.findall(r'\bpath\s*=\s*"([^"]+)"', text):
        candidate = (folder / raw_path).resolve()
        if (candidate / "Cargo.toml").is_file():
            refs.append(candidate)

    return pkg_name, refs


def _local_package_names(workspace_dir: Path) -> set[str]:
    """Return all workspace member and local path-dependency package names (hyphen & underscore forms).
    Works under Python 3.9+ (Xcode) as well as Python 3.12+."""
    names: set[str] = set()

    # Fast authoritative path: cargo metadata when available
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
    manifest = workspace_dir / "Cargo.toml"
    if manifest.is_file() and Path(cargo).is_file():
        meta = subprocess.run(
            [cargo, "metadata", "--manifest-path", str(manifest), "--format-version", "1", "--no-deps"],
            capture_output=True,
            text=True,
            check=False,
        )
        if meta.returncode == 0:
            try:
                data = json.loads(meta.stdout)
                for pkg in data.get("packages", ()):
                    name = pkg.get("name")
                    if isinstance(name, str):
                        names.add(name)
                        names.add(name.replace("-", "_"))
            except Exception:
                pass

    # Always also walk local path dependencies recursively (cargo metadata --no-deps omits external-workspace path deps)
    visited: set[Path] = set()
    queue = [workspace_dir.resolve()]
    while queue:
        folder = queue.pop()
        if folder in visited:
            continue
        visited.add(folder)
        m = folder / "Cargo.toml"
        if not m.is_file():
            continue
        pkg, refs = _parse_manifest_names_and_refs(m)
        if pkg:
            names.add(pkg)
            names.add(pkg.replace("-", "_"))
        queue.extend(refs)
    return names


def _strip_local_artifacts(build_dir: Path, local_names: set[str]) -> bool:
    """Strip workspace-member build dirs (Cargo 1.100 build/<pkg>/) and legacy .fingerprint/<pkg>-*.
    Returns True only if verified clean (fail closed)."""
    if not local_names:
        return False

    # Cargo 1.100 layout: <profile>/build/<pkg>/<hash>/{fingerprint,out}
    for entry in list(build_dir.iterdir()):
        if not entry.is_dir():
            continue
        if entry.name in local_names or entry.name.replace("-", "_") in local_names:
            shutil.rmtree(entry, ignore_errors=True)

    # Legacy Cargo layout: <profile>/.fingerprint/<pkg>-<hash>
    fp_dir = build_dir.parent / ".fingerprint"
    if fp_dir.is_dir():
        for entry in list(fp_dir.iterdir()):
            crate_prefix = entry.name.rsplit("-", 1)[0]
            if crate_prefix in local_names or crate_prefix.replace("-", "_") in local_names:
                shutil.rmtree(entry, ignore_errors=True)

    # Fail closed: verify zero local crate directories remain
    for entry in build_dir.iterdir():
        if entry.is_dir() and (entry.name in local_names or entry.name.replace("-", "_") in local_names):
            return False
    return True


def _candidate_sources(main: Path, repo: Path, workspace_rel: str, subdir: Path) -> list[Path]:
    """Return candidate worktree target dirs ordered by most recently modified build dir."""
    roots: list[Path] = [main]
    listed = subprocess.run(
        ["git", "-C", str(main), "worktree", "list", "--porcelain"],
        capture_output=True,
        text=True,
        check=False,
    )
    if listed.returncode == 0:
        for line in listed.stdout.splitlines():
            if line.startswith("worktree "):
                wt = Path(line.removeprefix("worktree ")).resolve()
                if wt != repo and wt not in roots and wt.is_dir():
                    roots.append(wt)
    candidates: list[tuple[float, Path]] = []
    for root in roots:
        target = root / workspace_rel / "target"
        src_build = target / subdir
        if src_build.is_dir():
            try:
                mtime = src_build.stat().st_mtime
            except OSError:
                continue
            candidates.append((mtime, target))
    candidates.sort(key=lambda item: item[0], reverse=True)
    return [target for _, target in candidates]


def _seed_subdir(main: Path, repo: Path, workspace_rel: str, subdir: Path, local_names: set[str]) -> None:
    dst_target = repo / workspace_rel / "target"
    dst_build = dst_target / subdir
    if dst_build.is_dir():
        return

    for src_target in _candidate_sources(main, repo, workspace_rel, subdir):
        src_build = src_target / subdir
        # Acquire a non-blocking shared lock on Cargo's profile lockfile so we never clone mid-compile.
        lock_file = src_build.parent / ".cargo-build-lock"
        if not lock_file.exists():
            lock_file = src_build.parent / ".cargo-lock"
        with try_file_lock(lock_file, shared=True) as locked:
            if not locked:
                continue
            dst_build.parent.mkdir(parents=True, exist_ok=True)
            tmp = dst_build.with_name(f".build.seed.{os.getpid()}")
            try:
                cloned = subprocess.run(
                    ["/bin/cp", "-c", "-R", str(src_build), str(tmp)],
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                    check=False,
                )
                if cloned.returncode != 0:
                    continue
                if not _strip_local_artifacts(tmp, local_names):
                    continue
                try:
                    os.replace(tmp, dst_build)
                    return
                except OSError:
                    # Another process in this worktree seeded first.
                    return
            finally:
                if tmp.exists():
                    shutil.rmtree(tmp, ignore_errors=True)


def seed_target(workspace_rel: str, triple: str | None = None) -> None:
    """Seed a fresh linked worktree's Cargo debug/build dir via APFS CoW clone (~1.8s),
    stripping all local workspace/path-dep crate build dirs so only this worktree's code compiles.
    Fails closed (cleans up and lets Cargo build cold) if stripping cannot be verified."""
    if sys.platform != "darwin" or os.environ.get("GITHUB_ACTIONS"):
        return
    repo = Path(__file__).resolve().parents[1].resolve()
    main = shared_root(repo)
    if repo == main:
        return

    local_names = _local_package_names(repo / workspace_rel)
    if not local_names:
        return

    # Always seed host debug/build (used for proc-macros and build scripts even on cross targets).
    _seed_subdir(main, repo, workspace_rel, Path("debug/build"), local_names)
    if triple:
        _seed_subdir(main, repo, workspace_rel, Path(triple) / "debug/build", local_names)


def own_stack(stack: str, action: str) -> None:
    """Guard shared fixed-port local Docker stacks (e.g. kodosi-local backend on :5180)
    so a second worktree cannot silently overwrite or stop another worktree's running stack."""
    repo = Path(__file__).resolve().parents[1].resolve()
    tools = shared_root(repo) / ".tools"
    owner_file = tools / f"stack.{stack}.owner"
    lock_file = tools / f"stack.{stack}.lock"

    def stack_running() -> bool:
        if stack == "backend":
            ps = subprocess.run(
                ["docker", "compose", "-p", "kodosi-local", "ps", "-q"],
                capture_output=True,
                text=True,
                check=False,
            )
            return bool(ps.stdout.strip())
        return False

    with file_lock(lock_file):
        current = owner_file.read_text(encoding="utf-8").strip() if owner_file.is_file() else ""
        owner_alive = bool(current) and Path(current).is_dir()
        if action == "claim":
            if owner_alive and current != str(repo) and stack_running():
                raise SystemExit(
                    f"[!] Local {stack} stack is already running and owned by {current}.\n"
                    f"    Stop it there first (just backend-docker-stop) or use a separate port."
                )
            owner_file.parent.mkdir(parents=True, exist_ok=True)
            owner_file.write_text(f"{repo}\n", encoding="utf-8")
        elif action == "release":
            if owner_alive and current != str(repo) and stack_running():
                raise SystemExit(
                    f"[!] Refusing to stop local {stack} stack owned by {current}."
                )
            owner_file.unlink(missing_ok=True)


def main() -> None:
    if sys.argv[1:] == ["root"]:
        print(shared_root(Path(__file__).resolve().parents[1]).as_posix())
        return
    if len(sys.argv) in (3, 4) and sys.argv[1] == "seed-target":
        seed_target(sys.argv[2], sys.argv[3] if len(sys.argv) == 4 else None)
        return
    if len(sys.argv) == 4 and sys.argv[1] == "own":
        own_stack(sys.argv[2], sys.argv[3])
        return
    if len(sys.argv) > 2 and sys.argv[1] == "turn":
        args = sys.argv[2:]
        lane = "turn"
        if len(args) >= 3 and args[0] == "--lane":
            lane = args[1]
            args = args[2:]
        sys.exit(take_turn(args, lane=lane))
    if len(sys.argv) < 4 or sys.argv[1] != "lock":
        raise SystemExit(
            "usage: worktree.py root | seed-target <workspace> [triple] | own <stack> <claim|release> "
            "| turn [--lane <name>] <command> ... | lock <lock-file> <command> ..."
        )
    with file_lock(Path(sys.argv[2])):
        sys.exit(_run_forwarded(sys.argv[3:]))


if __name__ == "__main__":
    main()
