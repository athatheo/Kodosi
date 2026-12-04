import importlib.util
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("check", SCRIPTS_DIR / "check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

wt_spec = importlib.util.spec_from_file_location("worktree", SCRIPTS_DIR / "worktree.py")
worktree = importlib.util.module_from_spec(wt_spec)
wt_spec.loader.exec_module(worktree)


class CheckSelection(unittest.TestCase):
    def test_standalone_libraries_trigger_only_their_own_check_and_rust(self) -> None:
        check.SYSTEM = "Darwin"
        here = check.chosen(["notes/crates/notes/src/notes.rs"])
        self.assertIn("notes-check", here)
        self.assertIn("rust-check", here)
        for unrelated in ("documents-check", "browser-check", "stream-check", "screen-check", "android-check", "ios-check"):
            self.assertNotIn(unrelated, here)

    def test_shared_apple_runs_mac_and_ios_build_check_in_parallel_lanes(self) -> None:
        check.SYSTEM = "Darwin"
        here = check.chosen(["clients/apple/Sources/KodosiBridge/CommandSink.swift"])
        self.assertIn("mac-check", here)
        self.assertIn("ios-build-check", here)
        self.assertNotIn("ios-check", here)
        self.assertNotEqual(check.LANES["mac-check"], check.LANES["ios-build-check"])

        here_ios = check.chosen(
            ["clients/apple/Sources/KodosiBridge/CommandSink.swift", "clients/ios/Sources/AppModel.swift"]
        )
        self.assertIn("ios-check", here_ios)
        self.assertNotIn("ios-build-check", here_ios)

    def test_mobile_rust_files_trigger_matching_mobile_rust_lint(self) -> None:
        check.SYSTEM = "Darwin"
        here_android = check.chosen(["runtime/crates/kodosi-os/src/secrets/android.rs"])
        self.assertIn("android-rust-lint", here_android)
        self.assertNotIn("ios-rust-lint", here_android)

        here_ios = check.chosen(["runtime/crates/kodosi-os/src/secrets/ios.rs"])
        self.assertIn("ios-rust-lint", here_ios)
        self.assertNotIn("android-rust-lint", here_ios)

    def test_default_selection_stays_scoped(self) -> None:
        check.SYSTEM = "Darwin"
        self.assertEqual(check.chosen(["runtime/src/folders.rs"]), ["rust-check"])
        self.assertEqual(check.chosen(["documents/views/src/app.ts"]), ["documents-check"])
        self.assertIn("rust-dependency-check", check.chosen(["runtime/Cargo.lock"]))
        self.assertNotIn("rust-dependency-check", check.chosen(["runtime/Cargo.toml"]))

    def test_has_rust_warnings_catches_local_crate_test_warnings(self) -> None:
        self.assertTrue(
            check.has_rust_warnings(
                "warning: unused variable: `x`\nwarning: `kodosi-runtime` (lib test) generated 1 warning\n"
            )
        )
        self.assertFalse(check.has_rust_warnings("test result: ok. 500 passed; 0 failed; 0 ignored\n"))

    @unittest.skipIf(sys.platform == "win32", "POSIX process tree test")
    def test_terminate_tree_kills_grandchild_and_holds_lock_until_stopped(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            pid_file = Path(tmp) / "grandchild.pid"
            lock_file = Path(tmp) / "lane.lock"
            script = (
                "import subprocess, sys\n"
                "child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'])\n"
                f"open({str(pid_file)!r}, 'w').write(str(child.pid))\n"
                "child.wait()\n"
            )
            proc = subprocess.Popen(
                [sys.executable, str(SCRIPTS_DIR / "worktree.py"), "lock", str(lock_file), sys.executable, "-c", script]
            )
            try:
                deadline = time.monotonic() + 5.0
                while not pid_file.is_file() and time.monotonic() < deadline:
                    time.sleep(0.05)
                self.assertTrue(pid_file.is_file())
                grandchild_pid = int(pid_file.read_text(encoding="utf-8").strip())
                self.assertTrue(worktree._pid_alive(grandchild_pid))

                proc.terminate()
                proc.wait(timeout=5.0)
                time.sleep(0.1)
                self.assertFalse(worktree._pid_alive(grandchild_pid))
            finally:
                if proc.returncode is None:
                    worktree.terminate_tree([proc])


if __name__ == "__main__":
    unittest.main()
