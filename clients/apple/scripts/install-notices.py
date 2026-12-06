#!/usr/bin/env python3
"""Install third-party license notices into the macOS or iOS app resources directory.
Non-Debug builds also bundle Rust runtime crate licenses (one file per crate on iOS)."""

# Xcode runs this script with its own Python 3.9.
from __future__ import annotations

import argparse
import filecmp
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path, PurePosixPath

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "scripts/dev"))
from worktree import clone_or_copy

IOS_SLICES = {"iphoneos": "ios-arm64", "iphonesimulator": "ios-arm64-simulator"}
RUST_TARGETS = {
    "macosx": "aarch64-apple-darwin",
    "iphoneos": "aarch64-apple-ios",
    "iphonesimulator": "aarch64-apple-ios-sim",
}
MAC_GHOSTTY_FILES = (
    "LICENSE",
    "LICENSE-GHOSTTY",
    "THIRD_PARTY_NOTICES.md",
    "scripts/relink-libintl.sh",
    "Vendor/GhosttyKit.xcframework/macos-arm64/libghostty.a",
)
SOURCE_ARCHIVES = PurePosixPath("ThirdPartyNotices/corresponding-source")


def repository_root() -> Path:
    return Path(__file__).resolve().parents[3]


def absent_files(ghostty: Path, slice_name: str) -> set[str]:
    inventory = json.loads((ghostty / "ThirdPartyNotices/inventory.json").read_text(encoding="utf-8"))
    absent = set(inventory["appleSlices"][slice_name]["absentComponents"])
    names: dict[bool, set[str]] = {True: set(), False: set()}
    for component in inventory["components"]:
        files = names[component["id"] in absent]
        files.update(component["notices"])
        files.update(
            PurePosixPath(path).name
            for path in component["sourcePaths"]
            if PurePosixPath(path).parent == SOURCE_ARCHIVES
        )
    return names[True] - names[False]


def notice_files(platform: str, ghostty: Path) -> dict[str, Path]:
    artwork = sorted((repository_root() / "clients/apple/Notices").glob("*.txt"))
    if platform == "macosx":
        mac = sorted((repository_root() / "clients/macos/Notices").glob("*.txt"))
        files = {source.name: source for source in [*artwork, *mac]}
        fonts = sorted((repository_root() / "clients/assets/fonts").glob("*.txt"))
        files.update({f"Fonts/{source.name}": source for source in fonts})
        files.update({f"GhosttyNativeNotices/{name}": ghostty / name for name in MAC_GHOSTTY_FILES})
        for source in sorted((ghostty / "ThirdPartyNotices").rglob("*")):
            if source.is_file():
                files[f"GhosttyNativeNotices/{source.relative_to(ghostty).as_posix()}"] = source
        return files
    absent = absent_files(ghostty, IOS_SLICES[platform])
    files = {f"Notices/{source.name}": source for source in artwork}
    for source in sorted((repository_root() / "clients/assets/talk").glob("*.txt")):
        files[f"Notices/Talk/{source.name}"] = source
    files["Notices/Ghostty/libghostty-spm.txt"] = ghostty / "LICENSE"
    files["Notices/Ghostty/Ghostty.txt"] = ghostty / "LICENSE-GHOSTTY"
    files["Notices/Ghostty/Third-party notices.md"] = ghostty / "THIRD_PARTY_NOTICES.md"
    files["GhosttySource/inventory.json"] = ghostty / "ThirdPartyNotices/inventory.json"
    for source in sorted((ghostty / "ThirdPartyNotices/licenses").glob("*.txt")):
        if source.name not in absent:
            files[f"Notices/Ghostty/Licenses/{source.name}"] = source
    for source in sorted(ghostty.joinpath(*SOURCE_ARCHIVES.parts).glob("*.tar*")):
        if source.name not in absent:
            files[f"GhosttySource/{source.name}"] = source
    return files


