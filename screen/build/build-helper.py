#!/usr/bin/env python3
"""Builds "Kodosi Screen", which captures this computer's screens for the host, into <output-dir> and
prints its path. For a Mac it is an app, which the Mac app's build puts in Contents/Helpers and
signs. It stays an app of its own, so that macOS asks for Screen Recording and Accessibility in its
name and agents in Kodosi's terminals do not inherit them. For Linux and Windows it is a program,
which the Linux and Windows app puts next to the kodosi program. With --notices <dir>, also writes
the licenses of its Rust crates to <dir>."""

# Xcode runs this with its own Python 3.9.
from __future__ import annotations

import argparse
import filecmp
import hashlib
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from worktree import seed_target

WORKSPACE = ROOT / "screen"
APP = "Kodosi"
APP_ID = "com.kodosi.screen"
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
    parser.add_argument("--icon", type=Path, help="the .icns file of the Mac app that it ships in")
    parser.add_argument("--notices", type=Path)
    parser.add_argument("--debug", action="store_true", help="a quick build for development")
    arguments = parser.parse_args()
    mac = arguments.target.endswith("-apple-darwin")
    profile = "debug" if arguments.debug else "release"
    use_host_dir = arguments.debug and arguments.target == host_target()
    seed_target("screen", None if use_host_dir else arguments.target)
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
    environment.setdefault("SCCACHE_ALLOW_INCREMENTAL", "1")
    if mac:
        minimum = (ROOT / "clients/macos/Config/macOSDeploymentTarget").read_text(encoding="utf-8").strip()
        environment["MACOSX_DEPLOYMENT_TARGET"] = minimum
    subprocess.run(command, cwd=ROOT, check=True, env=environment)
    name = EXECUTABLE + (".exe" if arguments.target.endswith("-windows-msvc") else "")
    built = (target_dir / profile / name) if use_host_dir else (target_dir / arguments.target / profile / name)
    if not mac:
        program = arguments.output_dir.resolve() / name
        program.parent.mkdir(parents=True, exist_ok=True)
        if not program.is_file() or not filecmp.cmp(built, program, shallow=False):
            shutil.copy2(built, program)
        write_notices(arguments.target, arguments.notices)
        print(program)
        return

    app = arguments.output_dir.resolve() / f"{APP}.app"
    version = (ROOT / "VERSION").read_text(encoding="utf-8").strip()
    info = {
        "CFBundleDisplayName": APP,
        "CFBundleExecutable": EXECUTABLE,
        "CFBundleIdentifier": APP_ID,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": APP,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "LSMinimumSystemVersion": minimum,
        "LSUIElement": True,
    }
    if arguments.icon:
        info["CFBundleIconFile"] = arguments.icon.stem
    plist_bytes = plistlib.dumps(info)
    existing_bin = app / "Contents/MacOS" / EXECUTABLE
    existing_plist = app / "Contents/Info.plist"
    existing_icon = (app / "Contents/Resources" / arguments.icon.name) if arguments.icon else None
    h = hashlib.sha256()
    h.update(built.read_bytes())
    h.update(plist_bytes)
    if arguments.icon and arguments.icon.is_file():
        h.update(arguments.icon.read_bytes())
    stamp_key = h.hexdigest()
    stamp_file = Path(tempfile.gettempdir()) / f"kodosi-screen-helper-{hashlib.sha256(str(app).encode()).hexdigest()[:16]}.stamp"
    unchanged = (
        existing_bin.is_file()
        and existing_plist.is_file()
        and stamp_file.is_file()
        and stamp_file.read_text(encoding="utf-8") == stamp_key
        and (not arguments.icon or (existing_icon is not None and existing_icon.is_file()))
    )
    if not unchanged:
        shutil.rmtree(app, ignore_errors=True)
        (app / "Contents/MacOS").mkdir(parents=True)
        shutil.copy2(built, existing_bin)
        if arguments.icon and existing_icon is not None:
            existing_icon.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(arguments.icon, existing_icon)
        existing_plist.write_bytes(plist_bytes)
        stamp_file.write_text(stamp_key, encoding="utf-8")
    write_notices(arguments.target, arguments.notices)
    print(app)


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
