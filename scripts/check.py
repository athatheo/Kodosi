#!/usr/bin/env python3
"""Run the checks that cover the files this branch changed.

Fast checks run first in parallel without taking the heavy local lock.
Remote Linux/Windows checks run in parallel in the background without holding the local lock.
Passing checks are cached by content hash in <git-dir>/kodosi-check-cache.json so re-runs skip
unchanged checks. Output is compact by default; full logs live under /tmp/kodosi-check/."""

from __future__ import annotations

import argparse
import concurrent.futures
import functools
import hashlib
import itertools
import json
import os
import platform
import posixpath
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
from collections.abc import Iterable, Iterator
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from worktree import file_lock

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github/workflows"
SYSTEM = platform.system()
EVERY_CHECK = ("justfile", "scripts/worktree.py", ".github/workflows/")
PULL_REQUEST_ONLY = (
    "rust-viewer-test",
    "ghostty-check",
    "rust-dependency-check",
    "rust-advisories-check",
    "bun-advisories-check",
    "documents-app-check",
)

SHARED_CLIENT_FILES = ("clients/icons/**", "clients/fonts/**")
APPLE_FILES = (
    "terminal/ghostty/Package.swift",
    "terminal/ghostty/Sources/**",
    "terminal/ghostty/Vendor/GhosttyKit.xcframework/**",
    "clients/.swiftlint.yml",
    "clients/.swiftformat",
)
RUNTIME_LIBRARY = "scripts/build-runtime-library.py"
VIEWS = "scripts/build-views.py"
TALK_MODELS = ("TalkModels.lock", "scripts/fetch-talk-models.py", "clients/talk/**")
DESKTOP_PROGRAMS = ("AgentBrowser.lock", "scripts/build-agent-browser.py", "screen/build/**")

# Instant / read-only checks that never need the heavy local turn lock.
FAST_CHECKS = frozenset({
    "translations-check",
    "ghostty-check",
    "scripts-test",
    "rust-format-check",
    "rust-dependency-check",
    "rust-advisories-check",
    "bun-advisories-check",
})

# Scoped resource lanes: unrelated toolchains never block each other across worktrees.
CHECK_LANES = {
    "rust-check": "rust",
    "rust-viewer-lint": "rust",
    "rust-viewer-test": "rust",
    "ios-rust-lint": "rust",
    "android-rust-lint": "rust",
    "windows-rust-lint": "rust",
    "documents-app-check": "rust",
    "mac-check": "apple",
    "ios-check": "apple",
    "ios-build-check": "apple",
    "mac-ghostty-test": "apple",
    "android-check": "android",
    "backend-check": "backend",
    "sign-in-check": "backend",
}

# Checks that execute on remote machines over SSH and manage their own remote locks.
REMOTE_CHECKS = frozenset({"linux-check", "windows-check"})

# Client app checks link the Rust runtime/views; include those changed files in their pass-cache key.
RUNTIME_LINKING_CHECKS = frozenset({"mac-check", "ios-check", "ios-build-check", "android-check", "linux-check", "windows-check"})
RUNTIME_CACHE_PATTERNS = ("runtime/**", "protocol/**", "documents/**", "notes/**", "browser/**", "stream/**", "screen/**")
TEST_ONLY_PATTERNS = ("**/tests.rs", "**/*_tests.rs", "**/tests/**", "**/*.test.ts", "**/*.test.tsx")
ANDROID_LINT_PATTERNS = (
    "clients/android/app/src/main/res/**",
    "clients/android/app/src/main/AndroidManifest.xml",
    "clients/android/*.gradle.kts",
    "clients/android/app/build.gradle.kts",
    "clients/android/gradle/**",
    "clients/android/app/src/main/cpp/**",
)

