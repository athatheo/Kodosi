#!/usr/bin/env python3
"""Run the checks that cover the files that this branch changed.

The pull request workflows name the files that each of their checks covers, so this takes them from
there. The app checks run only on a developer's computer and are listed here."""

from __future__ import annotations

import argparse
import itertools
import platform
import re
import subprocess
import sys
from collections.abc import Iterator
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github/workflows"
SYSTEM = platform.system()
# Each check uses these, so a workflow that starts on them says nothing about what a change of them needs.
EVERY_CHECK = ("justfile", "scripts/worktree.py", ".github/workflows/")

# Every app draws these icons and sets initials in this font.
SHARED_CLIENT_FILES = ("clients/icons/**", "clients/fonts/**")

# Recipe, the files it covers, and the system that can run it (None: each system).
APP_CHECKS: list[tuple[str, list[str], str | None]] = [
    ("mac-check", ["clients/macos/**", "clients/apple/**", *SHARED_CLIENT_FILES], "Darwin"),
    ("ios-check", ["clients/ios/**", "clients/apple/**", *SHARED_CLIENT_FILES], "Darwin"),
    ("android-check", ["clients/android/**", *SHARED_CLIENT_FILES], None),
    ("linux-check", ["clients/qt/**", *SHARED_CLIENT_FILES], "Linux"),
    ("windows-check", ["clients/qt/**", *SHARED_CLIENT_FILES], "Windows"),
    (
        "scripts-test",
        ["scripts/generate-update-site.py", "scripts/generate-engine-feed.py", "scripts/check.py", "scripts/tests/**"],
        None,
    ),
]

