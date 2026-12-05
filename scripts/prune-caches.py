#!/usr/bin/env python3
"""Remove orphaned Xcode DerivedData for deleted Kodosi worktrees and stale local build caches."""

from __future__ import annotations

import argparse
import plistlib
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

from worktree import shared_root

ROOT = Path(__file__).resolve().parents[1]
LEFTOVER = re.compile(r"\.stage[.-]|^\.fetch-|\.tmp\.\d+$")
LEFTOVER_AGE = 24 * 60 * 60


def directory_bytes(path: Path) -> int:
    total = 0
    for entry in path.rglob("*"):
        if entry.is_file() and not entry.is_symlink():
            try:
                status = entry.stat()
            except OSError:
                continue
            blocks = getattr(status, "st_blocks", None)
            total += status.st_size if blocks is None else blocks * 512
    return total


def format_size(size: int) -> str:
    value = float(size)
    for unit in ("B", "KB", "MB", "GB"):
        if value < 1024.0 or unit == "GB":
            return f"{value:.1f} {unit}"
        value /= 1024.0
    return f"{size} B"


def checkouts(root: Path) -> list[Path]:
    listed = subprocess.run(
        ["git", "-C", str(root), "worktree", "list", "--porcelain"], check=False, capture_output=True, text=True
    ).stdout
    paths = [Path(line.removeprefix("worktree ")) for line in listed.splitlines() if line.startswith("worktree ")]
    return [path for path in paths if path.is_dir()] or [root]


def pinned_runtime_prebuilt(root: Path) -> str | None:
    lock = root / "Runtime.lock"
    if not lock.is_file():
        return None
    for line in lock.read_text(encoding="utf-8").splitlines():
        key, _, value = line.partition("=")
        if key.strip() == "runtime_inputs_sha256":
            return value.strip()[:12] or None
    return None


def pinned_agent_browser_commit(root: Path) -> str | None:
    lock = root / "AgentBrowser.lock"
    if not lock.is_file():
        return None
    for line in lock.read_text(encoding="utf-8").splitlines():
        key, _, value = line.partition("=")
        if key.strip() == "commit":
            return value.strip()
    return None


def apple_pins(root: Path) -> dict[str, str]:
    pins = root / "clients/apple/Tools.env"
    if not pins.is_file():
        return {}
    return dict(line.partition("=")[::2] for line in pins.read_text(encoding="utf-8").splitlines() if "=" in line)


def pinned_apple_tools(root: Path) -> set[str]:
    return {
        f"{key.removesuffix('_VERSION').lower()}-{value.strip()}"
        for key, value in apple_pins(root).items()
        if key.endswith("_VERSION")
    }


def pinned_apple_downloads(root: Path) -> set[str]:
    return {value.strip().rpartition("/")[2] for key, value in apple_pins(root).items() if key.endswith("_URL")}


def pinned_cargo_tools(root: Path) -> set[str]:
    tools = set()
    env = root / "scripts/rust-tools.env"
    if env.is_file():
        for line in env.read_text(encoding="utf-8").splitlines():
            key, sep, value = line.partition("=")
            if sep and key.endswith("_VERSION"):
                tools.add(f"{key.removesuffix('_VERSION').lower().replace('_', '-')}-{value.strip()}")
    return tools


def prune_others(folder: Path, kept: set[str], reason: str, dry_run: bool) -> int:
    if not folder.is_dir():
        return 0
    return sum(
        prune_path(entry, reason, dry_run)
        for entry in sorted(folder.iterdir())
        if entry.is_dir() and not entry.name.startswith(".") and ".stage." not in entry.name and entry.name not in kept
    )


def prune_leftovers(folder: Path, dry_run: bool) -> int:
    if not folder.is_dir():
        return 0
    old = time.time() - LEFTOVER_AGE
    return sum(
        prune_path(entry, "left by an interrupted install", dry_run)
        for entry in sorted(folder.iterdir())
        if LEFTOVER.search(entry.name) and entry.lstat().st_mtime < old
    )