# (recipe, direct_patterns, all_platforms_extra_patterns, system)
APP_CHECKS: list[tuple[str, list[str], list[str], str | None]] = [
    (
        "ghostty-check",
        ["terminal/ghostty/**", "Ghostty.lock"],
        [],
        None,
    ),
    (
        "rust-dependency-check",
        [
            "**/Cargo.lock",
            "deny.toml",
            "clients/qt/packaging/licenses/**",
            "clients/qt/scripts/release/generate-rust-license-inventory.py",
        ],
        ["**/Cargo.toml"],
        None,
    ),
    (
        "documents-app-check",
        ["documents/app/**"],
        ["documents/views/**"],
        None,
    ),
    (
        "mac-check",
        [
            "clients/macos/**",
            "clients/apple/**",
            *APPLE_FILES,
            RUNTIME_LIBRARY,
            VIEWS,
            *DESKTOP_PROGRAMS,
            *SHARED_CLIENT_FILES,
        ],
        [],
        "Darwin",
    ),
    (
        "ios-check",
        [
            "clients/ios/**",
            "clients/talk/**",
        ],
        ["TalkModels.lock", "scripts/fetch-talk-models.py"],
        "Darwin",
    ),
    (
        "ios-build-check",
        [],
        [
            "clients/apple/**",
            *APPLE_FILES,
            RUNTIME_LIBRARY,
            VIEWS,
            *SHARED_CLIENT_FILES,
        ],
        "Darwin",
    ),
    (
        "android-check",
        [
            "clients/android/**",
            "terminal/ghostty/Vendor/GhosttyVt/android-arm64/**",
        ],
        [
            VIEWS,
            *TALK_MODELS,
            *SHARED_CLIENT_FILES,
        ],
        None,
    ),
    (
        "linux-check",
        [
            "clients/qt/**",
            "terminal/ghostty/Vendor/GhosttyVt/linux-x86_64/**",
        ],
        [
            RUNTIME_LIBRARY,
            VIEWS,
            *DESKTOP_PROGRAMS,
            *SHARED_CLIENT_FILES,
        ],
        "Linux",
    ),
    (
        "windows-check",
        [
            "clients/qt/**",
            "terminal/ghostty/Vendor/GhosttyVt/windows-*/**",
            "terminal/conpty/**",
            "scripts/windows-env.sh",
        ],
        [
            RUNTIME_LIBRARY,
            VIEWS,
            *DESKTOP_PROGRAMS,
            *SHARED_CLIENT_FILES,
        ],
        "Windows",
    ),
    ("windows-rust-lint", ["scripts/windows-cross.Dockerfile"], [], None),
    (
        "rust-viewer-test",
        ["runtime/src/talk/**", "runtime/src/runtime/talk.rs", "runtime/crates/kodosi-ffi-c/src/talk.rs"],
        [],
        None,
    ),
    (
        "mac-ghostty-test",
        ["terminal/ghostty/Package.swift", "terminal/ghostty/Sources/**", "terminal/ghostty/Tests/**", "terminal/ghostty/Vendor/GhosttyKit.xcframework/**"],
        [],
        "Darwin",
    ),
    (
        "scripts-test",
        [
            "scripts/generate-update-site.py",
            "scripts/appinstaller-worker.js",
            "scripts/generate-engine-feed.py",
            "scripts/check.py",
            "scripts/fix.py",
            "scripts/worktree.py",
            "scripts/tests/**",
        ],
        [],
        None,
    ),
]

APPLE_RELEASE = (
    "clients/apple/scripts/apple-platform.sh",
    "clients/apple/scripts/build-runtime-library.sh",
    "clients/apple/scripts/install-notices.py",
    "clients/apple/scripts/verify-final-ghostty-image.sh",
    "clients/apple/scripts/verify-ghostty-link-provenance.py",
    "clients/apple/scripts/verify-kodosi-checkout.sh",
    "clients/apple/Notices/**",
    "terminal/ghostty/Vendor/GhosttyKit.xcframework/**",
    "terminal/ghostty/Vendor/symbols/**",
    RUNTIME_LIBRARY,
)
RELEASE_BUILDS: list[tuple[str, list[str]]] = [
    (
        "mac-release-build",
        [
            "clients/macos/project.yml",
            "clients/macos/Config/**",
            "clients/macos/scripts/build/**",
            *APPLE_RELEASE,
            *DESKTOP_PROGRAMS,
        ],
    ),
    ("ios-device-build", ["clients/ios/project.yml", "clients/ios/Config/**", *APPLE_RELEASE]),
    (
        "android-release-build",
        [
            "clients/android/app/src/main/keepRules/**",
            "clients/android/app/src/main/cpp/**",
            "clients/android/app/src/main/java/com/kodosi/mobile/runtime/**",
            "clients/android/app/src/main/java/com/kodosi/mobile/sessions/TerminalKernel.kt",
            "runtime/crates/kodosi-os/src/secrets/android.rs",
            "clients/android/*.gradle.kts",
            "clients/android/app/build.gradle.kts",
            "clients/android/gradle.properties",
            "clients/android/gradle/**",
        ],
    ),
]

