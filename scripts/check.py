#!/usr/bin/env python3
"""Run the checks that cover the files that this branch changed.

The pull request workflows name the files that each of their checks covers, so this takes them from
there. The app checks run only on a developer's computer and are listed here."""

from __future__ import annotations

import argparse
import platform
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github/workflows"
SYSTEM = platform.system()
# Each check uses these, so a workflow that starts on them says nothing about what a change of them needs.
EVERY_CHECK = ("justfile", "scripts/worktree.py", ".github/workflows/")

# Recipe, the files it covers, and the system that can run it (None: each system).
APP_CHECKS: list[tuple[str, list[str], str | None]] = [
    ("mac-check", ["clients/macos/**", "clients/apple/**"], "Darwin"),
    ("ios-check", ["clients/ios/**", "clients/apple/**"], "Darwin"),
    ("android-check", ["clients/android/**"], None),
    ("linux-check", ["clients/qt/**"], "Linux"),
    ("windows-check", ["clients/qt/**"], "Windows"),
    ("release-test", ["scripts/generate-update-site.py", "scripts/generate-engine-feed.py", "scripts/tests/**"], None),
]
PLATFORM_CODE = re.compile(r"cfg(?:_attr)?\([^)\n]*\b(?:windows|unix|target_os|target_family|target_vendor|target_env)\b")


def git(*arguments: str) -> str:
    return subprocess.run(["git", *arguments], cwd=ROOT, check=False, capture_output=True, text=True).stdout.strip()


def base() -> str:
    return git("merge-base", "HEAD", "origin/main") or git("merge-base", "HEAD", "main")


def changed_files() -> list[str]:
    names = set(git("diff", "--name-only", base()).splitlines() if base() else [])
    names.update(git("ls-files", "--others", "--exclude-standard").splitlines())
    return sorted(names)


def changes_platform_code(names: list[str]) -> bool:
    """A change in or beside Rust code of the runtime that only some systems compile."""
    rust = [name for name in names if name.startswith("runtime/") and name.endswith(".rs")]
    if not rust:
        return False
    new = [name for name in git("ls-files", "--others", "--exclude-standard", "--", *rust).splitlines()]
    texts = [git("diff", base(), "--", *rust)] + [(ROOT / name).read_text(encoding="utf-8") for name in new]
    return any(PLATFORM_CODE.search(text) for text in texts)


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
        target = here if system in (None, SYSTEM) else elsewhere
        if recipe not in target:
            target.append(recipe)
    here.sort(key=lambda recipe: recipe != "translations-check")
    if changes_platform_code(names):
        here.append("windows-rust-lint")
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
        result = subprocess.run(["just", recipe], cwd=ROOT, check=False)
        if result.returncode != 0:
            sys.exit(result.returncode)
    print("\nPassed: " + ", ".join(here))


if __name__ == "__main__":
    main()
