#!/usr/bin/env python3
"""Start or stop the local backend without disturbing another worktree's stack."""

import subprocess
import sys
from pathlib import Path

BACKEND = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BACKEND.parents[1] / "scripts/dev"))
from worktree import file_lock, run_locked, shared_root


def main() -> int:
    if sys.argv[1:] not in (["up"], ["down"]):
        raise SystemExit("usage: local-stack.py up|down")
    action = sys.argv[1]
    root = BACKEND.parents[1]
    compose = ["docker", "compose", "-f", str(BACKEND / "compose.yaml")]
    with file_lock(shared_root(root) / ".tools/stack.backend.lock") as lock:
        # Compose records its working directory even on stopped or partially started stacks.
        containers = subprocess.check_output([*compose, "ps", "--all", "--quiet"], text=True).split()
        if containers:
            owners = subprocess.check_output(
                ["docker", "inspect", "--format", '{{index .Config.Labels "com.docker.compose.project.working_dir"}}', *containers],
                text=True,
            ).splitlines()
            if len(owners) != len(containers):
                raise SystemExit("Refusing to change the backend: Docker could not identify every container's owner.")
            for owner in owners:
                # The compose file used to live at the root of the same checkout.
                if not Path(owner).is_absolute() or Path(owner).resolve() not in (BACKEND, root):
                    raise SystemExit(f"Refusing backend {action}: existing stack belongs to {owner!r}.")
        args = ["up", "--build", "--detach", "--wait"] if action == "up" else ["down"]
        return run_locked(lock, [*compose, *args])


if __name__ == "__main__":
    try:
        sys.exit(main())
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