SYSTEMS = {
    "Darwin": {"target_os": "macos", "target_family": "unix", "target_vendor": "apple"},
    "Linux": {"target_os": "linux", "target_family": "unix", "target_vendor": "unknown"},
    "Windows": {"target_os": "windows", "target_family": "windows", "target_vendor": "pc"},
    "iOS": {"target_os": "ios", "target_family": "unix", "target_vendor": "apple"},
    "Android": {"target_os": "android", "target_family": "unix", "target_vendor": "unknown"},
}
Build = tuple[str, dict[str, str], dict[str, bool], str | None, str]
PLATFORM_BUILDS: list[Build] = [
    ("windows-rust-lint", SYSTEMS["Windows"], {'feature = "host"': True}, None, "runtime"),
    ("ios-rust-lint", SYSTEMS["iOS"], {"test": False, 'feature = "host"': False}, "Darwin", "viewer"),
    ("android-rust-lint", SYSTEMS["Android"], {"test": False, 'feature = "host"': False}, None, "viewer"),
    ("mac-check", SYSTEMS["Darwin"], {"test": False, 'feature = "host"': True}, "Darwin", "host"),
    ("mac-check", SYSTEMS["Darwin"], {"test": False}, "Darwin", "screen"),
    ("linux-check", SYSTEMS["Linux"], {"test": False, 'feature = "host"': True}, "Linux", "host"),
    ("linux-check", SYSTEMS["Linux"], {"test": False}, "Linux", "screen"),
    ("windows-check", SYSTEMS["Windows"], {"test": False}, "Windows", "screen without the runtime"),
]
GATE = re.compile(r"cfg(?:_attr)?\(")
TOKEN = re.compile(r'\w+|"[^"]*"|[(),=]')
MODULE = re.compile(r'\)\]\s*(?:#\[path = "([^"]+)"\]\s*)?(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;')

ERROR_RE = re.compile(
    r"(?:^error(?:\[E\d+\])?:|:\d+(?::\d+)?: (?:fatal )?error:|^e: |\* What went wrong:|"
    r"error TS\d+:|CMake Error|error CS\d+:|clippy::|\bFAILED\b|✘\s+Test|test result: FAILED|"
    r"panicked at|Diff in |misses texts|missing translation|Run just |BUILD FAILED|TEST FAILED|"
    r"Task :[^\s]+ FAILED|AssertionError|FAILURE:|fatal error:|Undefined symbols|ld: error|"
    r"FAIL:|serious violation|Format check failed|violation:|ktlint)",
    re.IGNORECASE,
)
WARNING_RE = re.compile(r"(?:^warning:|:\d+(?::\d+)?: warning:)", re.IGNORECASE)
SSH_UNREACHABLE_RE = re.compile(
    r"ssh: connect to host .* (?:Network is unreachable|No route to host|Operation timed out|Connection refused|Connection timed out)|Could not resolve hostname",
    re.IGNORECASE,
)
MAX_ERROR_LINES = 40


def git(*arguments: str) -> str:
    result = subprocess.run(
        ["git", *arguments], cwd=ROOT, check=False, capture_output=True, encoding="utf-8", errors="replace"
    )
    if result.returncode != 0:
        raise SystemExit(f"git {' '.join(arguments)} failed: {result.stderr.strip()}")
    return result.stdout.strip()


@functools.cache
def base() -> str:
    for main in ("origin/main", "main"):
        found = subprocess.run(
            ["git", "merge-base", "HEAD", main], cwd=ROOT, check=False, capture_output=True, encoding="utf-8"
        )
        if found.returncode == 0:
            return found.stdout.strip()
    raise SystemExit("Cannot find where this branch left main: there is no origin/main and no main.")


def untracked(*paths: str) -> list[str]:
    return git("ls-files", "--others", "--exclude-standard", "--", *paths).splitlines()


