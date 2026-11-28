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
                total += entry.stat().st_size
            except OSError:
                pass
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

    agent_browser = main_root / ".tools/agent-browser"
    current_commit = pinned_agent_browser_commit(main_root)
    if agent_browser.is_dir():
        for entry in sorted(agent_browser.iterdir()):
            if not entry.is_dir() or entry.name.startswith("."):
                continue
            if current_commit and entry.name != current_commit:
                reclaimed += prune_path(entry, "old agent-browser commit", arguments.dry_run)
            elif (entry / "target").is_dir():
                reclaimed += prune_path(entry / "target", "agent-browser Cargo intermediates", arguments.dry_run)

    legacy_runtime_lib = ROOT / "runtime/target/runtime-library"
    if legacy_runtime_lib.is_dir():
        for cargo in sorted(legacy_runtime_lib.glob("*/*/cargo")):
            if cargo.is_dir():
                reclaimed += prune_path(cargo, "legacy isolated runtime Cargo target dir", arguments.dry_run)

    verb = "Reclaimable" if arguments.dry_run else "Reclaimed"
    print(f"{verb}: {format_size(reclaimed)}")


if __name__ == "__main__":
    main()
