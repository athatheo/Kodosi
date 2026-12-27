#!/usr/bin/env python3
"""Remove orphaned Xcode DerivedData for deleted Kodosi worktrees and stale local build caches."""

from __future__ import annotations

import argparse
import os
import plistlib
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

from worktree import pins, shared_root, try_file_lock

ROOT = Path(__file__).resolve().parents[2]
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
    listed = subprocess.check_output(["git", "-C", str(root), "worktree", "list", "--porcelain", "-z"])
    paths = (Path(os.fsdecode(field.removeprefix(b"worktree ")))
             for field in listed.split(b"\0") if field.startswith(b"worktree "))
    return [path.resolve() for path in paths if path.is_dir()]


def tracked_files(root: Path, name: str) -> list[Path]:
    listed = subprocess.check_output(["git", "-C", str(root), "ls-files", "-z", "--", f":(glob)**/{name}"])
    return [root / os.fsdecode(field) for field in listed.split(b"\0") if field]


def checkout_pins(root: Path, name: str) -> dict[str, str]:
    """Nothing when the checkout does not say clearly what it pins."""
    files = [path for path in tracked_files(root, name) if path.is_file()]
    return pins(files[0]) if len(files) == 1 else {}


def pinned_tools(root: Path, name: str) -> set[str]:
    return {
        f"{key.removesuffix('_VERSION').lower().replace('_', '-')}-{version}"
        for key, version in checkout_pins(root, name).items()
        if key.endswith("_VERSION")
    }


def prune_others(folder: Path, kept: set[str], reason: str, dry_run: bool) -> int:
    if not folder.is_dir():
        return 0
    return sum(
        prune_path(entry, reason, dry_run)
        for entry in sorted(folder.iterdir())
        if entry.is_dir() and not entry.name.startswith(".") and ".stage." not in entry.name and entry.name not in kept
    )


def prune_pinned(folder: Path, pins: dict[Path, set[str]], filename: str, reason: str, dry_run: bool) -> int:
    missing = [str(root) for root, values in pins.items() if not values]
    if missing:
        print(f"Keeping {folder}: unresolved {filename} in {', '.join(missing)}")
        return 0
    return prune_others(folder, set().union(*pins.values()), reason, dry_run) if pins else 0


def prune_incremental(checkout: Path, cutoff: float, dry_run: bool) -> int:
    reclaimed = 0
    for cargo_lock in tracked_files(checkout, "Cargo.lock"):
        target = cargo_lock.with_name("target")
        if not cargo_lock.is_file() or not cargo_lock.with_name("Cargo.toml").is_file() or not target.is_dir() or target.resolve() != target:
            continue
        for inc in target.glob("**/incremental"):
            if not inc.is_dir() or inc.stat().st_mtime >= cutoff or inc.resolve() != inc:
                continue
            lock = inc.parent / ".cargo-build-lock"
            if not lock.is_file():
                lock = inc.parent / ".cargo-lock"
            if not lock.is_file():
                continue
            with try_file_lock(lock) as acquired:
                if not acquired or not inc.is_dir() or inc.stat().st_mtime >= cutoff:
                    continue
                if not any(p.lstat().st_mtime >= cutoff for p in inc.rglob("*")):
                    reclaimed += prune_path(inc, "stale Cargo incremental cache (>7d)", dry_run)
    return reclaimed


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
    print(f"{action} {path} ({format_size(size)}, {reason})")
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
    pinning = checkouts(main_root)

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
                    print(f"Keeping {shared_dir} ({format_size(directory_bytes(shared_dir))}). Use --include-xcode-caches to clear it.")

    commits = {root: checkout_pins(root, "AgentBrowser.lock").get("commit") for root in pinning}
    reclaimed += prune_pinned(
        main_root / ".tools/agent-browser", {root: {commit} if commit else set() for root, commit in commits.items()},
        "AgentBrowser.lock", "old agent-browser commit", arguments.dry_run,
    )
    bun_versions = {
        (checkout / ".bun-version").read_text(encoding="utf-8").strip()
        for checkout in pinning
        if (checkout / ".bun-version").is_file()
    }
    if bun_versions:
        reclaimed += prune_others(main_root / ".tools/bun", bun_versions, "old Bun version", arguments.dry_run)
    apple_tools = set().union(*(pinned_tools(root, "Tools.env") for root in pinning))
    if apple_tools:
        reclaimed += prune_others(
            main_root / "clients/apple/.tools", apple_tools | {"downloads"}, "old Apple tool version", arguments.dry_run
        )
    reclaimed += prune_pinned(
        main_root / ".tools/rust", {root: pinned_tools(root, "rust-tools.env") for root in pinning},
        "rust-tools.env", "old Cargo tool version", arguments.dry_run,
    )
    downloads = main_root / "clients/apple/.tools/downloads"
    pinned_downloads = {
        value.rpartition("/")[2]
        for root in pinning
        for key, value in checkout_pins(root, "Tools.env").items()
        if key.endswith("_URL")
    }
    if pinned_downloads and downloads.is_dir():
        for entry in sorted(downloads.iterdir()):
            if entry.is_file() and not LEFTOVER.search(entry.name) and entry.name not in pinned_downloads:
                reclaimed += prune_path(entry, "download of an old Apple tool", arguments.dry_run)
    tools = main_root / ".tools"
    for folder in (tools / "agent-browser", *sorted((tools / "views").glob("*")), downloads.parent, downloads):
        reclaimed += prune_leftovers(folder, arguments.dry_run)

    stale_inc = time.time() - 7 * 24 * 60 * 60
    for checkout in pinning:
        reclaimed += prune_incremental(checkout, stale_inc, arguments.dry_run)

    verb = "Reclaimable" if arguments.dry_run else "Reclaimed"
    print(f"{verb}: {format_size(reclaimed)}")


if __name__ == "__main__":
    main()
