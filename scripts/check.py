#!/usr/bin/env python3
"""Run the checks that cover the files that this branch changed.

The pull request workflows name the files that each of their checks covers, so this takes them from
there. The app checks run only on a developer's computer and are listed here, as are the release
builds, which this names and leaves to the developer."""

from __future__ import annotations

import argparse
import functools
import itertools
import platform
import posixpath
import re
import subprocess
import sys
import tomllib
from collections.abc import Iterable, Iterator
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github/workflows"
SYSTEM = platform.system()
# Each check uses these, so a workflow that starts on them says nothing about what a change of them needs.
EVERY_CHECK = ("justfile", "scripts/worktree.py", ".github/workflows/")
# The viewer build repeats the tests of the full build without the host, so only pull requests run them.
PULL_REQUEST_ONLY = ("rust-viewer-test",)

# Every app draws these icons and sets initials in this font.
SHARED_CLIENT_FILES = ("clients/icons/**", "clients/fonts/**")
# The Mac and the iPhone app draw terminals with this Swift package and its Ghostty library, and lint
# their Swift with these settings. The Mac check also runs the package's tests.
APPLE_FILES = (
    "terminal/ghostty/Package.swift",
    "terminal/ghostty/Sources/**",
    "terminal/ghostty/Vendor/GhosttyKit.xcframework/**",
    "clients/.swiftlint.yml",
    "clients/.swiftformat",
)
# The builds of the apps run these scripts.
RUNTIME_LIBRARY = "scripts/build-runtime-library.py"
VIEWS = "scripts/build-views.py"
# Each desktop app bundles these programs next to the kodosi program.
DESKTOP_PROGRAMS = ("AgentBrowser.lock", "scripts/build-agent-browser.py", "screen/build/**")

# Recipe, the files it covers, and the system that can run it (None: each system).
APP_CHECKS: list[tuple[str, list[str], str | None]] = [
    (
        "mac-check",
        [
            "clients/macos/**",
            "clients/apple/**",
            *APPLE_FILES,
            "terminal/ghostty/Tests/**",
            RUNTIME_LIBRARY,
            VIEWS,
            *DESKTOP_PROGRAMS,
            *SHARED_CLIENT_FILES,
        ],
        "Darwin",
    ),
    (
        "ios-check",
        ["clients/ios/**", "clients/apple/**", *APPLE_FILES, RUNTIME_LIBRARY, VIEWS, *SHARED_CLIENT_FILES],
        "Darwin",
    ),
    (
        "android-check",
        ["clients/android/**", "terminal/ghostty/Vendor/GhosttyVt/android-arm64/**", VIEWS, *SHARED_CLIENT_FILES],
        None,
    ),
    (
        "linux-check",
        [
            "clients/qt/**",
            "terminal/ghostty/Vendor/GhosttyVt/linux-x86_64/**",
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
            RUNTIME_LIBRARY,
            VIEWS,
            *DESKTOP_PROGRAMS,
            *SHARED_CLIENT_FILES,
        ],
        "Windows",
    ),
    ("windows-rust-lint", ["scripts/windows-cross.Dockerfile"], None),
    (
        "scripts-test",
        [
            "scripts/generate-update-site.py",
            "scripts/appinstaller-worker.js",
            "scripts/generate-engine-feed.py",
            "scripts/check.py",
            "scripts/tests/**",
        ],
        None,
    ),
]

# The Apple apps' build phases take other paths in a release, which also packs the notices and checks
# that the app links the one Ghostty image that its symbols and digest name.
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
# Each release build and the files whose change can break it where no check looks. The checks build
# for debugging, so this only names these builds.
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
    # R8 shrinks the release app and keeps only what its rules name, such as the Kotlin that the JNI
    # bridge and the runtime find by name.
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

# What a `cfg` can ask about the system of a build.
SYSTEMS = {
    "Darwin": {"target_os": "macos", "target_family": "unix", "target_vendor": "apple"},
    "Linux": {"target_os": "linux", "target_family": "unix", "target_vendor": "unknown"},
    "Windows": {"target_os": "windows", "target_family": "windows", "target_vendor": "pc"},
    "iOS": {"target_os": "ios", "target_family": "unix", "target_vendor": "apple"},
    "Android": {"target_os": "android", "target_family": "unix", "target_vendor": "unknown"},
}
Build = tuple[str, dict[str, str], dict[str, bool], str | None, str]
# Each check that compiles Rust code for another system: that system, what its build fixes where the
# checks on this computer build both cases, the system that can run the check, and the crates that it
# compiles (see `compiled`). The lints of the runtime give the phones the library without the host,
# and Windows the runtime with it. The app of each desktop builds the runtime with the host, and Kodosi
# Screen, whose `screen` crate goes without it. Windows has a lint of the runtime, which is the
# quicker check of the crates that Kodosi Screen shares with the runtime there.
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


def git(*arguments: str) -> str:
    result = subprocess.run(
        ["git", *arguments], cwd=ROOT, check=False, capture_output=True, encoding="utf-8", errors="replace"
    )
    if result.returncode != 0:
        raise SystemExit(f"git {' '.join(arguments)} failed: {result.stderr.strip()}")
    return result.stdout.strip()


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
    # A file that moved also changes the place that it left.
    return sorted({*git("diff", "--name-only", "--no-renames", base()).splitlines(), *untracked()})


