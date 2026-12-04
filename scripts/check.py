#!/usr/bin/env python3
from __future__ import annotations

import argparse
import concurrent.futures
import functools
import hashlib
import os
import platform
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from collections.abc import Iterable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from worktree import terminate_tree

ROOT = Path(__file__).resolve().parents[1]
SYSTEM = platform.system()

SHARED_CLIENT = ("clients/icons/**", "clients/fonts/**")
APPLE_SHARED = (
    "terminal/ghostty/Package.swift", "terminal/ghostty/Sources/**",
    "terminal/ghostty/Vendor/GhosttyKit.xcframework/**", "clients/.swiftlint.yml", "clients/.swiftformat",
)
DESKTOP_BINS = ("AgentBrowser.lock", "scripts/build-agent-browser.py", "screen/build/**")
RUST_TOOLING = ("rust-toolchain.toml", ".cargo/config.toml")
BUN_TOOLING = (".bun-version", "scripts/bun.py")
ANDROID_LINT_PATTERNS = (
    "clients/android/app/src/main/res/**", "clients/android/app/src/main/AndroidManifest.xml",
    "clients/android/*.gradle.kts", "clients/android/app/build.gradle.kts",
    "clients/android/gradle/**", "clients/android/app/src/main/cpp/**",
)

# (recipe, patterns, system, lane)
CHECKS: list[tuple[str, tuple[str, ...], str | None, str]] = [
    ("ghostty-check", ("terminal/ghostty/**", "Ghostty.lock"), None, "fast"),
    ("rust-dependency-check", ("**/Cargo.lock", "deny.toml", "clients/qt/packaging/licenses/**", "clients/qt/scripts/release/generate-rust-license-inventory.py"), None, "fast"),
    ("scripts-test", ("scripts/generate-update-site.py", "scripts/appinstaller-worker.js", "scripts/generate-engine-feed.py", "scripts/check.py", "scripts/worktree.py", "scripts/tests/**"), None, "fast"),
    (
        "rust-check",
        (
            "runtime/**", "documents/crates/**", "notes/crates/**", "browser/crate/**", "stream/**", "screen/**",
            "protocol/**", "terminal/ghostty/**", "Ghostty.lock", *RUST_TOOLING, "deny.toml", "VERSION",
            "clients/apple/Sources/KodosiKit/kodosi_runtime.h", "clients/apple/Sources/KodosiBridge/RuntimeHandle.swift",
            "clients/qt/src/runtime/RuntimeBridge.hpp", "clients/android/app/src/main/java/com/kodosi/mobile/runtime/NativeRuntime.kt",
            "README.md", "docs/GETTING_STARTED.md", "docs/ARCHITECTURE.md",
        ),
        None,
        "rust",
    ),
    ("rust-viewer-test", ("runtime/src/talk/**", "runtime/src/runtime/talk.rs", "runtime/crates/kodosi-ffi-c/src/talk.rs"), None, "rust"),
    ("rust-viewer-lint", ("runtime/Cargo.toml", "runtime/crates/kodosi-ffi-c/**"), None, "rust"),
    ("windows-rust-lint", ("scripts/windows-cross.Dockerfile",), None, "rust"),
    ("documents-check", ("documents/**", *RUST_TOOLING, *BUN_TOOLING), None, "libs"),
    ("documents-app-check", ("documents/app/**",), None, "libs"),
    ("notes-check", ("notes/**", *RUST_TOOLING, *BUN_TOOLING), None, "libs"),
    ("browser-check", ("browser/**", *RUST_TOOLING), None, "libs"),
    ("stream-check", ("stream/**", *RUST_TOOLING), None, "libs"),
    ("screen-check", ("screen/**", *RUST_TOOLING), None, "libs"),
    ("backend-check", ("backend/**", "protocol/backend-api.json", "protocol/terminal-connections.json", "protocol/crypto-domains.json"), None, "backend"),
    ("sign-in-check", ("sign-in/**", *BUN_TOOLING), None, "backend"),
    ("mac-check", ("clients/macos/**", "clients/apple/**", *APPLE_SHARED, "scripts/build-runtime-library.py", "scripts/build-views.py", *DESKTOP_BINS, *SHARED_CLIENT), "Darwin", "mac"),
    ("mac-ghostty-test", ("terminal/ghostty/Package.swift", "terminal/ghostty/Sources/**", "terminal/ghostty/Tests/**", "terminal/ghostty/Vendor/GhosttyKit.xcframework/**"), "Darwin", "mac"),
    ("ios-check", ("clients/ios/**", "clients/talk/**"), "Darwin", "ios"),
    ("ios-build-check", ("clients/apple/**", *APPLE_SHARED), "Darwin", "ios"),
    ("android-check", ("clients/android/**", "terminal/ghostty/Vendor/GhosttyVt/android-arm64/**"), None, "android"),
    ("linux-check", ("clients/qt/**", "terminal/ghostty/Vendor/GhosttyVt/linux-x86_64/**"), "Linux", "remote"),
    ("windows-check", ("clients/qt/**", "terminal/ghostty/Vendor/GhosttyVt/windows-*/**", "terminal/conpty/**", "scripts/windows-env.sh"), "Windows", "remote"),
]