def changed_files() -> list[str]:
    return sorted({*git("diff", "--name-only", "--no-renames", base()).splitlines(), *untracked()})


def gates(text: str) -> Iterator[tuple[tuple, int]]:
    for found in GATE.finditer(text):
        tokens = [(token.group(), token.end()) for token in TOKEN.finditer(text, found.end(), found.end() + 600)]

        def expression(at: int) -> tuple[tuple, int]:
            name, at = tokens[at][0], at + 1
            if tokens[at][0] == "(":
                parts, at = [], at + 1
                while tokens[at][0] != ")":
                    part, at = expression(at)
                    parts.append(part)
                    at += tokens[at][0] == ","
                return (name, parts), at + 1
            if tokens[at][0] == "=":
                return (name, tokens[at + 1][0].strip('"')), at + 2
            return (name, None), at

        try:
            gate, after = expression(0)
        except IndexError:
            continue
        yield gate, tokens[after - 1][1]


def question(gate: tuple) -> str:
    name, value = gate
    return name if value is None else f'{name} = "{value}"'


def questions(gate: tuple) -> set[str]:
    return set().union(*map(questions, gate[1])) if isinstance(gate[1], list) else {question(gate)}


def has(gate: tuple, system: dict[str, str], answers: dict[str, bool]) -> bool:
    name, rest = gate
    if isinstance(rest, list):
        values = [has(part, system, answers) for part in rest]
        return not all(values) if name == "not" else any(values) if name == "any" else all(values)
    if rest is None and name in ("unix", "windows"):
        return system["target_family"] == name
    return system[name] == rest if name in system else answers[question(gate)]


def needed(gate: tuple, builds: Iterable[Build], whole_module: bool = False) -> set[str]:
    asked = sorted(questions(gate))
    checks = set()
    for check, system, fixed, _, _ in builds:
        for values in itertools.product((False, True), repeat=len(asked)):
            answers = dict(zip(asked, values))
            if any(answers.get(name, answer) != answer for name, answer in fixed.items()):
                continue
            theirs, ours = has(gate, system, answers), has(gate, SYSTEMS[SYSTEM], answers)
            if theirs and not ours if whole_module else theirs != ours:
                checks.add(check)
    return checks


@functools.cache
def manifest(folder: str) -> dict:
    return tomllib.loads((ROOT / folder / "Cargo.toml").read_text(encoding="utf-8"))


def workspace_of(folder: str) -> str:
    for candidate in (Path(folder), *Path(folder).parents):
        if (ROOT / candidate / "Cargo.toml").is_file() and "workspace" in manifest(candidate.as_posix()):
            return candidate.as_posix()
    return folder


def local_crates(roots: Iterable[str], *, optional: bool, tests: bool) -> set[str]:
    kinds = ("dependencies", "build-dependencies", *(("dev-dependencies",) if tests else ()))
    found: set[str] = set()
    waiting = list(roots)
    while waiting:
        folder = waiting.pop()
        if folder in found:
            continue
        found.add(folder)
        crate = manifest(folder)
        for table in (crate, *crate.get("target", {}).values()):
            for kind in kinds:
                for name, dependency in table.get(kind, {}).items():
                    if not isinstance(dependency, dict) or dependency.get("optional") and not optional:
                        continue
                    origin = folder
                    if dependency.get("workspace"):
                        origin = workspace_of(folder)
                        dependency = manifest(origin)["workspace"]["dependencies"][name]
                    if isinstance(dependency, dict) and "path" in dependency:
                        waiting.append(posixpath.normpath(posixpath.join(origin, dependency["path"])))
    return found


@functools.cache
def compiled() -> dict[str, set[str]]:
    members = [f"runtime/{member}" for member in manifest("runtime")["workspace"]["members"]]
    library = ["runtime", "runtime/crates/kodosi-ffi-c"]
    runtime = local_crates(["runtime", *members], optional=True, tests=True)
    screen = local_crates(["screen/crates/helper"], optional=False, tests=False)
    return {
        "runtime": runtime,
        "viewer": local_crates(library, optional=False, tests=False),
        "host": local_crates(library, optional=True, tests=False),
        "screen": screen,
        "screen without the runtime": screen - runtime,
    }


