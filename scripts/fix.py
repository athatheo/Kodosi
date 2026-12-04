#!/usr/bin/env python3
"""Auto-fix formatting, protocol contracts, and Apple string catalogs for files changed on this branch."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def git(*arguments: str) -> str:
    result = subprocess.run(
        ["git", *arguments], cwd=ROOT, check=False, capture_output=True, encoding="utf-8", errors="replace"
    )
    if result.returncode != 0:
        raise SystemExit(f"git {' '.join(arguments)} failed: {result.stderr.strip()}")
    return result.stdout.strip()


def base() -> str:
    for main in ("origin/main", "main"):
        found = subprocess.run(
            ["git", "merge-base", "HEAD", main], cwd=ROOT, check=False, capture_output=True, encoding="utf-8"
        )
        if found.returncode == 0:
            return found.stdout.strip()
    raise SystemExit("Cannot find merge-base against origin/main or main.")


def changed_files() -> list[str]:
    diff = git("diff", "--name-only", "--no-renames", base()).splitlines()
    untracked = git("ls-files", "--others", "--exclude-standard").splitlines()
    return sorted({*diff, *untracked})


def run(label: str, command: list[str], cwd: Path = ROOT) -> bool:
    result = subprocess.run(command, cwd=cwd, capture_output=True, text=True, check=False)
    if result.returncode == 0:
        print(f"FIX  {label}")
        return True
    print(f"FAIL {label}", file=sys.stderr)
    out = (result.stdout + "\n" + result.stderr).strip()
    if out:
        print("\n".join(out.splitlines()[-20:]), file=sys.stderr)
    return False


def main() -> int:
    names = changed_files()
    if not names:
        print("No changed files to fix.")
        return 0

    ok = True
    rust_workspaces = [
        ("runtime/", "runtime/Cargo.toml"),
        ("documents/app/", "documents/app/Cargo.toml"),
        ("documents/", "documents/Cargo.toml"),
        ("notes/", "notes/Cargo.toml"),
        ("browser/crate/", "browser/crate/Cargo.toml"),
        ("stream/", "stream/Cargo.toml"),
        ("screen/", "screen/Cargo.toml"),
    ]
    for prefix, manifest in rust_workspaces:
        if any(n.startswith(prefix) and n.endswith(".rs") for n in names):
            ok &= run(f"cargo fmt ({manifest})", ["cargo", "fmt", "--manifest-path", manifest, "--all"])

    for views_dir in ("documents/views", "notes/views", "sign-in"):
        if any(n.startswith(f"{views_dir}/") and n.endswith((".ts", ".tsx", ".js", ".css", ".json")) for n in names):
            bun = subprocess.run([sys.executable, "scripts/bun.py"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
            ok &= run(f"bun format ({views_dir})", [bun, "run", "format"], cwd=ROOT / views_dir)

    if any(n.startswith("runtime/src/protocol") and n.endswith(".rs") for n in names):
        ok &= run("protocol-gen", ["just", "protocol-gen"])

    if any(n.startswith(("clients/macos/", "clients/apple/")) and n.endswith(".swift") for n in names):
        ok &= run("mac swiftformat", ["just", "--justfile", "clients/macos/justfile", "format"])

    if any(n.startswith("clients/ios/") and n.endswith(".swift") for n in names):
        ok &= run("ios swiftformat", ["just", "--justfile", "clients/ios/justfile", "format"])

    if any(n.startswith("clients/android/") and n.endswith((".kt", ".kts")) for n in names):
        ok &= run("android ktlintFormat", ["just", "android-format"])

    if any(n.startswith(("clients/macos/", "clients/ios/", "clients/apple/")) and n.endswith(".swift") for n in names):
        sync = subprocess.run(
            [sys.executable, "clients/apple/scripts/sync-string-catalogs.py"],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        if sync.returncode == 0:
            print("FIX  apple-strings-sync")

    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
