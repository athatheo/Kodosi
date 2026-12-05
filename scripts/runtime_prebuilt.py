#!/usr/bin/env python3
"""Verify, fetch, and pack CI-published dev runtime libraries pinned in Runtime.lock.

Dev builds download the pinned archive when the working tree's runtime inputs match Runtime.lock,
and fall back automatically to building from source whenever local runtime inputs differ or the
machine is offline. Release, dist, WorkingTreeValidation, custom Ghostty, and
KODOSI_RUNTIME_FROM_SOURCE=1 always build from source."""

# Xcode runs scripts that import this module with Python 3.9.
from __future__ import annotations

import argparse
import filecmp
import gzip
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

from worktree import clone_or_copy, file_lock, shared_root

REPOSITORY = "johnkozaris/Kodosi"
LOCK_FILE = "Runtime.lock"
HASH_FORMAT_VERSION = b"runtime-inputs-v1\0"
MAX_ARCHIVE_BYTES = 512 * 1024 * 1024
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
TAG_RE = re.compile(r"^runtime-[0-9a-f]{12}$")

INPUT_PATHS = (
    "runtime",
    "documents/Cargo.toml",
    "documents/crates",
    "notes/Cargo.toml",
    "notes/crates",
    "browser/crate",
    "stream/Cargo.toml",
    "stream/crates",
    "screen/Cargo.toml",
    "screen/crates",
    "protocol",
    "VERSION",
    "Ghostty.lock",
    "terminal/ghostty/MacOSGhostty.ref",
    "terminal/ghostty/LinuxGhostty.ref",
    "terminal/ghostty/WindowsGhostty.ref",
    "terminal/ghostty/AndroidGhostty.ref",
    "terminal/ghostty/NativeBuild.env",
    "terminal/ghostty/Vendor/libghostty.version",
    "terminal/ghostty/Vendor/libghostty-ios-arm64.version",
    "terminal/ghostty/Vendor/libghostty-ios-arm64-simulator.version",
    "terminal/ghostty/Vendor/GhosttyVt/android-arm64.version",
    "terminal/ghostty/Vendor/GhosttyVt/macos-arm64/include",
    "terminal/ghostty/Vendor/GhosttyVt/android-arm64/include",
    "rust-toolchain.toml",
    ".cargo/config.toml",
    "clients/macos/Config/macOSDeploymentTarget",
    "clients/apple/Config/iOSDeploymentTarget",
    "clients/android/gradle/libs.versions.toml",
    "scripts/rust-tools.env",
    "scripts/build-runtime-library.py",
    "scripts/runtime_prebuilt.py",
)

EXCLUDED_PARTS = frozenset({"target", "node_modules", "dist", "__pycache__"})

# Map prebuilt target name -> (lock_sha_key, archive_filename, exact allowed archive member paths)
TARGETS: dict[str, tuple[str, str, tuple[str, ...]]] = {
    "macos-arm64": (
        "macos_arm64_sha256",
        "kodosi-runtime-dev-macos-arm64.tar.gz",
        ("libkodosi_ffi_c.a", "include/kodosi_runtime.h"),
    ),
    "ios-arm64-sim": (
        "ios_arm64_sim_sha256",
        "kodosi-runtime-dev-ios-arm64-sim.tar.gz",
        ("libkodosi_ffi_c.a", "include/kodosi_runtime.h"),
    ),
    "android-arm64": (
        "android_arm64_sha256",
        "kodosi-runtime-dev-android-arm64.tar.gz",
        ("arm64-v8a/libkodosi_ffi_c.so",),
    ),
}

LOCK_KEYS = frozenset({"runtime_inputs_sha256", "release_tag", *(key for key, _, _ in TARGETS.values())})


def _included(rel_path: str) -> bool:
    parts = Path(rel_path).parts
    return not any(part in EXCLUDED_PARTS for part in parts) and not rel_path.endswith(".pyc")


def _file_sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        while True:
            chunk = handle.read(1 << 20)
            if not chunk:
                break
            digest.update(chunk)
    return digest.hexdigest()


