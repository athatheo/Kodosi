#!/usr/bin/env python3
"""Build the pinned agent-browser commit from AgentBrowser.lock using the pinned Rust toolchain
and its own Cargo.lock, then copy it to <output-dir>. With --notices <dir>, also write its license
and Rust crate licenses to <dir>. Prints the output binary path."""

from __future__ import annotations

import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from rust_programs import place, program, write_licenses
from worktree import file_lock, git, pins, shared_root

ROOT = Path(__file__).resolve().parents[2]
PIN = ROOT / "third_party/AgentBrowser.lock"
REPOSITORY = "https://github.com/vercel-labs/agent-browser.git"
WORK = shared_root(ROOT) / ".tools/agent-browser"
CALLER_SETTINGS = ("CFLAGS", "CXXFLAGS", "MACOSX_DEPLOYMENT_TARGET")


def source(commit: str) -> Path:
    folder = WORK / commit
    if not (folder / "cli/Cargo.toml").is_file():
        WORK.mkdir(parents=True, exist_ok=True)
        fetched = Path(tempfile.mkdtemp(prefix=".fetch-", dir=WORK))
        try:
            git(fetched, "init", "--quiet")
            git(fetched, "fetch", "--quiet", "--depth", "1", REPOSITORY, commit)
            git(fetched, "-c", "advice.detachedHead=false", "checkout", "--quiet", "FETCH_HEAD")
            os.replace(fetched, folder)
        finally:
            shutil.rmtree(fetched, ignore_errors=True)
    if git(folder, "rev-parse", "HEAD") != commit or git(folder, "status", "--porcelain", "--untracked-files=no"):
        raise SystemExit(f"{folder} is not commit {commit}. Delete it and build again.")
    return folder


def build(folder: Path, target: str) -> Path:
    flags = f"--remap-path-prefix={Path.home()}=~"
    name = program("agent-browser", target)
    rust = subprocess.run(["rustc", "--version", "--verbose"], cwd=ROOT, check=True, capture_output=True, text=True).stdout
    made_with = "\n".join([rust, flags, *(os.environ.get(name, "") for name in CALLER_SETTINGS)])
    built = folder / "bin" / target / hashlib.sha256(made_with.encode()).hexdigest()[:16] / name
    if not built.is_file():
        environment = {
            **os.environ,
            "CARGO_ENCODED_RUSTFLAGS": flags,
            "CARGO_INCREMENTAL": "0",
            "SOURCE_DATE_EPOCH": git(folder, "log", "-1", "--format=%ct"),
        }
        cargo_target = folder / "target"
        subprocess.run(
            ["cargo", "build", "--release", "--locked", "--quiet",
             "--manifest-path", str(folder / "cli/Cargo.toml"),
             "--target", target, "--target-dir", str(cargo_target)],
            cwd=ROOT, env=environment, check=True, stdout=sys.stderr)
        place(cargo_target / target / "release" / name, built)
        shutil.rmtree(cargo_target, ignore_errors=True)
    if str(Path.home()).encode() in built.read_bytes():
        raise SystemExit(f"{built} names the home folder of the build")
    return built


def notices(folder: Path, target: str, output: Path) -> None:
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    shutil.copyfile(folder / "LICENSE", output / "LICENSE")
    shutil.copyfile(PIN, output / PIN.name)
    write_licenses(folder / "cli/Cargo.toml", "agent-browser", target, "agent-browser", output / "rust")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, help="Rust target, such as aarch64-apple-darwin")
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--notices", type=Path)
    arguments = parser.parse_args()
    with file_lock(WORK / ".lock"):
        folder = source(pins(PIN)["commit"])
        built = build(folder, arguments.target)
    destination = arguments.output_dir / built.name
    place(built, destination)
    if arguments.notices:
        notices(folder, arguments.target, arguments.notices)
    print(destination)


if __name__ == "__main__":
    main()