def crate_of(name: str) -> str | None:
    crates = [crate for crate in set().union(*compiled().values()) if name.startswith(f"{crate}/")]
    return max(crates, key=len, default=None)


def builds_of(name: str) -> list[Build]:
    crate = crate_of(name)
    return [build for build in PLATFORM_BUILDS if crate in compiled()[build[4]]]


def gated_modules() -> list[tuple[str, tuple]]:
    gated = []
    for name in git("ls-files", "--", *set().union(*compiled().values())).splitlines():
        source = ROOT / name
        if not name.endswith(".rs") or not source.is_file():
            continue
        folder = Path(name).parent
        children = folder if Path(name).name in ("mod.rs", "lib.rs", "main.rs") else Path(name).with_suffix("")
        text = source.read_text(encoding="utf-8")
        for gate, after in gates(text):
            if module := MODULE.match(text, after):
                path, child = module.groups()
                gated.append(((folder / path).as_posix() if path else (children / child).as_posix(), gate))
    return gated


def platform_checks(names: list[str], *, cross_platform: bool = False) -> list[tuple[str, str | None]]:
    code = {name: builds for name in names if name.endswith((".rs", "Cargo.toml")) if (builds := builds_of(name))}
    if not code:
        return []
    checks: set[str] = set()
    viewer_crates = compiled()["viewer"]
    viewer_feature_gates = {'feature = "host"', 'feature = "talk"'}
    needs_viewer_lint = False
    for place, gate in gated_modules():
        for name, builds in code.items():
            if name in (place, f"{place}.rs") or name.startswith(f"{place}/"):
                if cross_platform:
                    checks |= needed(gate, builds, whole_module=True)
                if crate_of(name) in viewer_crates and questions(gate) & viewer_feature_gates:
                    needs_viewer_lint = True
    new = set(untracked(*code))
    crates: dict[str | None, list[str]] = {}
    for name in code:
        crates.setdefault(crate_of(name), []).append(name)
    for crate, files in crates.items():
        whole = [name for name in files if name in new or name.endswith("Cargo.toml")]
        texts = [git("diff", "--no-renames", "--function-context", base(), "--", *files)]
        texts += [(ROOT / name).read_text(encoding="utf-8") for name in whole if (ROOT / name).is_file()]
        for text in texts:
            for gate, _ in gates(text):
                if cross_platform:
                    checks |= needed(gate, code[files[0]])
                if crate in viewer_crates and questions(gate) & viewer_feature_gates:
                    needs_viewer_lint = True
    found = [(check, system) for check, _, _, system, _ in PLATFORM_BUILDS if check in checks]
    if needs_viewer_lint:
        found.append(("rust-viewer-lint", None))
    return list(dict.fromkeys(found))


def has_computer(recipe: str) -> bool:
    named = subprocess.run(["git", "config", "--get", f"kodosi.{recipe}"], cwd=ROOT, check=False, capture_output=True)
    return bool(named.stdout.strip())


def covers(pattern: str, name: str) -> bool:
    expression = re.escape(pattern).replace(r"\*\*/", "(?:.*/)?").replace(r"\*\*", ".*").replace(r"\*", "[^/]*")
    return re.fullmatch(expression, name) is not None


def touches(patterns: Iterable[str], names: list[str]) -> bool:
    return any(covers(pattern, name) for pattern in patterns for name in names)


def workflow_checks() -> list[tuple[str, list[str], str | None]]:
    checks = []
    for workflow in sorted(WORKFLOWS.glob("*.yml")):
        lines = workflow.read_text(encoding="utf-8").splitlines()
        recipes = [recipe for line in lines for recipe in re.findall(r"^\s*-?\s*run: just (.+)$", line)]
        patterns: list[str] = []
        for index, line in enumerate(lines):
            if line.strip() != "paths:" or not any("pull_request" in before for before in lines[:index]):
                continue
            for entry in lines[index + 1 :]:
                found = re.match(r"\s*-\s+['\"]?([^'\"]+)['\"]?\s*$", entry)
                if not found:
                    break
                patterns.append(found.group(1))
            break
        patterns = [pattern for pattern in patterns if not pattern.startswith(EVERY_CHECK)]
        if recipes and patterns:
            checks.extend(
                (name, patterns, None)
                for recipe in recipes
                for name in recipe.split()
                if name not in PULL_REQUEST_ONLY
            )
    if not checks:
        raise SystemExit("No workflow names the files of its checks; scripts/check.py cannot read them.")
    return checks


