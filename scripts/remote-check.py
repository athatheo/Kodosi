#!/usr/bin/env python3
"""Run a check recipe on another computer: copy the working tree there over SSH, then run it there.

`git config kodosi.<recipe> <user>@<computer>:<folder>` names the computer and the folder for a
checkout and its worktrees. The folder keeps its builds, so the next run builds only what changed."""

from __future__ import annotations

import re
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

from worktree import file_lock, shared_root

ROOT = Path(__file__).resolve().parents[1]
COPIED = ".tools/copied-files"
# A connection that stops answering ends the check, which then gives back its turn.
SSH = ["ssh", "-o", "ConnectTimeout=30", "-o", "ServerAliveInterval=30", "-o", "ServerAliveCountMax=4"]
# Runs in sh there. The copy deletes what left the working tree, so it goes only into an empty folder
# or one that it copied to before, and never into the home folder or one that holds it. Inside a Git
# checkout, the scripts there would take that checkout's tools and locks for their own.
PREPARE = """mkdir -p {folder} && cd {folder} || exit
here=$(pwd -P) home=$(cd && pwd -P)
case "$home/" in "${{here%/}}"/*) echo "it is your home folder or holds it"; exit 3 ;; esac
above=$here
while [ ! -e "${{above%/}}/.git" ] && [ "$above" != / ]; do above=$(dirname "$above"); done
if [ -e "${{above%/}}/.git" ]; then echo "it is inside the Git checkout $above"; exit 3; fi
if [ ! -e {copied} ] && [ -n "$(ls -A)" ]; then echo "it holds files that this check did not copy"; exit 3; fi
mkdir -p .tools && touch {copied} && printf "%s\\0" "$here" && cat {copied}"""
# Runs in sh there for the files that left the working tree, so it can run again: it deletes each that
# is a file or a link, keeps a folder that took the place of one, and deletes the folders that it empties.
DELETE = """for name; do
  shift
  if [ -L "$name" ] || [ ! -d "$name" ]; then set -- "$@" "$name"; fi
done
[ $# -eq 0 ] || rm -f -- "$@" || exit
for name; do
  shift
  case $name in */*) set -- "$@" "${name%/*}" ;; esac
done
[ $# -eq 0 ] || rmdir -p -- "$@" 2>/dev/null
exit 0"""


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


def for_shell(folder: str) -> str:
    """Quote a folder for the shell there, which expands a leading ~ to a home folder."""
    home = re.fullmatch(r"(~[\w.-]*)(?:/(.*))?", folder, re.DOTALL)
    if not home:
        return shlex.quote(folder)
    return f"{home[1]}/{shlex.quote(home[2])}" if home[2] else home[1]


def there(computer: str, command: str, *, given: bytes | None = None) -> bytes:
    return subprocess.run([*SSH, computer, command], input=given, check=True, stdout=subprocess.PIPE).stdout


def copy(computer: str, folder: str, names: list[bytes], *options: str) -> None:
    """Copy these files of the working tree there. A file that keeps its content keeps its time there,
    so the build there sees only real changes, and a file that takes the place of a folder replaces it."""
    subprocess.run(
        ["rsync", "--recursive", "--force", *options, "--checksum", "--from0", "--files-from=-", "-e", shlex.join(SSH)]
        + ["./", f"{computer}:{folder}/"],
        input=b"\0".join(names),
        cwd=ROOT,
        check=True,
    )


def prepare(recipe: str, computer: str, folder: str) -> tuple[str, list[bytes]]:
    """The full path of the folder there, and the files that the last copy put there."""
    script = PREPARE.format(folder=for_shell(folder), copied=COPIED)
    prepared = subprocess.run([*SSH, computer, f"sh -c {shlex.quote(script)}"], check=False, stdout=subprocess.PIPE)
    if prepared.returncode == 3:
        raise SystemExit(
            f"{recipe} does not copy the working tree to {folder} on {computer}: "
            f"{prepared.stdout.decode(errors='replace').strip()}. Name a folder that only this check uses:\n"
            f"  git config kodosi.{recipe} <user>@<computer>:<folder>"
        )
    if prepared.returncode != 0:
        sys.exit(prepared.returncode)
    full, *copied = prepared.stdout.split(b"\0")
    if not full.startswith(b"/") or full == b"/":
        raise SystemExit(f"{computer} named no full path for {folder}, so {recipe} copies nothing there.")
    return full.decode(), copied


def main() -> None:
    recipe = sys.argv[1]
    computer, folder = place(recipe)
    if not shutil.which("rsync"):
        raise SystemExit(
            f"{recipe} copies the working tree to {computer} with rsync, which this computer lacks. "
            f"Install rsync, or run just {recipe} on {computer}."
        )
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=ROOT, check=True, capture_output=True
    ).stdout.split(b"\0")
    paths = [(name, ROOT / name.decode()) for name in listed if name]
    files = [name for name, path in paths if path.is_file() and not path.is_symlink()]
    links = [name for name, path in paths if path.is_symlink()]
    copied = b"\0".join(files + links)
    # The worktrees of a checkout share the folder, so one copies and checks at a time.
    with file_lock(shared_root(ROOT) / ".tools" / f"{recipe}.elsewhere.lock"):
        folder, before = prepare(recipe, computer, folder)
        remote = shlex.quote(folder)
        # Windows OpenSSH may never end the input of a command there, so each reads only the bytes it is given.
        # What left the working tree goes before the copy: where names ignore case, a file renamed only in
        # case is the same file there, so the copy brings it back under its new name.
        gone = b"\0".join(sorted(set(before) - {*files, *links, b""}))
        if gone:
            delete = f"xargs -0 sh -c {shlex.quote(DELETE)} sh"
            there(computer, f"cd {remote} && head -c {len(gone)} | {delete}", given=gone)
        copy(computer, folder, files, "--perms")
        # rsync on Windows fails where it cannot set the permissions of a link, so links go without them.
        # Git Bash would make each a copy of the file that it names, so they become links of its own kind.
        if links:
            copy(computer, folder, links, "--links", "--rsync-path=MSYS=winsymlinks:sys rsync")
        there(computer, f"head -c {len(copied)} > {remote}/{COPIED}", given=copied)
        command = f"cd {remote} && exec bash -lc {shlex.quote('just ' + recipe)}"
        check = subprocess.run([*SSH, computer, command], check=False)
    sys.exit(check.returncode)


if __name__ == "__main__":
    main()