def _input_files(root: Path) -> list[str]:
    try:
        listed = subprocess.run(
            ["git", "-C", str(root), "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", *INPUT_PATHS],
            check=True,
            capture_output=True,
        ).stdout
        names = [entry.decode("utf-8") for entry in listed.split(b"\0") if entry]
    except (OSError, subprocess.CalledProcessError):
        names = []
        for rel in INPUT_PATHS:
            candidate = root / rel
            if candidate.is_file():
                names.append(rel)
            elif candidate.is_dir():
                for folder, dirs, files in os.walk(candidate):
                    dirs[:] = sorted(d for d in dirs if d not in EXCLUDED_PARTS)
                    for name in sorted(files):
                        names.append((Path(folder) / name).relative_to(root).as_posix())
    return sorted({name for name in names if _included(name)})


def inputs_sha256(root: Path) -> str:
    root = root.resolve()
    digest = hashlib.sha256(HASH_FORMAT_VERSION)
    for rel in _input_files(root):
        path = root / rel
        digest.update(rel.encode("utf-8"))
        digest.update(b"\0")
        if path.is_symlink():
            digest.update(b"link:")
            digest.update(os.readlink(path).encode("utf-8"))
        elif path.is_file():
            digest.update(_file_sha256(path).encode("ascii"))
        else:
            digest.update(b"<gone>")
        digest.update(b"\0")
    return digest.hexdigest()


def read_lock(root: Path) -> dict[str, str] | None:
    lock_path = root / LOCK_FILE
    if not lock_path.is_file():
        return None
    values: dict[str, str] = {}
    for number, line in enumerate(lock_path.read_text(encoding="utf-8").splitlines(), start=1):
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        key, sep, value = stripped.partition("=")
        if not sep:
            raise SystemExit(f"[!] {LOCK_FILE}:{number} is not a key=value line")
        key, value = key.strip(), value.strip()
        if key not in LOCK_KEYS or key in values:
            raise SystemExit(f"[!] {LOCK_FILE}:{number} has unexpected or duplicate key {key}")
        values[key] = value
    inputs = values.get("runtime_inputs_sha256", "")
    tag = values.get("release_tag", "")
    if not SHA256_RE.fullmatch(inputs) or not TAG_RE.fullmatch(tag):
        raise SystemExit(f"[!] {LOCK_FILE} has malformed runtime_inputs_sha256 or release_tag")
    if tag != f"runtime-{inputs[:12]}":
        raise SystemExit(f"[!] {LOCK_FILE} release_tag ({tag}) does not match runtime_inputs_sha256 ({inputs[:12]})")
    for sha_key, _, _ in TARGETS.values():
        val = values.get(sha_key, "")
        if val and not SHA256_RE.fullmatch(val):
            raise SystemExit(f"[!] {LOCK_FILE} has malformed digest for {sha_key}")
    return values


def prebuilt_target_for_cargo(target: str, default_features: bool, features: str | None, program: bool) -> str | None:
    if program:
        return None
    if target == "aarch64-apple-darwin" and default_features and not features:
        return "macos-arm64"
    if target == "aarch64-apple-ios-sim" and not default_features and features in ("kodosi-ffi-c/talk", "talk"):
        return "ios-arm64-sim"
    return None


def _allow_prebuilt(profile: str, env: dict[str, str]) -> bool:
    if profile != "dev":
        return False
    if env.get("KODOSI_RUNTIME_FROM_SOURCE") == "1":
        return False
    if env.get("KODOSI_WORKING_TREE_VALIDATION") == "1":
        return False
    if env.get("KODOSI_GHOSTTY_DIR"):
        return False
    return True