def recipe_patterns() -> dict[str, list[str]]:
    patterns_by_recipe: dict[str, list[str]] = {}
    for recipe, patterns, _ in workflow_checks():
        patterns_by_recipe.setdefault(recipe, []).extend(patterns)
    for recipe, direct, cross, _ in APP_CHECKS:
        patterns_by_recipe.setdefault(recipe, []).extend(direct + cross)
    return patterns_by_recipe


def chosen(names: list[str], *, all_platforms: bool = False) -> tuple[list[str], list[str]]:
    here: list[str] = []
    elsewhere: list[str] = []

    def add(recipe: str, system: str | None) -> None:
        target = here if system in (None, SYSTEM) or has_computer(recipe) else elsewhere
        if recipe not in target:
            target.append(recipe)

    for recipe, patterns, system in workflow_checks():
        if touches(patterns, names):
            add(recipe, system)
    for recipe, direct, cross, system in APP_CHECKS:
        patterns = direct + cross if all_platforms else direct
        if patterns and touches(patterns, names):
            add(recipe, system)
    for check, system in platform_checks(names, cross_platform=all_platforms):
        add(check, system)

    # Deduplicate subset checks when their superset is already running.
    if "ios-check" in here and "ios-build-check" in here:
        here.remove("ios-build-check")
    if "rust-viewer-test" in here and "rust-viewer-lint" in here:
        here.remove("rust-viewer-lint")

    def sort_key(recipe: str) -> tuple[int, int]:
        if recipe in FAST_CHECKS:
            return (0, 0 if recipe == "translations-check" else 1)
        if recipe in REMOTE_CHECKS and has_computer(recipe):
            return (1, 0)
        return (2, 0)

    here.sort(key=sort_key)
    return here, elsewhere


def release_builds(names: list[str]) -> list[str]:
    return [recipe for recipe, patterns in RELEASE_BUILDS if touches(patterns, names)]


def cache_path() -> Path:
    git_dir = Path(git("rev-parse", "--path-format=absolute", "--git-dir"))
    return git_dir / "kodosi-check-cache.json"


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


def fingerprint(recipe: str, names: list[str], patterns_map: dict[str, list[str]]) -> str:
    hasher = hashlib.sha256()
    hasher.update(f"v3\0{recipe}\0{base()}\0".encode())
    patterns = list(patterns_map.get(recipe, ()))
    relevant = [name for name in names if name.startswith(EVERY_CHECK) or not patterns or touches(patterns, [name])]
    if recipe in RUNTIME_LINKING_CHECKS or recipe.endswith("-rust-lint"):
        for name in names:
            if touches(RUNTIME_CACHE_PATTERNS, [name]) and not touches(TEST_ONLY_PATTERNS, [name]):
                relevant.append(name)
    for name in sorted(set(relevant)):
        hasher.update(name.encode("utf-8"))
        hasher.update(b"\0")
        file_path = ROOT / name
        if file_path.is_file():
            hasher.update(hashlib.sha256(file_path.read_bytes()).digest())
        else:
            hasher.update(b"<deleted>")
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
    # Pass 1: prioritize errors/failures so warnings never crowd out root errors.
    for idx, line in enumerate(lines):
        if ERROR_RE.search(line):
            for near in range(max(0, idx - 1), min(len(lines), idx + 3)):
                if near not in seen:
                    seen.add(near)
                    picked.append(lines[near])
                    if len(picked) >= limit:
                        return picked
    # Pass 2: fill remaining budget with warnings if any.
    for idx, line in enumerate(lines):
        if WARNING_RE.search(line):
            for near in range(idx, min(len(lines), idx + 2)):
                if near not in seen:
                    seen.add(near)
                    picked.append(lines[near])
                    if len(picked) >= limit:
                        return picked
    if not picked:
        picked = [line for line in lines[-20:] if line.strip()]
    return picked[:limit]


