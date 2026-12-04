#!/usr/bin/env python3
"""Run checks for changed subsystems in parallel across toolchain lanes."""

from __future__ import annotations

import argparse
import concurrent.futures
import functools
import hashlib
import json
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
from worktree import file_lock, terminate_tree

ROOT = Path(__file__).resolve().parents[1]
SYSTEM = platform.system()

SHARED_CLIENT = ("clients/icons/**", "clients/fonts/**")
APPLE_SHARED = (
    "terminal/ghostty/Package.swift",
    "terminal/ghostty/Sources/**",
    "terminal/ghostty/Vendor/GhosttyKit.xcframework/**",
    "clients/.swiftlint.yml",
    "clients/.swiftformat",
)
RUNTIME_LIB = "scripts/build-runtime-library.py"
VIEWS = "scripts/build-views.py"
TALK_MODELS = ("TalkModels.lock", "scripts/fetch-talk-models.py", "clients/talk/**")
DESKTOP_BINS = ("AgentBrowser.lock", "scripts/build-agent-browser.py", "screen/build/**")
RUST_TOOLING = ("rust-toolchain.toml", ".cargo/config.toml")
BUN_TOOLING = (".bun-version", "scripts/bun.py")
EVERY_CHECK = ("justfile", "scripts/worktree.py")

TRANSLATION_PATHS = (
    "runtime/src/**", "runtime/crates/**", "runtime/texts/**",
    "documents/views/*/src/**", "notes/views/*/src/**",
    "sign-in/src/login/i18n.ts", "sign-in/src/account/words.ts",
    "sign-in/src/account/words/**", "sign-in/src/email/messages/**",
    "backend/src/**/*.cs",
    "clients/apple/Sources/*/Resources/*.xcstrings",
    "clients/macos/Resources/*.xcstrings", "clients/ios/Resources/*.xcstrings",
    "clients/ios/Talk/*.xcstrings", "clients/qt/i18n/**",
    "clients/android/app/src/main/res/values*/strings.xml",
    "scripts/check-translations.py",
)