def _download_verified(url: str, destination: Path, expected_sha256: str) -> bool:
    part = destination.with_name(f".{destination.name}.{os.getpid()}.part")
    digest = hashlib.sha256()
    total = 0
    try:
        request = urllib.request.Request(url, headers={"User-Agent": "kodosi-runtime-prebuilt"})
        with urllib.request.urlopen(request, timeout=120) as response, part.open("wb") as handle:
            while True:
                chunk = response.read(1 << 20)
                if not chunk:
                    break
                total += len(chunk)
                if total > MAX_ARCHIVE_BYTES:
                    raise SystemExit(f"[!] {url} exceeds the {MAX_ARCHIVE_BYTES} byte runtime archive limit")
                digest.update(chunk)
                handle.write(chunk)
    except (urllib.error.URLError, TimeoutError, OSError) as error:
        part.unlink(missing_ok=True)
        print(f"[*] Could not download prebuilt runtime ({error}); building from source.", file=sys.stderr)
        return False
    actual = digest.hexdigest()
    if actual != expected_sha256:
        part.unlink(missing_ok=True)
        raise SystemExit(
            f"[!] Prebuilt runtime archive SHA-256 mismatch for {url}: expected {expected_sha256}, got {actual}"
        )
    os.replace(part, destination)
    return True


def _extract_checked(archive: Path, destination: Path, expected_members: tuple[str, ...]) -> None:
    allowed = set(expected_members)
    seen: set[str] = set()
    with tarfile.open(archive, "r:gz") as tar:
        for member in tar.getmembers():
            name = member.name.lstrip("./") if member.name.startswith("./") else member.name
            parts = Path(name).parts
            if (
                not name
                or name.startswith("/")
                or ".." in parts
                or not member.isfile()
                or member.issym()
                or member.islnk()
                or name not in allowed
                or name in seen
            ):
                raise SystemExit(f"[!] Prebuilt runtime archive contains unexpected or unsafe member: {member.name!r}")
            extracted = tar.extractfile(member)
            if extracted is None:
                raise SystemExit(f"[!] Could not read member {member.name!r} from prebuilt runtime archive")
            target = destination / name
            target.parent.mkdir(parents=True, exist_ok=True)
            with extracted, target.open("wb") as out:
                shutil.copyfileobj(extracted, out, length=1 << 20)
            seen.add(name)
    if seen != allowed:
        missing = sorted(allowed - seen)
        raise SystemExit(f"[!] Prebuilt runtime archive is missing expected files: {', '.join(missing)}")


def try_fetch(
    root: Path,
    prebuilt_target: str,
    output_dir: Path,
    *,
    profile: str = "dev",
    env: dict[str, str] | None = None,
    base_url: str | None = None,
) -> Path | None:
    active_env = os.environ if env is None else env
    if not _allow_prebuilt(profile, active_env):
        return None
    if prebuilt_target not in TARGETS:
        return None
    lock = read_lock(root)
    if lock is None:
        return None
    sha_key, archive_name, expected_members = TARGETS[prebuilt_target]
    expected_sha = lock.get(sha_key, "")
    if not expected_sha:
        return None
    current_sha = inputs_sha256(root)
    if current_sha != lock["runtime_inputs_sha256"]:
        return None

    short_hash = current_sha[:12]
    store = shared_root(root) / ".tools" / "runtime-prebuilt"
    cached = store / short_hash / prebuilt_target
    with file_lock(store / ".lock"):
        if not all((cached / rel).is_file() for rel in expected_members):
            release_base = base_url or active_env.get("KODOSI_RUNTIME_PREBUILT_BASE_URL") or (
                f"https://github.com/{REPOSITORY}/releases/download/{lock['release_tag']}"
            )
            url = f"{release_base.rstrip('/')}/{archive_name}"
            cached.parent.mkdir(parents=True, exist_ok=True)
            archive_path = store / f".{short_hash}-{archive_name}"
            if not _download_verified(url, archive_path, expected_sha):
                return None
            stage = Path(tempfile.mkdtemp(prefix=f".stage-{prebuilt_target}-", dir=cached.parent))
            try:
                _extract_checked(archive_path, stage, expected_members)
                if cached.exists():
                    shutil.rmtree(cached)
                os.replace(stage, cached)
            finally:
                archive_path.unlink(missing_ok=True)
                shutil.rmtree(stage, ignore_errors=True)

    output_dir = output_dir.resolve()
    for rel in expected_members:
        src = cached / rel
        dst = output_dir / rel
        if not dst.is_file() or not filecmp.cmp(src, dst, shallow=False):
            clone_or_copy(src, dst)
    print(f"[*] Using prebuilt {prebuilt_target} dev runtime ({short_hash})", file=sys.stderr)
    return output_dir


