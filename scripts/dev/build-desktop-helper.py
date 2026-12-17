#!/usr/bin/env python3
"""Build the private desktop worker from pinned Cua Driver sources, never an installed CLI."""
from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from worktree import clone_or_copy, file_lock

ROOT = Path(__file__).resolve().parents[2]
PIN = ROOT / "third_party/CuaDriver.lock"
PATCH = ROOT / "third_party/CuaDriver.dispatch.patch"
WORKER = ROOT / "libs/desktop/worker"
PINS = dict(line.split("=", 1) for line in PIN.read_text(encoding="utf-8").splitlines())
SOURCE = WORKER / ".tools" / ("cua-" + PINS["commit"][:12])
DRIVER = SOURCE / "libs/cua-driver/rust"
STAGED = WORKER / ".tools" / ("sdk-" + PINS["staged_sha256"][:12])
REPOSITORY = "https://github.com/trycua/cua.git"


def git(folder: Path, *args: str) -> str:
    return subprocess.run(
        ["git", *args], cwd=folder, check=True, text=True, stdout=subprocess.PIPE
    ).stdout.strip()


def digest(tree: Path) -> str:
    result = hashlib.sha256()
    files = (path for path in tree.rglob("*") if path.is_symlink() or not path.is_dir())
    for name in sorted(path.relative_to(tree).as_posix() for path in files):
        path = tree / name
        if not path.is_file() or path.is_symlink():
            raise SystemExit(f"Unexpected SDK file: {name}")
        result.update(name.encode("utf-8") + b"\0")
        result.update(hashlib.sha256(path.read_bytes()).digest())
    return result.hexdigest()


def prepare() -> None:
    commit = PINS["commit"]
    if not re.fullmatch("[0-9a-f]{40}", commit):
        raise SystemExit("CuaDriver.lock requires an exact source commit")
    if not re.fullmatch("[0-9a-f]{64}", PINS["staged_sha256"]):
        raise SystemExit("CuaDriver.lock requires a patched SDK digest")
    # Cargo must build the verified copy even when an older SDK remains cached.
    manifest = (WORKER / "Cargo.toml").read_text(encoding="utf-8")
    roots = set(re.findall(r'path\s*=\s*"\.tools/([^/]+)/', manifest))
    if roots != {STAGED.name}:
        raise SystemExit(f"Use .tools/{STAGED.name} for the pinned Cua crates in {WORKER / 'Cargo.toml'}")
    if SOURCE.is_symlink() or STAGED.is_symlink():
        raise SystemExit("Cua source and SDK folders cannot be symbolic links")
    if not SOURCE.exists():
        with tempfile.TemporaryDirectory(prefix="fetch-", dir=SOURCE.parent) as temp:
            tree = Path(temp) / "source"
            tree.mkdir()
            git(tree, "init", "--quiet")
            git(tree, "config", "core.autocrlf", "false")
            git(tree, "config", "core.eol", "lf")
            git(tree, "remote", "add", "origin", REPOSITORY)
            git(tree, "sparse-checkout", "set", "--cone", "libs/cua-driver")
            git(tree, "fetch", "--quiet", "--depth=1", "--no-tags", "--filter=blob:none", "origin", commit)
            git(tree, "checkout", "--quiet", "--detach", commit)
            tree.rename(SOURCE)
    if git(SOURCE, "rev-parse", "HEAD") != commit or git(SOURCE, "status", "--porcelain", "--untracked-files=all"):
        raise SystemExit(f"Expected an unmodified Cua source checkout at {SOURCE} ({commit})")
    if hashlib.sha256((DRIVER / "Cargo.lock").read_bytes()).hexdigest() != PINS["cargo_lock_sha256"]:
        raise SystemExit("Cua Driver's dependency lock does not match the pin")
    manifest = (DRIVER / "Cargo.toml").read_text(encoding="utf-8")
    if f'version = "{PINS["version"]}"' not in manifest:
        raise SystemExit("Cua Driver's version does not match the pin")
    if hashlib.sha256(PATCH.read_bytes()).hexdigest() != PINS["dispatch_sha256"]:
        raise SystemExit("Unexpected desktop dispatch patch")
    if not STAGED.exists():
        with tempfile.TemporaryDirectory(prefix="stage-", dir=SOURCE.parent) as temp:
            staged = Path(temp) / "sdk"
            shutil.copytree(DRIVER, staged)
            git(ROOT, "-c", "core.autocrlf=false", "-c", "core.eol=lf", "apply",
                "--unidiff-zero", f"--directory={staged.relative_to(ROOT).as_posix()}", str(PATCH))
            actual = digest(staged)
            if actual != PINS["staged_sha256"]:
                raise SystemExit(f"Unexpected patched SDK digest: {actual}")
            staged.rename(STAGED)
    elif digest(STAGED) != PINS["staged_sha256"]:
        raise SystemExit(f"Expected the reviewed Cua SDK in {STAGED}")


def notices(folder: Path, target: str) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    for source in (SOURCE / "LICENSE.md", DRIVER / "THIRD_PARTY_NOTICES.md", PIN, PATCH):
        clone_or_copy(source, folder / source.name)
    subprocess.run(
        [sys.executable, str(ROOT / "scripts/release/generate-rust-license-inventory.py"),
         "--manifest", str(WORKER / "Cargo.toml"), "--target", target,
         "--root", "kodosi-desktop", "--output-dir", str(folder / "rust"),
         "--overrides", str(ROOT / "scripts/licenses/desktop-license-overrides.json")],
        cwd=ROOT, check=True, stdout=subprocess.DEVNULL,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", action="store_true", help="prepare the pinned source for native Cargo checks")
    parser.add_argument("--target", default="aarch64-apple-darwin")
    parser.add_argument("--output-dir", type=Path)
    parser.add_argument("--notices", type=Path)
    parser.add_argument("--debug", action="store_true")
    args = parser.parse_args()
    if not args.prepare and not args.output_dir:
        parser.error("--output-dir is required for a build")
    with file_lock(WORKER / ".tools/.lock"):
        prepare()
    if args.prepare:
        return
    command = ["cargo", "build", "--locked", "--quiet", "--manifest-path", str(WORKER / "Cargo.toml"),
               "--target-dir", str(WORKER / "target"), "--target", args.target]
    if not args.debug:
        command.append("--release")
    env = os.environ.copy()
    if args.target.endswith("-apple-darwin"):
        for name in ("SDKROOT", "DEVELOPER_DIR", "TOOLCHAINS", "CC", "CXX", "LD", "AR", "CFLAGS",
                     "CXXFLAGS", "LDFLAGS", "CPATH", "IPHONEOS_DEPLOYMENT_TARGET"):
            env.pop(name, None)
        env["PATH"] = os.pathsep.join(part for part in env["PATH"].split(os.pathsep) if "/Contents/Developer/" not in part)
    subprocess.run(command, check=True, cwd=ROOT, env=env)
    name = "kodosi-desktop.exe" if args.target.endswith("-windows-msvc") else "kodosi-desktop"
    built = WORKER / "target" / args.target / ("debug" if args.debug else "release") / name
    destination = args.output_dir.resolve() / name
    clone_or_copy(built, destination)
    if not args.target.endswith("-apple-darwin"):
        destination.with_suffix(".sha256").write_text(
            hashlib.sha256(destination.read_bytes()).hexdigest() + "\n", encoding="ascii"
        )
    if args.notices:
        notices(args.notices, args.target)
    print(destination)


if __name__ == "__main__":
    main()