LANES = {recipe: lane for recipe, _, _, lane in CHECKS} | {"ios-rust-lint": "rust", "android-rust-lint": "rust"}
CARGO_WARNING_RE = re.compile(r"^warning: `[^`]+` \([^)]+\) generated \d+ warning", re.MULTILINE)
SSH_UNREACHABLE_RE = re.compile(r"ssh: connect to host .*|Could not resolve hostname", re.IGNORECASE)

_ACTIVE_LOCK = threading.Lock()
_ACTIVE: set[subprocess.Popen[bytes]] = set()


def git(*args: str) -> str:
    res = subprocess.run(["git", *args], cwd=ROOT, check=False, capture_output=True, encoding="utf-8", errors="replace")
    if res.returncode != 0:
        raise SystemExit(f"git {' '.join(args)} failed: {res.stderr.strip()}")
    return res.stdout.strip()


@functools.cache
def base() -> str:
    for ref in ("origin/main", "main"):
        res = subprocess.run(["git", "merge-base", "HEAD", ref], cwd=ROOT, check=False, capture_output=True, encoding="utf-8")
        if res.returncode == 0:
            return res.stdout.strip()
    raise SystemExit("Cannot find merge-base against origin/main or main.")


def changed_files() -> list[str]:
    diff = git("diff", "--name-only", "--no-renames", base()).splitlines()
    untracked = git("ls-files", "--others", "--exclude-standard").splitlines()
    return sorted({*diff, *untracked})


@functools.cache
def has_computer(recipe: str) -> bool:
    return bool(subprocess.run(["git", "config", "--get", f"kodosi.{recipe}"], cwd=ROOT, check=False, capture_output=True).stdout.strip())


@functools.cache
def _glob_re(pattern: str) -> re.Pattern[str]:
    return re.compile("^" + re.escape(pattern).replace(r"\*\*/", "(?:.*/)?").replace(r"\*\*", ".*").replace(r"\*", "[^/]*") + "$")


def touches(patterns: Iterable[str], names: list[str]) -> bool:
    return any(_glob_re(p).match(n) is not None for p in patterns for n in names)