def pack(prebuilt_target: str, source_dir: Path, output_archive: Path) -> str:
    if prebuilt_target not in TARGETS:
        raise SystemExit(f"Unknown prebuilt target: {prebuilt_target}")
    _, _, expected_members = TARGETS[prebuilt_target]
    source_dir = source_dir.resolve()
    output_archive.parent.mkdir(parents=True, exist_ok=True)
    part = output_archive.with_name(f".{output_archive.name}.{os.getpid()}.part")
    try:
        with part.open("wb") as raw, gzip.GzipFile(filename="", mode="wb", compresslevel=6, fileobj=raw, mtime=0) as gz:
            with tarfile.open(fileobj=gz, mode="w") as tar:
                for rel in sorted(expected_members):
                    src = source_dir / rel
                    if not src.is_file():
                        raise SystemExit(f"Missing {src} when packing {prebuilt_target}")
                    info = tar.gettarinfo(str(src), arcname=rel)
                    info.uid = 0
                    info.gid = 0
                    info.uname = ""
                    info.gname = ""
                    info.mtime = 0
                    with src.open("rb") as handle:
                        tar.addfile(info, handle)
        os.replace(part, output_archive)
    finally:
        part.unlink(missing_ok=True)
    return _file_sha256(output_archive)


def write_lock(root: Path, digests: dict[str, str]) -> None:
    current_sha = inputs_sha256(root)
    lines = [
        f"runtime_inputs_sha256={current_sha}",
        f"release_tag=runtime-{current_sha[:12]}",
    ]
    for sha_key, _, _ in TARGETS.values():
        value = digests.get(sha_key, "")
        if value and not SHA256_RE.fullmatch(value):
            raise SystemExit(f"Invalid SHA-256 for {sha_key}: {value}")
        lines.append(f"{sha_key}={value}")
    (root / LOCK_FILE).write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> None:
    root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("hash", help="print runtime_inputs_sha256")

    fetch_cmd = sub.add_parser("fetch", help="fetch verified prebuilt dev runtime; exits 2 to fall back to source, 1 on verification error")
    fetch_cmd.add_argument("--target", choices=sorted(TARGETS), required=True)
    fetch_cmd.add_argument("--output-dir", type=Path, required=True)
    fetch_cmd.add_argument("--profile", default="dev")

    pack_cmd = sub.add_parser("pack", help="pack built dev runtime into a deterministic .tar.gz and print its SHA-256")
    pack_cmd.add_argument("--target", choices=sorted(TARGETS), required=True)
    pack_cmd.add_argument("--source-dir", type=Path, required=True)
    pack_cmd.add_argument("--output", type=Path, required=True)

    lock_cmd = sub.add_parser("write-lock", help="write Runtime.lock for the current tree")
    for sha_key, _, _ in TARGETS.values():
        lock_cmd.add_argument(f"--{sha_key.replace('_', '-')}", dest=sha_key, default="")

    args = parser.parse_args()
    if args.command == "hash":
        print(inputs_sha256(root))
    elif args.command == "fetch":
        result = try_fetch(root, args.target, args.output_dir, profile=args.profile)
        if result is None:
            sys.exit(2)
        print(result)
    elif args.command == "pack":
        print(pack(args.target, args.source_dir, args.output))
    elif args.command == "write-lock":
        write_lock(root, {sha_key: getattr(args, sha_key) for sha_key, _, _ in TARGETS.values()})


if __name__ == "__main__":
    main()