# (recipe, direct_patterns, all_platforms_extra, system, lane)
# lane: "fast" (parallel, unlocked), "remote" (parallel SSH), or resource lane name (parallel across lanes, serial within a lane).
CHECKS: list[tuple[str, tuple[str, ...], tuple[str, ...], str | None, str]] = [
    ("translations-check", TRANSLATION_PATHS, (), None, "fast"),
    ("ghostty-check", ("terminal/ghostty/**", "Ghostty.lock"), (), None, "fast"),
    (
        "rust-dependency-check",
        ("**/Cargo.lock", "deny.toml", "clients/qt/packaging/licenses/**", "clients/qt/scripts/release/generate-rust-license-inventory.py"),
        ("**/Cargo.toml",),
        None,
        "fast",
    ),
    (
        "scripts-test",
        ("scripts/generate-update-site.py", "scripts/appinstaller-worker.js", "scripts/generate-engine-feed.py", "scripts/check.py", "scripts/fix.py", "scripts/worktree.py", "scripts/tests/**"),
        (),
        None,
        "fast",
    ),
    (
        "rust-check",
        (
            "runtime/**", "documents/crates/**", "notes/crates/**", "browser/crate/**", "stream/**", "screen/**",
            "protocol/**", "terminal/ghostty/**", "Ghostty.lock", *RUST_TOOLING, "deny.toml", "VERSION",
            "clients/apple/Sources/KodosiKit/kodosi_runtime.h", "clients/apple/Sources/KodosiBridge/RuntimeHandle.swift",
            "clients/qt/src/runtime/RuntimeBridge.hpp", "clients/android/app/src/main/java/com/kodosi/mobile/runtime/NativeRuntime.kt",
            "README.md", "docs/GETTING_STARTED.md", "docs/ARCHITECTURE.md",
        ),
        (),
        None,
        "rust",
    ),
    ("rust-viewer-test", ("runtime/src/talk/**", "runtime/src/runtime/talk.rs", "runtime/crates/kodosi-ffi-c/src/talk.rs"), (), None, "rust"),
    ("rust-viewer-lint", ("runtime/Cargo.toml", "runtime/crates/kodosi-ffi-c/**"), ("runtime/src/**",), None, "rust"),
    ("windows-rust-lint", ("scripts/windows-cross.Dockerfile",), ("runtime/**", "screen/**"), None, "rust"),
    ("ios-rust-lint", (), ("runtime/**",), "Darwin", "rust"),
    ("android-rust-lint", (), ("runtime/**",), None, "rust"),
    ("documents-check", ("documents/**", *RUST_TOOLING, *BUN_TOOLING), (), None, "libs"),
    ("documents-app-check", ("documents/app/**",), ("documents/views/**",), None, "libs"),
    ("notes-check", ("notes/**", *RUST_TOOLING, *BUN_TOOLING), (), None, "libs"),
    ("browser-check", ("browser/**", *RUST_TOOLING), (), None, "libs"),
    ("stream-check", ("stream/**", *RUST_TOOLING), (), None, "libs"),
    ("screen-check", ("screen/**", *RUST_TOOLING), (), None, "libs"),
    ("backend-check", ("backend/**", "protocol/backend-api.json", "protocol/terminal-connections.json", "protocol/crypto-domains.json"), (), None, "backend"),
    ("sign-in-check", ("sign-in/**", *BUN_TOOLING), (), None, "backend"),
    ("mac-check", ("clients/macos/**", "clients/apple/**", *APPLE_SHARED, RUNTIME_LIB, VIEWS, *DESKTOP_BINS, *SHARED_CLIENT), (), "Darwin", "mac"),
    ("ios-check", ("clients/ios/**", "clients/talk/**"), ("TalkModels.lock", "scripts/fetch-talk-models.py"), "Darwin", "ios"),
    ("ios-build-check", ("clients/apple/**", *APPLE_SHARED), (RUNTIME_LIB, VIEWS, *SHARED_CLIENT), "Darwin", "ios"),
    ("mac-ghostty-test", ("terminal/ghostty/Package.swift", "terminal/ghostty/Sources/**", "terminal/ghostty/Tests/**", "terminal/ghostty/Vendor/GhosttyKit.xcframework/**"), (), "Darwin", "mac"),
    ("android-check", ("clients/android/**", "terminal/ghostty/Vendor/GhosttyVt/android-arm64/**"), (VIEWS, *TALK_MODELS, *SHARED_CLIENT), None, "android"),
    ("linux-check", ("clients/qt/**", "terminal/ghostty/Vendor/GhosttyVt/linux-x86_64/**"), (RUNTIME_LIB, VIEWS, *DESKTOP_BINS, *SHARED_CLIENT), "Linux", "remote"),
    ("windows-check", ("clients/qt/**", "terminal/ghostty/Vendor/GhosttyVt/windows-*/**", "terminal/conpty/**", "scripts/windows-env.sh"), (RUNTIME_LIB, VIEWS, *DESKTOP_BINS, *SHARED_CLIENT), "Windows", "remote"),
]

CHECK_META = {recipe: (direct, extra, system, lane) for recipe, direct, extra, system, lane in CHECKS}
RUNTIME_LINKING = frozenset({"mac-check", "ios-check", "ios-build-check", "android-check", "linux-check", "windows-check"})
RUNTIME_CACHE = ("runtime/**", "protocol/**", "documents/**", "notes/**", "browser/**", "stream/**", "screen/**")
TEST_ONLY = ("**/tests.rs", "**/*_tests.rs", "**/tests/**", "**/*.test.ts", "**/*.test.tsx")
ANDROID_LINT_PATTERNS = (
    "clients/android/app/src/main/res/**",
    "clients/android/app/src/main/AndroidManifest.xml",
    "clients/android/*.gradle.kts",
    "clients/android/app/build.gradle.kts",
    "clients/android/gradle/**",
    "clients/android/app/src/main/cpp/**",
)
APPLE_RELEASE = (
    "clients/apple/scripts/apple-platform.sh", "clients/apple/scripts/build-runtime-library.sh",
    "clients/apple/scripts/install-notices.py", "clients/apple/scripts/verify-final-ghostty-image.sh",
    "clients/apple/scripts/verify-ghostty-link-provenance.py", "clients/apple/scripts/verify-kodosi-checkout.sh",
    "clients/apple/Notices/**", "terminal/ghostty/Vendor/GhosttyKit.xcframework/**",
    "terminal/ghostty/Vendor/symbols/**", RUNTIME_LIB,
)
RELEASE_BUILDS = (
    ("mac-release-build", ("clients/macos/project.yml", "clients/macos/Config/**", "clients/macos/scripts/build/**", *APPLE_RELEASE, *DESKTOP_BINS)),
    ("ios-device-build", ("clients/ios/project.yml", "clients/ios/Config/**", *APPLE_RELEASE)),
    ("android-release-build", ("clients/android/app/src/main/keepRules/**", "clients/android/app/src/main/cpp/**", "clients/android/app/src/main/java/com/kodosi/mobile/runtime/**", "clients/android/app/src/main/java/com/kodosi/mobile/sessions/TerminalKernel.kt", "runtime/crates/kodosi-os/src/secrets/android.rs", "clients/android/*.gradle.kts", "clients/android/app/build.gradle.kts", "clients/android/gradle.properties", "clients/android/gradle/**")),
)