def is_remote_run(recipe: str) -> bool:
    return recipe in REMOTE_CHECKS and has_computer(recipe)


_ACTIVE_PROCS_LOCK = threading.Lock()
_ACTIVE_PROCS: set[subprocess.Popen[bytes]] = set()


def _terminate_active_procs() -> None:
    with _ACTIVE_PROCS_LOCK:
        procs = list(_ACTIVE_PROCS)
    for proc in procs:
        try:
            if sys.platform != "win32":
                os.killpg(proc.pid, signal.SIGTERM)
            else:
                proc.terminate()
        except OSError:
            pass
    deadline = time.monotonic() + 2.0
    for proc in procs:
        remaining = max(0.0, deadline - time.monotonic())
        try:
            proc.wait(timeout=remaining)
        except subprocess.TimeoutExpired:
            try:
                if sys.platform != "win32":
                    os.killpg(proc.pid, signal.SIGKILL)
                else:
                    proc.kill()
            except OSError:
                pass


def _install_signal_handlers() -> None:
    def handle(signum: int, _frame: object) -> None:
        _terminate_active_procs()
        sys.exit(128 + signum)

    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, handle)
    if hasattr(signal, "SIGHUP"):
        signal.signal(signal.SIGHUP, handle)


def run_recipe(recipe: str, *, verbose: bool, env: dict[str, str]) -> tuple[str, int, float, Path]:
    started = time.monotonic()
    log_file = log_dir() / f"{recipe}.log"
    lane = CHECK_LANES.get(recipe)
    if recipe in FAST_CHECKS or is_remote_run(recipe) or lane is None:
        command = ["just", recipe]
    else:
        command = [sys.executable, "scripts/worktree.py", "turn", "--lane", lane, "just", recipe]

    popen_kwargs: dict[str, object] = {"cwd": ROOT, "env": env}
    if sys.platform != "win32":
        popen_kwargs["start_new_session"] = True

    if verbose:
        print(f"\n== just {recipe}", flush=True)
        proc = subprocess.Popen(command, **popen_kwargs)
        with _ACTIVE_PROCS_LOCK:
            _ACTIVE_PROCS.add(proc)
        try:
            rc = proc.wait()
        finally:
            with _ACTIVE_PROCS_LOCK:
                _ACTIVE_PROCS.discard(proc)
        return recipe, rc, time.monotonic() - started, log_file

    with log_file.open("wb") as fh:
        proc = subprocess.Popen(command, stdout=fh, stderr=subprocess.STDOUT, **popen_kwargs)
        with _ACTIVE_PROCS_LOCK:
            _ACTIVE_PROCS.add(proc)
        try:
            rc = proc.wait()
        finally:
            with _ACTIVE_PROCS_LOCK:
                _ACTIVE_PROCS.discard(proc)
    return recipe, rc, time.monotonic() - started, log_file


