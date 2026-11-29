#!/usr/bin/env python3
"""Run a check recipe on another computer: copy the working tree there over SSH, then run it there.

`git config kodosi.<recipe> <user>@<computer>:<folder>` names the computer and the folder for a
checkout and its worktrees. The folder keeps its builds, so the next run builds only what changed."""

from __future__ import annotations

import shlex
import subprocess
import sys
from pathlib import Path

from worktree import file_lock, shared_root

ROOT = Path(__file__).resolve().parents[1]
COPIED = ".tools/copied-files"


def place(recipe: str) -> tuple[str, str]:
    named = subprocess.run(
        ["git", "config", "--get", f"kodosi.{recipe}"], cwd=ROOT, check=False, capture_output=True, encoding="utf-8"
    ).stdout.strip()
    computer, _, folder = named.partition(":")
    if not computer or not folder:
        raise SystemExit(
            f"No computer is set for {recipe}. Name one with:\n"
            f"  git config kodosi.{recipe} <user>@<computer>:<folder>"
        )
    return computer, folder


def there(computer: str, command: str, *, given: bytes | None = None) -> bytes:
    return subprocess.run(["ssh", computer, command], input=given, check=True, stdout=subprocess.PIPE).stdout


def main() -> None:
    recipe = sys.argv[1]
    computer, folder = place(recipe)
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=ROOT, check=True, capture_output=True
    ).stdout.split(b"\0")
    paths = ((name, ROOT / name.decode()) for name in listed if name)
    names = [name for name, path in paths if path.is_symlink() or path.is_file()]
    remote = shlex.quote(folder)
    # The worktrees of a checkout share the folder, so one copies and checks at a time.
    with file_lock(shared_root(ROOT) / ".tools" / f"{recipe}.elsewhere.lock"):
        before = there(computer, f"mkdir -p {remote}/.tools && cat {remote}/{COPIED} 2>/dev/null || true").split(b"\0")
        # A file that keeps its content keeps its time there, so the build there sees only real changes.
        subprocess.run(
            ["rsync", "-rlp", "--checksum", "--from0", "--files-from=-", "./", f"{computer}:{folder}/"],
            input=b"\0".join(names),
            cwd=ROOT,
            check=True,
        )
        gone = sorted(set(before) - set(names) - {b""})
        if gone:
            there(computer, f"cd {remote} && xargs -0 rm -f --", given=b"\0".join(gone))
        there(computer, f"cat > {remote}/{COPIED}", given=b"\0".join(names))
        check = subprocess.run(["ssh", computer, f"cd {remote} && exec bash -lc {shlex.quote('just ' + recipe)}"], check=False)
    sys.exit(check.returncode)


if __name__ == "__main__":
    main()
