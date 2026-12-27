#!/usr/bin/env python3
"""Build the private desktop worker using only the pinned Cua Driver sources."""
from __future__ import annotations

import argparse
import hashlib
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

from rust_programs import cargo_environment, place, program, write_licenses
from worktree import clone_or_copy, file_lock, git, pins

ROOT = Path(__file__).resolve().parents[2]
PIN = ROOT / "third_party/CuaDriver.lock"
PATCH = ROOT / "third_party/CuaDriver.dispatch.patch"
WORKER = ROOT / "libs/desktop/worker"
PINS = pins(PIN)
SOURCE = WORKER / ".tools" / ("cua-" + PINS["commit"][:12])
DRIVER = SOURCE / "libs/cua-driver/rust"
STAGED = WORKER / ".tools" / ("sdk-" + PINS["staged_sha256"][:12])
REPOSITORY = "https://github.com/trycua/cua.git"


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
    # Cargo must build the verified copy even when an older SDK remains cached.
    manifest = (WORKER / "Cargo.toml").read_text(encoding="utf-8")
    roots = set(re.findall(r'path\s*=\s*"\.tools/([^/]+)/', manifest))
    if roots != {STAGED.name}:
        raise SystemExit(f"Use .tools/{STAGED.name} for the pinned Cua crates in {WORKER / 'Cargo.toml'}")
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
    write_licenses(WORKER / "Cargo.toml", "kodosi-desktop", target, "desktop", folder / "rust")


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
    subprocess.run(command, check=True, cwd=ROOT, env=cargo_environment(args.target))
    name = program("kodosi-desktop", args.target)
    built = WORKER / "target" / args.target / ("debug" if args.debug else "release") / name
    destination = args.output_dir.resolve() / name
    place(built, destination)
    if not args.target.endswith("-apple-darwin"):
        destination.with_suffix(".sha256").write_text(
            hashlib.sha256(destination.read_bytes()).hexdigest() + "\n", encoding="ascii"
        )
    if args.notices:
        notices(args.notices, args.target)
    print(destination)


if __name__ == "__main__":
    main()