ERROR_RE = re.compile(
    r"(?:^error(?:\[E\d+\])?:|:\d+(?::\d+)?: (?:fatal )?error:|^e: |\* What went wrong:|"
    r"error TS\d+:|CMake Error|error CS\d+:|clippy::|\bFAILED\b|^failed |^\s*Failed\b|Failed!|\[FAIL\]|"
    r"Assert\.[^\s]+ Failure|\(fail\)|Testing failed:|✘\s+Test|test result: FAILED|"
    r"panicked at|Diff in |misses texts|missing translation|Run just |BUILD FAILED|TEST FAILED|"
    r"Task :[^\s]+ FAILED|AssertionError|FAILURE:|fatal error:|Undefined symbols|ld: error|"
    r"FAIL:|serious violation|Format check failed|violation:|ktlint)"
)
WARNING_RE = re.compile(r"(?:^warning:|:\d+(?::\d+)?: warning:)", re.IGNORECASE)
CARGO_WARNING_RE = re.compile(r"^warning: `[^`]+` \([^)]+\) generated \d+ warning", re.MULTILINE)
SSH_UNREACHABLE_RE = re.compile(
    r"ssh: connect to host .* (?:Network is unreachable|No route to host|Operation timed out|Connection refused|Connection timed out)|Could not resolve hostname",
    re.IGNORECASE,
)
MAX_ERROR_LINES = 40

_ACTIVE_PROCS_LOCK = threading.Lock()
_ACTIVE_PROCS: set[subprocess.Popen[bytes]] = set()


def git(*arguments: str) -> str:
    result = subprocess.run(["git", *arguments], cwd=ROOT, check=False, capture_output=True, encoding="utf-8", errors="replace")
    if result.returncode != 0:
        raise SystemExit(f"git {' '.join(arguments)} failed: {result.stderr.strip()}")
    return result.stdout.strip()


@functools.cache
def base() -> str:
    for ref in ("origin/main", "main"):
        found = subprocess.run(["git", "merge-base", "HEAD", ref], cwd=ROOT, check=False, capture_output=True, encoding="utf-8")
        if found.returncode == 0:
            return found.stdout.strip()
    raise SystemExit("Cannot find merge-base against origin/main or main.")


def changed_files() -> list[str]:
    diff = git("diff", "--name-only", "--no-renames", base()).splitlines()
    untracked = git("ls-files", "--others", "--exclude-standard").splitlines()
    return sorted({*diff, *untracked})


@functools.cache
def has_computer(recipe: str) -> bool:
    named = subprocess.run(["git", "config", "--get", f"kodosi.{recipe}"], cwd=ROOT, check=False, capture_output=True)
    return bool(named.stdout.strip())


@functools.cache
def _glob_re(pattern: str) -> re.Pattern[str]:
    expr = re.escape(pattern).replace(r"\*\*/", "(?:.*/)?").replace(r"\*\*", ".*").replace(r"\*", "[^/]*")
    return re.compile(f"^(?:{expr})$")


def touches(patterns: Iterable[str], names: list[str]) -> bool:
    return any(_glob_re(p).match(name) is not None for p in patterns for name in names)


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