def main() -> None:
    _install_signal_handlers()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="name the checks and run none")
    parser.add_argument("--all-platforms", action="store_true", help="include cross-platform lints and mobile/remote fan-out")
    parser.add_argument("--no-cache", "--fresh", action="store_true", help="ignore cached passing checks")
    parser.add_argument("--verbose", "-v", action="store_true", help="stream raw check output")
    parser.add_argument("--fail-fast", action="store_true", help="stop on the first failed check")
    parser.add_argument("--only", nargs="+", help="run only the named check recipe(s)")
    arguments = parser.parse_args()

    all_platforms = arguments.all_platforms or bool(os.environ.get("CI"))
    names = changed_files()
    here, elsewhere = chosen(names, all_platforms=all_platforms)
    if arguments.only:
        here = arguments.only
        elsewhere = []
    releases = release_builds(names)
    patterns_map = recipe_patterns()
    cache = {} if arguments.no_cache else load_cache()
    fingerprints = {recipe: fingerprint(recipe, names, patterns_map) for recipe in here}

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
    to_run: list[str] = []
    for recipe in here:
        if not arguments.no_cache and cache.get(recipe) == fingerprints[recipe]:
            print(f"SKIP {recipe} (cached)", flush=True)
        else:
            to_run.append(recipe)

    if not to_run:
        print("All checks cached and clean.")
        return

    fast = [r for r in to_run if r in FAST_CHECKS]
    remote = [r for r in to_run if is_remote_run(r)]
    local_heavy = [r for r in to_run if r not in FAST_CHECKS and not is_remote_run(r)]

    failures: list[tuple[str, float, Path]] = []
    warnings: list[tuple[str, float, Path]] = []
    passed: list[str] = []
    skipped_remote: list[str] = []
    t0 = time.monotonic()
    strict_translations = bool(env.get("CI") or env.get("KODOSI_STRICT_TRANSLATIONS") == "1" or arguments.only)

    def record(recipe: str, rc: int, elapsed: float, log_file: Path) -> None:
        if rc == 0:
            passed.append(recipe)
            digest = fingerprint(recipe, names, patterns_map)
            cache[recipe] = digest
            save_cache_entry(recipe, digest)
            print(f"PASS {recipe} ({elapsed:.1f}s)", flush=True)
        elif recipe == "translations-check" and not strict_translations:
            warnings.append((recipe, elapsed, log_file))
            count = len([ln for ln in log_file.read_text(encoding="utf-8", errors="replace").splitlines() if ln.strip()]) if log_file.is_file() else 0
            print(f"WARN {recipe} ({count} lines, advisory locally; enforced in CI, {elapsed:.1f}s)  log: {log_file}", flush=True)
        elif is_remote_run(recipe) and rc == 75:
            skipped_remote.append(recipe)
            print(f"SKIP {recipe} (remote host busy, {elapsed:.1f}s)", flush=True)
        elif is_remote_run(recipe) and rc == 255 and log_file.is_file() and SSH_UNREACHABLE_RE.search(
            log_file.read_text(encoding="utf-8", errors="replace")
        ):
            skipped_remote.append(recipe)
            print(f"SKIP {recipe} (remote host unreachable, {elapsed:.1f}s)", flush=True)
        else:
            failures.append((recipe, elapsed, log_file))
            print(f"FAIL {recipe} ({elapsed:.1f}s)  log: {log_file}", flush=True)

    # Start remote SSH checks at t0 so they overlap with both fast and local checks.
    remote_pool = concurrent.futures.ThreadPoolExecutor(max_workers=max(1, len(remote))) if remote else None
    remote_futs = (
        [remote_pool.submit(run_recipe, r, verbose=arguments.verbose, env=env) for r in remote] if remote_pool else []
    )

    try:
        # 1. Run all instant checks in parallel without taking any heavy lock.
        if fast:
            with concurrent.futures.ThreadPoolExecutor(max_workers=min(4, len(fast))) as pool:
                futs = [pool.submit(run_recipe, r, verbose=arguments.verbose, env=env) for r in fast]
                for fut in concurrent.futures.as_completed(futs):
                    record(*fut.result())
            if failures and arguments.fail_fast:
                _print_failures(failures, arguments.verbose)
                sys.exit(1)

        # 2. Run local heavy checks.
        for recipe in local_heavy:
            record(*run_recipe(recipe, verbose=arguments.verbose, env=env))
            if failures and arguments.fail_fast:
                break
        for fut in concurrent.futures.as_completed(remote_futs):
            record(*fut.result())
    finally:
        if remote_pool:
            remote_pool.shutdown(wait=True)

    total = time.monotonic() - t0
    if failures:
        _print_failures(failures, arguments.verbose)
        print(f"\nFailed ({len(failures)}/{len(to_run)}) in {total:.1f}s: {', '.join(r for r, _, _ in failures)}")
        sys.exit(1)

    notes = []
    if warnings:
        notes.append(f"{len(warnings)} advisory")
    if skipped_remote:
        notes.append(f"{len(skipped_remote)} skipped remote")
    extra = f", {', '.join(notes)}" if notes else ""
    print(f"Passed ({len(passed)} ran, {len(here) - len(to_run)} cached{extra}) in {total:.1f}s.")


def _print_failures(failures: list[tuple[str, float, Path]], verbose: bool) -> None:
    if verbose:
        return
    for recipe, _, log_file in failures:
        print(f"\n--- {recipe} ({log_file}) ---")
        if log_file.is_file():
            for line in extract_diagnostics(log_file.read_text(encoding="utf-8", errors="replace")):
                print(line)


if __name__ == "__main__":
    main()