def prune_path(path: Path, reason: str, dry_run: bool) -> int:
    size = directory_bytes(path) if path.is_dir() else path.lstat().st_size
    action = "Would remove" if dry_run else "Removing"
    print(f"{action} {path} ({format_size(size)}) — {reason}")
    if dry_run:
        return size
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path, ignore_errors=True)
    else:
        path.unlink(missing_ok=True)
    return size


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="report reclaimable space without deleting anything")
    parser.add_argument(
        "--include-xcode-caches",
        action="store_true",
        help="also clear Xcode ModuleCache.noindex and CompilationCache.noindex (quit Xcode first)",
    )
    arguments = parser.parse_args()

    reclaimed = 0
    main_root = shared_root(ROOT)

    if sys.platform == "darwin":
        derived_data = Path.home() / "Library/Developer/Xcode/DerivedData"
        if derived_data.is_dir():
            for entry in sorted(derived_data.iterdir()):
                if not entry.is_dir() or not entry.name.startswith(("KodosiDesktop-", "KodosiMobile-")):
                    continue
                plist = entry / "info.plist"
                if not plist.is_file():
                    continue
                try:
                    workspace = plistlib.loads(plist.read_bytes()).get("WorkspacePath")
                except (OSError, plistlib.InvalidFileException):
                    continue
                if isinstance(workspace, str) and not Path(workspace).parent.exists():
                    reclaimed += prune_path(entry, f"workspace gone ({workspace})", arguments.dry_run)
            for shared_name in ("ModuleCache.noindex", "CompilationCache.noindex"):
                shared_dir = derived_data / shared_name
                if not shared_dir.is_dir():
                    continue
                if arguments.include_xcode_caches:
                    reclaimed += prune_path(shared_dir, "shared Xcode compiler cache", arguments.dry_run)
                else:
                    print(f"Keeping {shared_dir} ({format_size(directory_bytes(shared_dir))}) — pass --include-xcode-caches to clear")

    pinning = checkouts(main_root)
    commits = {commit for commit in map(pinned_agent_browser_commit, pinning) if commit}
    if commits:
        reclaimed += prune_others(main_root / ".tools/agent-browser", commits, "old agent-browser commit", arguments.dry_run)
    runtime_hashes = {h for h in map(pinned_runtime_prebuilt, pinning) if h}
    if runtime_hashes:
        reclaimed += prune_others(main_root / ".tools/runtime-prebuilt", runtime_hashes, "old prebuilt runtime", arguments.dry_run)
    bun_versions = {
        (checkout / ".bun-version").read_text(encoding="utf-8").strip()
        for checkout in pinning
        if (checkout / ".bun-version").is_file()
    }
    if bun_versions:
        reclaimed += prune_others(main_root / ".tools/bun", bun_versions, "old Bun version", arguments.dry_run)
    apple_tools = set().union(*map(pinned_apple_tools, pinning))
    if apple_tools:
        reclaimed += prune_others(
            main_root / "clients/apple/.tools", apple_tools | {"downloads"}, "old Apple tool version", arguments.dry_run
        )
    cargo_tools = set().union(*map(pinned_cargo_tools, pinning))
    if cargo_tools:
        reclaimed += prune_others(main_root / ".tools/rust", cargo_tools, "old Cargo tool version", arguments.dry_run)
    downloads = main_root / "clients/apple/.tools/downloads"
    pinned_downloads = set().union(*map(pinned_apple_downloads, pinning))
    if pinned_downloads and downloads.is_dir():
        for entry in sorted(downloads.iterdir()):
            if entry.is_file() and not LEFTOVER.search(entry.name) and entry.name not in pinned_downloads:
                reclaimed += prune_path(entry, "download of an old Apple tool", arguments.dry_run)
    tools = main_root / ".tools"
    for folder in (tools / "agent-browser", tools / "runtime-prebuilt", *sorted((tools / "views").glob("*")), downloads.parent, downloads):
        reclaimed += prune_leftovers(folder, arguments.dry_run)

    stale_inc = time.time() - 7 * 24 * 60 * 60
    for checkout in pinning:
        for ws in ("runtime", "documents", "documents/app", "notes", "browser/crate", "stream", "screen"):
            target = checkout / ws / "target"
            if not target.is_dir():
                continue
            for inc in target.glob("**/incremental"):
                if inc.is_dir() and inc.stat().st_mtime < stale_inc:
                    reclaimed += prune_path(inc, "stale Cargo incremental cache (>7d)", arguments.dry_run)

    verb = "Reclaimable" if arguments.dry_run else "Reclaimed"
    print(f"{verb}: {format_size(reclaimed)}")


if __name__ == "__main__":
    main()