def has_rust_warnings(text: str) -> bool:
    return CARGO_WARNING_RE.search(text) is not None


def chosen(names: list[str], *, all_platforms: bool = False) -> tuple[list[str], list[str]]:
    here: list[str] = []
    elsewhere: list[str] = []
    for recipe, direct, extra, system, _ in CHECKS:
        patterns = direct + extra if all_platforms else direct
        if not patterns or not touches(patterns, names):
            continue
        target = here if system in (None, SYSTEM) or has_computer(recipe) else elsewhere
        if recipe not in target:
            target.append(recipe)
    for recipe in _mobile_rust_lints(names):
        if recipe not in here:
            here.append(recipe)
    if "ios-check" in here and "ios-build-check" in here:
        here.remove("ios-build-check")
    if "rust-viewer-test" in here and "rust-viewer-lint" in here:
        here.remove("rust-viewer-lint")
    return here, elsewhere


def release_builds(names: list[str]) -> list[str]:
    return [recipe for recipe, patterns in RELEASE_BUILDS if touches(patterns, names)]


def cache_path() -> Path:
    return Path(git("rev-parse", "--path-format=absolute", "--git-dir")) / "kodosi-check-cache.json"


def load_cache() -> dict[str, str]:
    path = cache_path()
    if not path.is_file():
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except Exception:
        return {}


def save_cache_entry(recipe: str, digest: str) -> None:
    path = cache_path()
    with file_lock(path.with_suffix(".lock")):
        data = load_cache()
        data[recipe] = digest
        tmp = path.with_suffix(f".tmp.{os.getpid()}")
        tmp.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        os.replace(tmp, path)


def fingerprint(recipe: str, names: list[str]) -> str:
    hasher = hashlib.sha256()
    hasher.update(f"v4\0{recipe}\0{base()}\0".encode())
    meta = CHECK_META.get(recipe)
    patterns = (meta[0] + meta[1]) if meta else ()
    relevant = [name for name in names if name.startswith(EVERY_CHECK) or not patterns or touches(patterns, [name])]
    if recipe in RUNTIME_LINKING or recipe.endswith("-rust-lint"):
        for name in names:
            if touches(RUNTIME_CACHE, [name]) and not touches(TEST_ONLY, [name]):
                relevant.append(name)
    for name in sorted(set(relevant)):
        hasher.update(name.encode("utf-8") + b"\0")
        file_path = ROOT / name
        hasher.update(hashlib.sha256(file_path.read_bytes()).digest() if file_path.is_file() else b"<deleted>")
        hasher.update(b"\0")
    return hasher.hexdigest()[:24]


def check_env(names: list[str] | None = None) -> dict[str, str]:
    env = os.environ.copy()
    env.setdefault("SCCACHE_ALLOW_INCREMENTAL", "1")
    if SYSTEM == "Darwin" and "MACOSX_DEPLOYMENT_TARGET" not in env:
        target_file = ROOT / "clients/macos/Config/macOSDeploymentTarget"
        if target_file.is_file():
            env["MACOSX_DEPLOYMENT_TARGET"] = target_file.read_text(encoding="utf-8").strip()
    if names is not None and not env.get("CI") and "KODOSI_ANDROID_LINT" not in env:
        env["KODOSI_ANDROID_LINT"] = "1" if touches(ANDROID_LINT_PATTERNS, names) else "0"
    return env


def log_dir() -> Path:
    repo_id = hashlib.sha256(str(ROOT.resolve()).encode()).hexdigest()[:12]
    base_tmp = Path("/tmp") if Path("/tmp").is_dir() else Path(tempfile.gettempdir())
    directory = base_tmp / "kodosi-check" / repo_id
    directory.mkdir(parents=True, exist_ok=True)
    return directory


def extract_diagnostics(text: str, limit: int = MAX_ERROR_LINES) -> list[str]:
    lines = text.splitlines()
    picked: list[str] = []
    seen: set[int] = set()
    for pattern, before, after in ((ERROR_RE, 1, 3), (WARNING_RE, 0, 2)):
        for idx, line in enumerate(lines):
            if pattern.search(line):
                for near in range(max(0, idx - before), min(len(lines), idx + after)):
                    if near not in seen:
                        seen.add(near)
                        picked.append(lines[near])
                        if len(picked) >= limit:
                            return picked
    return picked or [line for line in lines[-20:] if line.strip()][:limit]


