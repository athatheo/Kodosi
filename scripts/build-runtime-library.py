#!/usr/bin/env python3
"""Build the kodosi-ffi-c static library and copy it with its C header to
<output-dir>/<target>/<profile>. With --program, also build and copy the kodosi binary there.
Prints the output directory."""

# Xcode runs this script with its own Python 3.9.
from __future__ import annotations

import argparse
import filecmp
import json
import os
import subprocess
import sys
from pathlib import Path

from runtime_prebuilt import prebuilt_target_for_cargo, try_fetch
from worktree import clone_or_copy


def archive_name(target: str) -> str:
    return "kodosi_ffi_c.lib" if target.endswith("-windows-msvc") else "libkodosi_ffi_c.a"


def program_name(target: str) -> str:
    return "kodosi.exe" if target.endswith("-windows-msvc") else "kodosi"


def host_target() -> str:
    out = subprocess.run(["rustc", "-vV"], check=True, capture_output=True, text=True).stdout
    for line in out.splitlines():
        if line.startswith("host: "):
            return line.split("host: ", 1)[1].strip()
    return ""


def build(
    manifest: Path,
    output: Path,
    profile: str,
    target: str,
    default_features: bool,
    program: bool,
    cargo_target_dir: Path | None,
    features: str | None = None,
) -> Path:
    bundle = output.resolve() / target / profile
    prebuilt = prebuilt_target_for_cargo(target, default_features, features, program)
    if prebuilt is not None:
        fetched = try_fetch(manifest.parent.parent, prebuilt, bundle, profile=profile)
        if fetched is not None:
            return fetched
    cargo = cargo_target_dir.resolve() if cargo_target_dir else output.resolve() / "cargo"
    command = ["cargo", "build", "--locked", "--manifest-path", str(manifest),
        "--target-dir", str(cargo), "--profile", profile,
        "-p", "kodosi-ffi-c", "--message-format=json-render-diagnostics"]
    if not (profile == "dev" and target == host_target()):
        command += ["--target", target]
    if program:
        command += ["-p", "kodosi-runtime", "--lib", "--bin", "kodosi"]
    if not default_features:
        command.append("--no-default-features")
    if features:
        command += ["--features", features]
    env = os.environ.copy()
    if profile == "dev":
        env.setdefault("SCCACHE_ALLOW_INCREMENTAL", "1")
    process = subprocess.Popen(command, cwd=manifest.parent, env=env, stdout=subprocess.PIPE, text=True)
    assert process.stdout is not None
    archives: dict[str, Path] = {}
    out_dirs: dict[str, Path] = {}
    programs: list[Path] = []
    for line in process.stdout:
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            print(line, file=sys.stderr, end="")
            continue
        if message.get("reason") == "compiler-artifact":
            for name in message["filenames"]:
                if Path(name).name == archive_name(target):
                    archives[message["package_id"]] = Path(name)
            if message["target"]["name"] == "kodosi" and message.get("executable"):
                programs.append(Path(message["executable"]))
        elif message.get("reason") == "build-script-executed":
            out_dirs[message["package_id"]] = Path(message["out_dir"])
    if process.wait() != 0:
        raise SystemExit("Cargo could not build the runtime library")
    if len(archives) != 1:
        raise SystemExit("Cargo did not report one runtime library")
    [(package, archive)] = archives.items()
    copies = [(archive, bundle / archive_name(target)),
              (out_dirs[package] / "kodosi_runtime.h", bundle / "include/kodosi_runtime.h")]
    if program:
        if len(programs) != 1:
            raise SystemExit("Cargo did not report one kodosi program")
        copies.append((programs[0], bundle / program_name(target)))
    for source, destination in copies:
        destination.parent.mkdir(parents=True, exist_ok=True)
        if not destination.exists() or not filecmp.cmp(source, destination, shallow=False):
            clone_or_copy(source, destination)
    return bundle


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--cargo-target-dir", type=Path)
    parser.add_argument("--profile", required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--no-default-features", action="store_true")
    parser.add_argument("--features", help="features of the kodosi-ffi-c package")
    parser.add_argument("--program", action="store_true")
    arguments = parser.parse_args()
    print(build(arguments.manifest.resolve(), arguments.output_dir, arguments.profile,
        arguments.target, not arguments.no_default_features, arguments.program,
        arguments.cargo_target_dir, arguments.features))


if __name__ == "__main__":
    main()
