#!/usr/bin/env python3
"""Remove orphaned Xcode DerivedData for deleted Kodosi worktrees and stale local build caches."""

from __future__ import annotations

import argparse
import plistlib
import shutil
import sys
from pathlib import Path

from worktree import shared_root

ROOT = Path(__file__).resolve().parents[1]


def directory_bytes(path: Path) -> int:
    total = 0
    for entry in path.rglob("*"):
        if entry.is_file() and not entry.is_symlink():
            try:
                status = entry.stat()
            except OSError:
                continue
            # Xcode's compilation cache keeps sparse files, so count the blocks that a file holds.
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


def pinned_agent_browser_commit(root: Path) -> str | None:
    lock = root / "AgentBrowser.lock"
    if not lock.is_file():
        return None
    for line in lock.read_text(encoding="utf-8").splitlines():
        key, _, value = line.partition("=")
        if key.strip() == "commit":
            return value.strip()
    return None


def pinned_apple_tools(root: Path) -> set[str]:
    pins = root / "clients/apple/Tools.env"
    if not pins.is_file():
        return set()
    tools = set()
    for line in pins.read_text(encoding="utf-8").splitlines():
        key, _, value = line.partition("=")
        if key.endswith("_VERSION"):
            tools.add(f"{key.removesuffix('_VERSION').lower()}-{value.strip()}")
    return tools


def prune_others(folder: Path, kept: set[str], reason: str, dry_run: bool) -> int:
    if not folder.is_dir():
        return 0
    return sum(
        prune_path(entry, reason, dry_run)
        for entry in sorted(folder.iterdir())
        if entry.is_dir() and not entry.name.startswith(".") and entry.name not in kept
    )


def prune_path(path: Path, reason: str, dry_run: bool) -> int:
    size = directory_bytes(path)
    action = "Would remove" if dry_run else "Removing"
    print(f"{action} {path} ({format_size(size)}) — {reason}")
    if not dry_run:
        shutil.rmtree(path, ignore_errors=True)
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
                if isinstance(workspace, str) and not Path(workspace).exists():
                    reclaimed += prune_path(entry, f"workspace gone ({workspace})", arguments.dry_run)
            for shared_name in ("ModuleCache.noindex", "CompilationCache.noindex"):
                shared_dir = derived_data / shared_name
                if not shared_dir.is_dir():
                    continue
                if arguments.include_xcode_caches:
                    reclaimed += prune_path(shared_dir, "shared Xcode compiler cache", arguments.dry_run)
                else:
                    print(f"Keeping {shared_dir} ({format_size(directory_bytes(shared_dir))}) — pass --include-xcode-caches to clear")

    current_commit = pinned_agent_browser_commit(main_root)
    if current_commit:
        reclaimed += prune_others(main_root / ".tools/agent-browser", {current_commit}, "old agent-browser commit", arguments.dry_run)
    bun_version = (main_root / ".bun-version").read_text(encoding="utf-8").strip()
    reclaimed += prune_others(main_root / ".tools/bun", {bun_version}, "old Bun version", arguments.dry_run)
    apple_tools = pinned_apple_tools(main_root)
    if apple_tools:
        reclaimed += prune_others(
            main_root / "clients/apple/.tools", apple_tools | {"downloads"}, "old Apple tool version", arguments.dry_run
        )

    verb = "Reclaimable" if arguments.dry_run else "Reclaimed"
    print(f"{verb}: {format_size(reclaimed)}")


if __name__ == "__main__":
    main()