def _lane_of(recipe: str) -> str:
    meta = CHECK_META.get(recipe)
    return meta[3] if meta else "libs"


def is_remote_run(recipe: str) -> bool:
    return _lane_of(recipe) == "remote" and has_computer(recipe)


def _terminate_active_procs() -> None:
    with _ACTIVE_PROCS_LOCK:
        procs = list(_ACTIVE_PROCS)
    terminate_tree(procs)
    if hasattr(os, "killpg") and os.getpgrp() == os.getpid():
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        try:
            os.killpg(0, signal.SIGTERM)
        except OSError:
            pass


def _install_signal_handlers() -> None:
    def handle(signum: int, _frame: object) -> None:
        for sig in (signal.SIGINT, signal.SIGTERM):
            signal.signal(sig, signal.SIG_IGN)
        _terminate_active_procs()
        sys.exit(128 + signum)

    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, handle)
    if hasattr(signal, "SIGHUP"):
        signal.signal(signal.SIGHUP, handle)


def run_recipe(recipe: str, *, verbose: bool, env: dict[str, str]) -> tuple[str, int, float, Path]:
    started = time.monotonic()
    log_file = log_dir() / f"{recipe}.log"
    lane = _lane_of(recipe)
    if lane in ("fast", "remote", "libs") or is_remote_run(recipe):
        command = ["just", recipe]
    else:
        command = [sys.executable, "scripts/worktree.py", "turn", "--lane", lane, "just", recipe]

    kwargs: dict[str, object] = {"cwd": ROOT, "env": env}

    if verbose:
        print(f"\n== just {recipe}", flush=True)
        proc = subprocess.Popen(command, **kwargs)
    else:
        fh = log_file.open("wb")
        proc = subprocess.Popen(command, stdout=fh, stderr=subprocess.STDOUT, **kwargs)
    with _ACTIVE_PROCS_LOCK:
        _ACTIVE_PROCS.add(proc)
    try:
        rc = proc.wait()
    finally:
        with _ACTIVE_PROCS_LOCK:
            _ACTIVE_PROCS.discard(proc)
        if not verbose:
            fh.close()
    return recipe, rc, time.monotonic() - started, log_file