def _mobile_rust_lints(names: list[str]) -> list[str]:
    rust_files = [
        n for n in names
        if n.startswith(("runtime/", "notes/crates/", "stream/crates/", "browser/crate/"))
        and (n.endswith(".rs") or n.endswith("/Cargo.toml"))
    ]
    if not rust_files:
        return []
    found: list[str] = []
    if any("/android" in n or n.endswith("android.rs") for n in rust_files):
        found.append("android-rust-lint")
    if SYSTEM == "Darwin" and any("/ios" in n or n.endswith("ios.rs") for n in rust_files):
        found.append("ios-rust-lint")
    if len(found) < (2 if SYSTEM == "Darwin" else 1):
        text = git("diff", "--function-context", "--no-renames", base(), "--", *rust_files)
        untracked = set(git("ls-files", "--others", "--exclude-standard").splitlines())
        for name in rust_files:
            if name in untracked and (ROOT / name).is_file():
                text += "\n" + (ROOT / name).read_text(encoding="utf-8", errors="replace")
        if "android-rust-lint" not in found and 'target_os = "android"' in text:
            found.append("android-rust-lint")
        if SYSTEM == "Darwin" and "ios-rust-lint" not in found and 'target_os = "ios"' in text:
            found.append("ios-rust-lint")
    return found


def chosen(names: list[str]) -> list[str]:
    here: list[str] = []
    for recipe, patterns, system, _ in CHECKS:
        if touches(patterns, names) and (system in (None, SYSTEM) or has_computer(recipe)):
            here.append(recipe)
    for recipe in _mobile_rust_lints(names):
        if recipe not in here:
            here.append(recipe)
    if "ios-check" in here and "ios-build-check" in here:
        here.remove("ios-build-check")
    if "rust-viewer-test" in here and "rust-viewer-lint" in here:
        here.remove("rust-viewer-lint")
    return here


def has_rust_warnings(text: str) -> bool:
    return CARGO_WARNING_RE.search(text) is not None


def check_env(names: list[str]) -> dict[str, str]:
    env = os.environ.copy()
    env.setdefault("SCCACHE_ALLOW_INCREMENTAL", "1")
    if SYSTEM == "Darwin" and "MACOSX_DEPLOYMENT_TARGET" not in env:
        target = ROOT / "clients/macos/Config/macOSDeploymentTarget"
        if target.is_file():
            env["MACOSX_DEPLOYMENT_TARGET"] = target.read_text(encoding="utf-8").strip()
    if not env.get("CI") and "KODOSI_ANDROID_LINT" not in env:
        env["KODOSI_ANDROID_LINT"] = "1" if touches(ANDROID_LINT_PATTERNS, names) else "0"
    return env


def log_dir() -> Path:
    repo_id = hashlib.sha256(str(ROOT.resolve()).encode()).hexdigest()[:12]
    d = (Path("/tmp") if Path("/tmp").is_dir() else Path(tempfile.gettempdir())) / "kodosi-check" / repo_id
    d.mkdir(parents=True, exist_ok=True)
    return d


def is_remote(recipe: str) -> bool:
    return LANES.get(recipe) == "remote" and has_computer(recipe)


def run_recipe(recipe: str, *, verbose: bool, env: dict[str, str]) -> tuple[str, int, float, Path]:
    started = time.monotonic()
    log_file = log_dir() / f"{recipe}.log"
    lane = LANES.get(recipe, "libs")
    cmd = ["just", recipe] if lane in ("fast", "remote", "libs") or is_remote(recipe) else [sys.executable, "scripts/worktree.py", "turn", "--lane", lane, "just", recipe]
    if verbose:
        print(f"\n== just {recipe}", flush=True)
        proc = subprocess.Popen(cmd, cwd=ROOT, env=env)
        fh = None
    else:
        fh = log_file.open("wb")
        proc = subprocess.Popen(cmd, cwd=ROOT, env=env, stdout=fh, stderr=subprocess.STDOUT)
    with _ACTIVE_LOCK:
        _ACTIVE.add(proc)
    try:
        rc = proc.wait()
    finally:
        with _ACTIVE_LOCK:
            _ACTIVE.discard(proc)
        if fh is not None:
            fh.close()
    return recipe, rc, time.monotonic() - started, log_file