# What the lints of the runtime compile: its workspace and the crates it takes from these folders.
RUNTIME_CODE = ("runtime/", "screen/", "stream/", "documents/", "notes/", "browser/crate/")
# What a `cfg` can ask about the system of a build.
SYSTEMS = {
    "Darwin": {"target_os": "macos", "target_family": "unix", "target_vendor": "apple"},
    "Linux": {"target_os": "linux", "target_family": "unix", "target_vendor": "unknown"},
    "Windows": {"target_os": "windows", "target_family": "windows", "target_vendor": "pc"},
    "iOS": {"target_os": "ios", "target_family": "unix", "target_vendor": "apple"},
    "Android": {"target_os": "android", "target_family": "unix", "target_vendor": "unknown"},
}
# Each lint that compiles the runtime for another system: that system, what its build fixes where the
# checks on this computer build both cases, and the system that can run it. The phones get the
# library without the host, and Windows gets the runtime with it.
PLATFORM_LINTS: list[tuple[str, dict[str, str], dict[str, bool], str | None]] = [
    ("windows-rust-lint", SYSTEMS["Windows"], {'feature = "host"': True}, None),
    ("ios-rust-lint", SYSTEMS["iOS"], {"test": False, 'feature = "host"': False}, "Darwin"),
    ("android-rust-lint", SYSTEMS["Android"], {"test": False, 'feature = "host"': False}, None),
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


def lints_of(gate: tuple, whole_module: bool = False) -> set[str]:
    """The lints that a change behind a `cfg` needs.

    A whole module needs each lint whose build has it when the build on this computer does not. Code
    next to a `cfg` can have a twin for the other case, so it needs each lint whose build takes
    another case than the build on this computer."""
    asked = sorted(questions(gate))
    lints = set()
    for lint, system, fixed, _ in PLATFORM_LINTS:
        for values in itertools.product((False, True), repeat=len(asked)):
            answers = dict(zip(asked, values))
            if any(answers.get(name, answer) != answer for name, answer in fixed.items()):
                continue
            theirs, ours = has(gate, system, answers), has(gate, SYSTEMS[SYSTEM], answers)
            if theirs and not ours if whole_module else theirs != ours:
                lints.add(lint)
    return lints


def gated_modules() -> list[tuple[str, set[str]]]:
    """Each file or folder that a `cfg` on its `mod` line gates as a whole, with the lints of that `cfg`."""
    gated = []
    for name in git("ls-files", "--", *RUNTIME_CODE).splitlines():
        source = ROOT / name
        if not name.endswith(".rs") or not source.is_file():
            continue
        folder = Path(name).parent
        children = folder if Path(name).name in ("mod.rs", "lib.rs", "main.rs") else Path(name).with_suffix("")
        text = source.read_text(encoding="utf-8")
        for gate, after in gates(text):
            module = MODULE.match(text, after)
            if module and (lints := lints_of(gate, whole_module=True)):
                path, child = module.groups()
                gated.append(((folder / path).as_posix() if path else (children / child).as_posix(), lints))
    return gated


def platform_lints(names: list[str]) -> list[tuple[str, str | None]]:
    """The lints, each with its system, for changed runtime code that this computer's build leaves out."""
    code = [name for name in names if name.startswith(RUNTIME_CODE) and name.endswith((".rs", "Cargo.toml"))]
    if not code:
        return []
    lints: set[str] = set()
    for place, gate in gated_modules():
        if any(name in (place, f"{place}.rs") or name.startswith(f"{place}/") for name in code):
            lints |= gate
    new = set(untracked(*code))
    # A manifest gates whole tables, which a change can be far below; other code has its `cfg` near it.
    whole = [name for name in code if name in new or name.endswith("Cargo.toml")]
    texts = [git("diff", "--no-renames", "--function-context", base(), "--", *code)]
    texts += [(ROOT / name).read_text(encoding="utf-8") for name in whole if (ROOT / name).is_file()]
    for text in texts:
        for gate, _ in gates(text):
            lints |= lints_of(gate)
    return [(lint, system) for lint, _, _, system in PLATFORM_LINTS if lint in lints]


def has_computer(recipe: str) -> bool:
    """A check for another system runs from here when the checkout names a computer of that system for it."""
    named = subprocess.run(["git", "config", "--get", f"kodosi.{recipe}"], cwd=ROOT, check=False, capture_output=True)
    return bool(named.stdout.strip())


def covers(pattern: str, name: str) -> bool:
    expression = re.escape(pattern).replace(r"\*\*/", "(?:.*/)?").replace(r"\*\*", ".*").replace(r"\*", "[^/]*")
    return re.fullmatch(expression, name) is not None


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
            checks.extend((name, patterns, None) for recipe in recipes for name in recipe.split())
    if not checks:
        raise SystemExit("No workflow names the files of its checks; scripts/check.py cannot read them.")
    return checks


def chosen(names: list[str]) -> tuple[list[str], list[str]]:
    """The recipes to run here, and those that cover the change but need another system."""
    here: list[str] = []
    elsewhere: list[str] = []
    for recipe, patterns, system in workflow_checks() + APP_CHECKS:
        if not any(covers(pattern, name) for pattern in patterns for name in names):
            continue
        target = here if system in (None, SYSTEM) or has_computer(recipe) else elsewhere
        if recipe not in target:
            target.append(recipe)
    here.sort(key=lambda recipe: recipe != "translations-check")
    for lint, system in platform_lints(names):
        # The checks of the iPhone and the Android app run their lint themselves.
        if lint.replace("rust-lint", "check") not in here:
            (here if system in (None, SYSTEM) else elsewhere).append(lint)
    return here, elsewhere


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="name the checks and run none")
    arguments = parser.parse_args()
    names = changed_files()
    here, elsewhere = chosen(names)
    shared = [name for name in names if name.startswith(EVERY_CHECK)]
    if shared:
        print(f"Each check uses {', '.join(shared)}. Also run the checks that your change there can break.")
    if not here and not elsewhere:
        print("No check covers the files that this branch changed.")
        return
    print("Checks for this change: " + (", ".join(here) or "none on this computer"))
    if elsewhere:
        print(
            f"Not on this computer: {', '.join(elsewhere)}. "
            "Run them where they work, or start the workflow of that app for the branch."
        )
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