def main() -> None:
    _install_signal_handlers()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="name the checks and run none")
    parser.add_argument("--all-platforms", action="store_true", help="include cross-platform lints and mobile/remote fan-out")
    parser.add_argument("--no-cache", "--fresh", action="store_true", help="ignore cached passing checks")
    parser.add_argument("--verbose", "-v", action="store_true", help="stream raw check output")
    parser.add_argument("--fail-fast", action="store_true", help="stop scheduling new checks after the first failure")
    parser.add_argument("--only", nargs="+", help="run only the named check recipe(s)")
    arguments = parser.parse_args()

    names = changed_files()
    here, elsewhere = chosen(names, all_platforms=arguments.all_platforms or bool(os.environ.get("CI")))
    if arguments.only:
        here, elsewhere = arguments.only, []
    releases = release_builds(names)
    cache = {} if arguments.no_cache else load_cache()
    fingerprints = {recipe: fingerprint(recipe, names) for recipe in here}

    if here or elsewhere:
        summary = [f"{r} (cached)" if cache.get(r) == fingerprints[r] else r for r in here]
        print("Checks: " + (", ".join(summary) or "none on this computer"))
    else:
        print("No check covers the files that this branch changed.")
    if elsewhere:
        print(f"Not on this computer: {', '.join(elsewhere)}.")
    if releases:
        print(f"Release builds to verify manually: {', '.join(releases)}.")
    if arguments.list or not here:
        return

    env = check_env(names)
    to_run = []
    for recipe in here:
        if not arguments.no_cache and cache.get(recipe) == fingerprints[recipe]:
            print(f"SKIP {recipe} (cached)", flush=True)
        else:
            to_run.append(recipe)
    if not to_run:
        print("All checks cached and clean.")
        return

    failures: list[tuple[str, float, Path]] = []
    warnings: list[tuple[str, float, Path]] = []
    passed: list[str] = []
    skipped_remote: list[str] = []
    lock = threading.Lock()
    stop = threading.Event()
    t0 = time.monotonic()
    strict_translations = bool(env.get("CI") or env.get("KODOSI_STRICT_TRANSLATIONS") == "1" or arguments.only)

    def record(recipe: str, rc: int, elapsed: float, log_file: Path) -> None:
        with lock:
            if rc == 0:
                if (
                    _lane_of(recipe) in ("rust", "libs")
                    and not arguments.verbose
                    and log_file.is_file()
                    and has_rust_warnings(log_file.read_text(encoding="utf-8", errors="replace"))
                ):
                    failures.append((recipe, elapsed, log_file))
                    print(f"FAIL {recipe} (Rust warnings, {elapsed:.1f}s)  log: {log_file}", flush=True)
                    if arguments.fail_fast:
                        stop.set()
                    return
                passed.append(recipe)
                # Cache only when inputs did not change mid-run (prevents caching unchecked edits).
                if fingerprint(recipe, names) == fingerprints[recipe]:
                    cache[recipe] = fingerprints[recipe]
                    save_cache_entry(recipe, fingerprints[recipe])
                print(f"PASS {recipe} ({elapsed:.1f}s)", flush=True)
            elif recipe == "translations-check" and not strict_translations:
                warnings.append((recipe, elapsed, log_file))
                count = len([ln for ln in log_file.read_text(encoding="utf-8", errors="replace").splitlines() if ln.strip()]) if log_file.is_file() else 0
                print(f"WARN {recipe} ({count} lines, advisory locally; enforced in CI, {elapsed:.1f}s)  log: {log_file}", flush=True)
            elif is_remote_run(recipe) and rc == 75:
                skipped_remote.append(recipe)
                print(f"SKIP {recipe} (remote host busy, {elapsed:.1f}s)", flush=True)
            elif is_remote_run(recipe) and rc == 255 and log_file.is_file() and SSH_UNREACHABLE_RE.search(log_file.read_text(encoding="utf-8", errors="replace")):
                skipped_remote.append(recipe)
                print(f"SKIP {recipe} (remote host unreachable, {elapsed:.1f}s)", flush=True)
            else:
                failures.append((recipe, elapsed, log_file))
                print(f"FAIL {recipe} ({elapsed:.1f}s)  log: {log_file}", flush=True)
                if arguments.fail_fast:
                    stop.set()

    # Group checks into independent parallel streams: fast/remote each get their own task;
    # local toolchains run in parallel across lanes and sequentially within each lane.
    groups: list[list[str]] = []
    by_lane: dict[str, list[str]] = {}
    for recipe in to_run:
        lane = _lane_of(recipe)
        if lane == "fast" or is_remote_run(recipe):
            groups.append([recipe])
        else:
            by_lane.setdefault(lane, []).append(recipe)
    groups.extend(by_lane.values())

    def run_group(recipes: list[str]) -> None:
        for recipe in recipes:
            if stop.is_set():
                return
            record(*run_recipe(recipe, verbose=arguments.verbose, env=env))

    workers = 1 if arguments.verbose else min(len(groups), max(4, (os.cpu_count() or 4) // 2))
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        futs = [pool.submit(run_group, group) for group in groups]
        for fut in concurrent.futures.as_completed(futs):
            fut.result()

    total = time.monotonic() - t0
    if failures:
        if not arguments.verbose:
            for recipe, _, log_file in failures:
                print(f"\n--- {recipe} ({log_file}) ---")
                if log_file.is_file():
                    for line in extract_diagnostics(log_file.read_text(encoding="utf-8", errors="replace")):
                        print(line)
        print(f"\nFailed ({len(failures)}/{len(to_run)}) in {total:.1f}s: {', '.join(r for r, _, _ in failures)}")
        sys.exit(1)

    notes = []
    if warnings:
        notes.append(f"{len(warnings)} advisory")
    if skipped_remote:
        notes.append(f"{len(skipped_remote)} skipped remote")
    extra = f", {', '.join(notes)}" if notes else ""
    print(f"Passed ({len(passed)} ran, {len(here) - len(to_run)} cached{extra}) in {total:.1f}s.")


if __name__ == "__main__":
    main()