def rust_notices(platform: str, output: Path) -> dict[str, Path]:
    root = repository_root()
    inventory = [
        sys.executable,
        str(root / "scripts/release/generate-rust-license-inventory.py"),
        "--manifest",
        str(root / "runtime/Cargo.toml"),
        "--target",
        RUST_TARGETS[platform],
        "--output-dir",
        str(output),
    ]
    if platform != "macosx":
        inventory += ["--no-default-features", "--features", "kodosi-ffi-c/talk"]
    path = f"{Path.home() / '.cargo/bin'}{os.pathsep}{os.environ.get('PATH', '')}"
    if subprocess.run(inventory, stdout=subprocess.DEVNULL, env={**os.environ, "PATH": path}).returncode != 0:
        raise SystemExit("[!] notices: the licenses of the Rust crates could not be collected")
    if platform != "macosx":
        return {f"Notices/Rust/{source.name}": source for source in crate_notices(output)}
    return {
        f"RustNotices/{source.relative_to(output).as_posix()}": source
        for source in sorted(output.rglob("*"))
        if source.is_file()
    }


def crate_notices(output: Path) -> list[Path]:
    inventory = json.loads((output / "rust-dependency-licenses.json").read_text(encoding="utf-8"))
    folder = output / "crates"
    folder.mkdir()
    files = []
    for crate in inventory["dependencies"]:
        notice = folder / f"{crate['name']} {crate['version']}.txt"
        if notice.exists():
            raise SystemExit(f"[!] notices: two Rust crates are named {notice.stem}")
        parts = [crate["license"]]
        for evidence in crate["licenseFiles"]:
            parts.append("/".join(Path(evidence["path"]).parts[2:]))
            parts.append((output / evidence["path"]).read_text(encoding="utf-8", errors="replace").strip())
        notice.write_text("\n\n".join(parts) + "\n", encoding="utf-8")
        files.append(notice)
    return files


def install(platform: str, configuration: str, resources: Path) -> None:
    ghostty = Path(os.environ.get("KODOSI_GHOSTTY_DIR") or repository_root() / "third_party/ghostty")
    files = notice_files(platform, ghostty)
    resources.mkdir(parents=True, exist_ok=True)
    stamp_file = Path(tempfile.gettempdir()) / f"kodosi-notices-{hashlib.sha256(str(resources.resolve()).encode()).hexdigest()[:16]}.stamp"
    if configuration == "Debug":
        key = "\n".join(
            f"{name}:{source.stat().st_mtime_ns}:{source.stat().st_size}"
            for name, source in sorted(files.items())
            if source.is_file()
        )
        if stamp_file.is_file() and stamp_file.read_text(encoding="utf-8") == key and all((resources / name).is_file() for name in files):
            return
    with tempfile.TemporaryDirectory(prefix="kodosi-rust-notices-") as rust:
        if configuration != "Debug":
            files.update(rust_notices(platform, Path(rust)))
        expected = {resources / name for name in files}
        managed_dirs = {
            resources / Path(name).parts[0]
            for name in files
            if len(Path(name).parts) > 1
        }
        updated = 0
        for name, source in files.items():
            destination = resources / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            if not destination.is_file() or not filecmp.cmp(source, destination, shallow=False):
                clone_or_copy(source, destination)
                updated += 1
        for directory in managed_dirs:
            if not directory.is_dir():
                continue
            for folder, folders, names in os.walk(directory, topdown=False):
                folder_path = Path(folder)
                for file_name in names:
                    path = folder_path / file_name
                    if path not in expected:
                        path.unlink()
                for dir_name in folders:
                    dir_path = folder_path / dir_name
                    if dir_path.is_dir() and not any(dir_path.iterdir()):
                        dir_path.rmdir()
    if configuration == "Debug":
        stamp_file.write_text(key, encoding="utf-8")
    print(f"[*] Installed {len(files)} notice files ({updated} updated) for {platform} in {resources}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("macosx", *IOS_SLICES))
    parser.add_argument("configuration", help="the Xcode build configuration")
    parser.add_argument("resources", type=Path, help="the resources folder of the app")
    arguments = parser.parse_args()
    install(arguments.platform, arguments.configuration, arguments.resources)


if __name__ == "__main__":
    main()
