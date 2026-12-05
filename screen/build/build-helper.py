#!/usr/bin/env python3
"""Builds the Kodosi Screen helper executable into <output-dir> and prints its path.
On macOS the app places it in Contents/Helpers/kodosi-screen; on Linux and Windows the app
places it next to the kodosi program. With --notices <dir>, also writes the licenses of its
Rust crates to <dir>."""

# Xcode runs this with its own Python 3.9.
from __future__ import annotations

import argparse
import filecmp
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKSPACE = ROOT / "screen"
sys.path.insert(0, str(ROOT / "scripts"))
from worktree import clone_or_copy

EXECUTABLE = "kodosi-screen"


def host_target() -> str:
    out = subprocess.run(["rustc", "-vV"], check=True, capture_output=True, text=True).stdout
    for line in out.splitlines():
        if line.startswith("host: "):
            return line.split("host: ", 1)[1].strip()
    return ""


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--target", default="aarch64-apple-darwin")
    parser.add_argument("--notices", type=Path)
    parser.add_argument("--debug", action="store_true", help="a quick build for development")
    arguments = parser.parse_args()
    mac = arguments.target.endswith("-apple-darwin")
    profile = "debug" if arguments.debug else "release"
    use_host_dir = arguments.debug and arguments.target == host_target()
    target_dir = WORKSPACE / "target"
    command = [
        "cargo", "build", "--locked", "--quiet",
        "--manifest-path", str(WORKSPACE / "Cargo.toml"),
        "--target-dir", str(target_dir),
        "--package", "screen-helper",
    ]
    if not use_host_dir:
        command += ["--target", arguments.target]
    if not arguments.debug:
        command.append("--release")
    environment = os.environ.copy()
    for xcode_var in ("SDKROOT", "DEVELOPER_DIR", "TOOLCHAINS", "CC", "CXX", "LD", "AR", "CFLAGS", "CXXFLAGS", "LDFLAGS", "CPATH", "IPHONEOS_DEPLOYMENT_TARGET"):
        environment.pop(xcode_var, None)
    if mac and "PATH" in environment:
        # Xcode prepends its toolchain bin/ ahead of /usr/bin, which fails to find macOS headers once SDKROOT is cleared.
        environment["PATH"] = os.pathsep.join(
            entry for entry in environment["PATH"].split(os.pathsep) if "/Contents/Developer/" not in entry
        )
    environment.setdefault("SCCACHE_ALLOW_INCREMENTAL", "1")
    if mac:
        minimum = (ROOT / "clients/macos/Config/macOSDeploymentTarget").read_text(encoding="utf-8").strip()
        environment["MACOSX_DEPLOYMENT_TARGET"] = minimum
    subprocess.run(command, cwd=ROOT, check=True, env=environment)
    name = EXECUTABLE + (".exe" if arguments.target.endswith("-windows-msvc") else "")
    built = (target_dir / profile / name) if use_host_dir else (target_dir / arguments.target / profile / name)
    program = arguments.output_dir.resolve() / name
    program.parent.mkdir(parents=True, exist_ok=True)
    if not program.is_file() or not filecmp.cmp(built, program, shallow=False):
        clone_or_copy(built, program)
    write_notices(arguments.target, arguments.notices)
    print(program)


def write_notices(target: str, notices: Path | None) -> None:
    if not notices:
        return
    shutil.rmtree(notices, ignore_errors=True)
    subprocess.run(
        [sys.executable, str(ROOT / "clients/qt/scripts/release/generate-rust-license-inventory.py"),
         "--manifest", str(WORKSPACE / "Cargo.toml"), "--target", target,
         "--root", "screen-helper",
         "--overrides", str(ROOT / "clients/qt/packaging/licenses/screen-license-overrides.json"),
         "--output-dir", str(notices)],
        cwd=ROOT, check=True, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