def gates(text: str) -> Iterator[tuple[tuple, int]]:
    """Each `cfg` of a text as (name, parts), (name, value) or (name, None), and the place after it."""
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
    """If a build has the code that a `cfg` gates. The answers are for what no system decides."""
    name, rest = gate
    if isinstance(rest, list):
        values = [has(part, system, answers) for part in rest]
        return not all(values) if name == "not" else any(values) if name == "any" else all(values)
    if rest is None and name in ("unix", "windows"):
        return system["target_family"] == name
    return system[name] == rest if name in system else answers[question(gate)]


def needed(gate: tuple, builds: Iterable[Build], whole_module: bool = False) -> set[str]:
    """The checks of these builds that a change behind a `cfg` needs.

    A whole module needs each build that has it when the build on this computer does not. Code next to
    a `cfg` can have a twin for the other case, so it needs each build that takes another case than the
    build on this computer."""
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
    """The folders of the crates of this repository that a build of these crates compiles, with their
    optional dependencies, which the host feature turns on, and with those of their tests if asked."""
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
    """The crates that each kind of build in PLATFORM_BUILDS compiles."""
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
    """The innermost crate that holds a file, of those that the builds in PLATFORM_BUILDS compile."""
    crates = [crate for crate in set().union(*compiled().values()) if name.startswith(f"{crate}/")]
    return max(crates, key=len, default=None)


def builds_of(name: str) -> list[Build]:
    crate = crate_of(name)
    return [build for build in PLATFORM_BUILDS if crate in compiled()[build[4]]]


def gated_modules() -> list[tuple[str, tuple]]:
    """Each file or folder that a `cfg` on its `mod` line gates as a whole, with that `cfg`."""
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


def platform_checks(names: list[str]) -> list[tuple[str, str | None]]:
    """The checks, each with its system, that compile changed Rust code that this computer's build
    leaves out."""
    code = {name: builds for name in names if name.endswith((".rs", "Cargo.toml")) if (builds := builds_of(name))}
    if not code:
        return []
    checks: set[str] = set()
    for place, gate in gated_modules():
        for name, builds in code.items():
            if name in (place, f"{place}.rs") or name.startswith(f"{place}/"):
                checks |= needed(gate, builds, whole_module=True)
    new = set(untracked(*code))
    crates: dict[str | None, list[str]] = {}
    for name in code:
        crates.setdefault(crate_of(name), []).append(name)
    for files in crates.values():
        # A manifest gates whole tables, which a change can be far below; other code has its `cfg` near it.
        whole = [name for name in files if name in new or name.endswith("Cargo.toml")]
        texts = [git("diff", "--no-renames", "--function-context", base(), "--", *files)]
        texts += [(ROOT / name).read_text(encoding="utf-8") for name in whole if (ROOT / name).is_file()]
        for text in texts:
            for gate, _ in gates(text):
                checks |= needed(gate, code[files[0]])
    return list(dict.fromkeys((check, system) for check, _, _, system, _ in PLATFORM_BUILDS if check in checks))


def has_computer(recipe: str) -> bool:
    """A check for another system runs from here when the checkout names a computer of that system for it."""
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


def chosen(names: list[str]) -> tuple[list[str], list[str]]:
    """The recipes to run here, and those that cover the change but need another system."""
    here: list[str] = []
    elsewhere: list[str] = []

    def add(recipe: str, system: str | None) -> None:
        target = here if system in (None, SYSTEM) or has_computer(recipe) else elsewhere
        if recipe not in target:
            target.append(recipe)

    for recipe, patterns, system in workflow_checks() + APP_CHECKS:
        if touches(patterns, names):
            add(recipe, system)
    here.sort(key=lambda recipe: recipe != "translations-check")
    for check, system in platform_checks(names):
        # The checks of the iPhone and the Android app run their lint themselves.
        if check.replace("rust-lint", "check") not in here:
            add(check, system)
    return here, elsewhere


def release_builds(names: list[str]) -> list[str]:
    return [recipe for recipe, patterns in RELEASE_BUILDS if touches(patterns, names)]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="name the checks and run none")
    arguments = parser.parse_args()
    names = changed_files()
    here, elsewhere = chosen(names)
    releases = release_builds(names)
    shared = [name for name in names if name.startswith(EVERY_CHECK)]
    if shared:
        print(f"Each check uses {', '.join(shared)}. Also run the checks that your change there can break.")
    if here or elsewhere:
        print("Checks for this change: " + (", ".join(here) or "none on this computer"))
    else:
        print("No check covers the files that this branch changed.")
    if elsewhere:
        print(
            f"Not on this computer: {', '.join(elsewhere)}. "
            "Run them where they work, or start the workflow of that app for the branch."
        )
    if releases:
        print(f"Release builds that this change can break, which no check runs: {', '.join(releases)}.")
    if arguments.list:
        return
    for recipe in here:
        print(f"\n== just {recipe}", flush=True)
        # A lint that this adds is no check recipe, so it takes its turn here.
        result = subprocess.run([sys.executable, "scripts/worktree.py", "turn", "just", recipe], cwd=ROOT, check=False)
        if result.returncode != 0:
            sys.exit(result.returncode)
    if here:
        print("\nPassed: " + ", ".join(here))


if __name__ == "__main__":
    main()
