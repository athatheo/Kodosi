#!/usr/bin/env python3

from __future__ import annotations

import os
import re
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

from worktree import shared_root, try_file_lock

ROOT = Path(__file__).resolve().parents[1]
COPIED = ".tools/copied-files"
SSH = ["ssh", "-o", "ConnectTimeout=5", "-o", "ServerAliveInterval=30", "-o", "ServerAliveCountMax=4"]
PREPARE = """mkdir -p {folder} && cd {folder} || exit
here=$(pwd -P) home=$(cd && pwd -P)
case "$home/" in "${{here%/}}"/*) echo "it is your home folder or holds it"; exit 3 ;; esac
above=$here
while [ ! -e "${{above%/}}/.git" ] && [ "$above" != / ]; do above=$(dirname "$above"); done
if [ -e "${{above%/}}/.git" ]; then echo "it is inside the Git checkout $above"; exit 3; fi
if [ ! -e {copied} ] && [ -n "$(ls -A)" ]; then echo "it holds files that this check did not copy"; exit 3; fi
mkdir -p .tools && touch {copied} && printf "%s\\0" "$here" && cat {copied}"""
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
    home = re.fullmatch(r"(~[\w.-]*)(?:/(.*))?", folder, re.DOTALL)
    if not home:
        return shlex.quote(folder)
    return f"{home[1]}/{shlex.quote(home[2])}" if home[2] else home[1]


def there(computer: str, command: str, *, given: bytes | None = None) -> bytes:
    return subprocess.run([*SSH, computer, command], input=given, check=True, stdout=subprocess.PIPE).stdout


def copy(computer: str, folder: str, names: list[bytes], *options: str) -> None:
    subprocess.run(
        ["rsync", "--recursive", "--force", *options, "--checksum", "--from0", "--files-from=-", "-e", shlex.join(SSH)]
        + ["./", f"{computer}:{folder}/"],
        input=b"\0".join(names),
        cwd=ROOT,
        check=True,
    )


def prepare(recipe: str, host_key: str, computer: str, folder: str) -> tuple[str, list[bytes]]:
    script = PREPARE.format(folder=for_shell(folder), copied=COPIED)
    prepared = subprocess.run([*SSH, computer, f"sh -c {shlex.quote(script)}"], check=False, stdout=subprocess.PIPE)
    if prepared.returncode == 3:
        raise SystemExit(
            f"{recipe} does not copy the working tree to {folder} on {computer}: "
            f"{prepared.stdout.decode(errors='replace').strip()}. Name a folder that only this check uses:\n"
            f"  git config kodosi.{host_key} <user>@<computer>:<folder>"
        )
    if prepared.returncode != 0:
        sys.exit(prepared.returncode)
    full, *copied = prepared.stdout.split(b"\0")
    if not full.startswith(b"/") or full == b"/":
        raise SystemExit(f"{computer} named no full path for {folder}, so {recipe} copies nothing there.")
    return full.decode(), copied


REMOTE_COMMANDS = {
    "linux-lint": ("linux-check", "clients/qt/scripts/build/lint-linux.sh"),
    "linux-check": ("linux-check", "clients/qt/scripts/build/check-linux.sh"),
    "windows-check": ("windows-check", "clients/qt/scripts/build/check-windows.sh"),
}


def main() -> None:
    recipe = sys.argv[1]
    target = REMOTE_COMMANDS.get(recipe)
    if target is None:
        raise SystemExit(f"usage: {sys.argv[0]} <linux-lint|linux-check|windows-check>")
    host_key, remote_script = target
    computer, folder = place(host_key)
    if not shutil.which("rsync"):
        raise SystemExit(
            f"{recipe} copies the working tree to {computer} with rsync, which this computer lacks. "
            f"Install rsync, or run {remote_script} on {computer}."
        )
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=ROOT, check=True, capture_output=True
    ).stdout.split(b"\0")
    paths = [(name, ROOT / name.decode()) for name in listed if name]
    files = [name for name, path in paths if path.is_file() and not path.is_symlink()]
    links = [name for name, path in paths if path.is_symlink()]
    copied = b"\0".join(files + links)
    lock_path = shared_root(ROOT) / ".tools" / f"{host_key}.elsewhere.lock"
    holder_path = shared_root(ROOT) / ".tools" / f"{host_key}.elsewhere.holder"
    with try_file_lock(lock_path) as acquired:
        if not acquired:
            holder = holder_path.read_text(encoding="utf-8", errors="replace").strip() if holder_path.is_file() else "another worktree"
            print(f"Remote host busy ({holder}); skipping {recipe}.", file=sys.stderr)
            sys.exit(75)
        holder_path.write_text(f"{ROOT} ({recipe}, pid {os.getpid()})\n", encoding="utf-8")
        folder, before = prepare(recipe, host_key, computer, folder)
        remote = shlex.quote(folder)
        gone = b"\0".join(sorted(set(before) - {*files, *links, b""}))
        if gone:
            delete = f"xargs -0 sh -c {shlex.quote(DELETE)} sh"
            there(computer, f"cd {remote} && head -c {len(gone)} | {delete}", given=gone)
        copy(computer, folder, files, "--perms")
        if links:
            copy(computer, folder, links, "--links", "--rsync-path=MSYS=winsymlinks:sys rsync")
        there(computer, f"head -c {len(copied)} > {remote}/{COPIED}", given=copied)
        command = f"cd {remote} && exec bash -lc {shlex.quote(remote_script)}"
        check = subprocess.run([*SSH, computer, command], check=False)
    sys.exit(check.returncode)


if __name__ == "__main__":
    main()
