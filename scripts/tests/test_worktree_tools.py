import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/dev"))
from worktree import file_lock

STACK = "server/backend/scripts/local-stack.py"
PRUNE = "scripts/dev/prune-caches.py"


class WorktreeToolsTest(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name).resolve()
        self.a, self.b = self.folder / "a", self.folder / "b"
        self.env = {
            **os.environ, "HOME": str(self.folder), "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
            "PATH": os.pathsep.join((str(self.folder), os.environ["PATH"])),
        }
        self.a.mkdir()
        self.git(self.a, "init", "-q")
        for path in (STACK, PRUNE, "scripts/dev/worktree.py"):
            (self.a / path).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / path, self.a / path)
        self.git(self.a, "add", ".")
        self.git(self.a, "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-qm", "fixture")
        self.git(self.a, "worktree", "add", "--detach", "-q", str(self.b))

    def git(self, root: Path, *args: str) -> None:
        subprocess.run(["git", "-C", root, *args], env=self.env, check=True, capture_output=True)

    def invoke(self, root: Path, script: str, *args: str, **env: str) -> subprocess.CompletedProcess:
        return subprocess.run([sys.executable, root / script, *args], env={**self.env, **env}, capture_output=True, text=True)

    @unittest.skipUnless(os.name == "posix", "uses a POSIX docker executable and an independent flock")
    def test_only_the_owner_can_change_a_partially_started_or_stopped_stack(self) -> None:
        docker = self.folder / "docker"
        docker.write_text("""#!/usr/bin/env python3
import fcntl, os, sys
from pathlib import Path
folder = Path(__file__).parent
state = folder / "container-owner"
with (folder / "a/.tools/stack.backend.lock").open("a+b") as lock:
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        pass
    else:
        sys.exit("Docker was invoked without holding the shared worktree lock")
if sys.argv[1] == "inspect":
    print(state.read_text())
    sys.exit(0)
elif "ps" in sys.argv:
    if state.exists() and "--all" in sys.argv:
        print("stopped-container")
    sys.exit(0)
elif "up" in sys.argv:
    state.write_text(str(Path(sys.argv[sys.argv.index("-f") + 1]).parent))
elif sys.argv[-1] == "down":
    if "FAIL_COMPOSE" not in os.environ:
        state.unlink()
else:
    sys.exit("unexpected Docker command")
sys.exit(int(os.environ.get("FAIL_COMPOSE", 0)))
""", encoding="utf-8")
        docker.chmod(0o755)
        result = self.invoke(self.a, STACK, "up", FAIL_COMPOSE="7")
        self.assertEqual(result.returncode, 7, result.stderr)
        for action in ("up", "down"):
            result = self.invoke(self.b, STACK, action)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(str(self.a / "server/backend"), result.stderr)
        self.assertEqual(self.invoke(self.a, STACK, "down", FAIL_COMPOSE="8").returncode, 8)
        self.assertNotEqual(self.invoke(self.b, STACK, "down").returncode, 0)
        self.assertEqual(self.invoke(self.a, STACK, "down").returncode, 0)
        self.assertEqual(self.invoke(self.b, STACK, "up").returncode, 0)

    def test_pruning_finds_each_checkouts_workspaces_and_keeps_unowned_or_recent_data(self) -> None:
        def incremental(workspace: Path, profile: str = "debug") -> Path:
            profile_dir = workspace / "target" / profile
            inc = profile_dir / "incremental"
            inc.mkdir(parents=True)
            (profile_dir / ".cargo-build-lock").touch()
            (inc / "data").write_bytes(b"fixture")
            for path in (inc / "data", inc):
                os.utime(path, (1_000_000_000, 1_000_000_000))
            return inc

        old, new = self.a / "notes", self.b / "libs/notes"
        for root, workspace in ((self.a, old), (self.b, new)):
            workspace.mkdir(parents=True)
            (workspace / "Cargo.toml").write_text("[workspace]\n")
            (workspace / "Cargo.lock").write_text("version = 4\n")
            self.git(root, "add", str(workspace))
        pin = self.b / "scripts/dev/rust-tools.env"
        pin.write_text("CARGO_DENY_VERSION=1\n")
        self.git(self.b, "add", str(pin))
        shared_tool = self.a / ".tools/rust/tool-used-in-a"
        shared_tool.mkdir(parents=True)
        old_inc, new_inc = incremental(old), incremental(new)
        unrelated = incremental(self.a / "not-a-workspace")
        active = incremental(new, "release")
        (active / "data").touch()
        busy = incremental(old, "busy")
        if os.name == "posix":
            (new / "target/linked").symlink_to(unrelated.parent, target_is_directory=True)
        result = self.invoke(self.b, PRUNE, "--dry-run")
        self.assertEqual(result.returncode, 0, result.stderr)
        for inc in (old_inc, new_inc):
            self.assertIn(f"Would remove {inc}", result.stdout)
            self.assertTrue(inc.is_dir())
        self.assertIn(f"unresolved rust-tools.env in {self.a}", result.stdout)
        with file_lock(busy.parent / ".cargo-build-lock"):
            result = self.invoke(self.b, PRUNE)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(old_inc.exists())
        self.assertFalse(new_inc.exists())
        self.assertTrue(shared_tool.is_dir())
        self.assertTrue((unrelated / "data").is_file())
        self.assertTrue((active / "data").is_file())
        self.assertTrue((busy / "data").is_file())