def _install_signals() -> None:
    def handle(signum: int, _frame: object) -> None:
        for sig in (signal.SIGINT, signal.SIGTERM):
            signal.signal(sig, signal.SIG_IGN)
        with _ACTIVE_LOCK:
            procs = list(_ACTIVE)
        terminate_tree(procs)
        if hasattr(os, "killpg") and os.getpgrp() == os.getpid():
            try:
                os.killpg(0, signal.SIGTERM)
            except OSError:
                pass
        sys.exit(128 + signum)

    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, handle)
    if hasattr(signal, "SIGHUP"):
        signal.signal(signal.SIGHUP, handle)


def main() -> None:
    _install_signals()
    parser = argparse.ArgumentParser()
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--verbose", "-v", action="store_true")
    parser.add_argument("--fail-fast", action="store_true")
    parser.add_argument("--only", nargs="+")
    args = parser.parse_args()

    names = changed_files()
    recipes = args.only or chosen(names)
    if not recipes:
        print("No checks for changed files.")
        return
    print("Checks: " + ", ".join(recipes), flush=True)
    if args.list:
        return

    env = check_env(names)
    failures: list[tuple[str, Path]] = []
    passed = 0
    skipped = 0
    lock = threading.Lock()
    stop = threading.Event()
    t0 = time.monotonic()

    def record(recipe: str, rc: int, elapsed: float, log_file: Path) -> None:
        nonlocal passed, skipped
        with lock:
            if rc == 0:
                if LANES.get(recipe, "libs") in ("rust", "libs") and not args.verbose and log_file.is_file() and has_rust_warnings(log_file.read_text(encoding="utf-8", errors="replace")):
                    failures.append((recipe, log_file))
                    print(f"FAIL {recipe} (Rust warnings, {elapsed:.1f}s)  log: {log_file}", flush=True)
                    if args.fail_fast:
                        stop.set()
                    return
                passed += 1
                print(f"PASS {recipe} ({elapsed:.1f}s)", flush=True)
            elif is_remote(recipe) and (rc == 75 or (rc == 255 and log_file.is_file() and SSH_UNREACHABLE_RE.search(log_file.read_text(encoding="utf-8", errors="replace")))):
                skipped += 1
                print(f"SKIP {recipe} (remote unavailable, {elapsed:.1f}s)", flush=True)
            else:
                failures.append((recipe, log_file))
                print(f"FAIL {recipe} ({elapsed:.1f}s)  log: {log_file}", flush=True)
                if args.fail_fast:
                    stop.set()

    groups: list[list[str]] = []
    by_lane: dict[str, list[str]] = {}
    for recipe in recipes:
        lane = LANES.get(recipe, "libs")
        if lane == "fast" or is_remote(recipe):
            groups.append([recipe])
        else:
            by_lane.setdefault(lane, []).append(recipe)
    groups.extend(by_lane.values())

    def run_group(group: list[str]) -> None:
        for recipe in group:
            if stop.is_set():
                return
            record(*run_recipe(recipe, verbose=args.verbose, env=env))

    workers = 1 if args.verbose else min(len(groups), max(4, (os.cpu_count() or 4) // 2))
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        for fut in concurrent.futures.as_completed([pool.submit(run_group, g) for g in groups]):
            fut.result()

    total = time.monotonic() - t0
    if failures:
        if not args.verbose:
            for recipe, log_file in failures:
                print(f"\n--- {recipe} ({log_file}) ---")
                if log_file.is_file():
                    tail = [ln for ln in log_file.read_text(encoding="utf-8", errors="replace").splitlines() if ln.strip()][-40:]
                    print("\n".join(tail))
        print(f"\nFailed ({len(failures)}/{len(recipes)}) in {total:.1f}s: {', '.join(r for r, _ in failures)}")
        sys.exit(1)
    extra = f", {skipped} skipped" if skipped else ""
    print(f"Passed ({passed}{extra}) in {total:.1f}s.")


if __name__ == "__main__":
    main()
