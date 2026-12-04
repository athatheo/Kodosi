import importlib.util
import os
import shutil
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
        here, _ = check.chosen(["notes/crates/notes/src/notes.rs"])
        self.assertIn("notes-check", here)
        self.assertIn("rust-check", here)
        for unrelated in ("documents-check", "browser-check", "stream-check", "screen-check", "android-check", "ios-check"):
            self.assertNotIn(unrelated, here)

    def test_shared_apple_runs_mac_and_ios_build_check_in_parallel_lanes(self) -> None:
        check.SYSTEM = "Darwin"
        here, _ = check.chosen(["clients/apple/Sources/KodosiBridge/CommandSink.swift"])
        self.assertIn("mac-check", here)
        self.assertIn("ios-build-check", here)
        self.assertNotIn("ios-check", here)
        self.assertNotEqual(check._lane_of("mac-check"), check._lane_of("ios-build-check"))

        here_ios, _ = check.chosen(
            ["clients/apple/Sources/KodosiBridge/CommandSink.swift", "clients/ios/Sources/AppModel.swift"]
        )
        self.assertIn("ios-check", here_ios)
        self.assertNotIn("ios-build-check", here_ios)

    def test_mobile_rust_files_trigger_matching_mobile_rust_lint(self) -> None:
        check.SYSTEM = "Darwin"
        here_android, _ = check.chosen(["runtime/crates/kodosi-os/src/secrets/android.rs"])
        self.assertIn("android-rust-lint", here_android)
        self.assertNotIn("ios-rust-lint", here_android)

        here_ios, _ = check.chosen(["runtime/crates/kodosi-os/src/secrets/ios.rs"])
        self.assertIn("ios-rust-lint", here_ios)
        self.assertNotIn("android-rust-lint", here_ios)

    def test_default_check_skips_cross_platform_and_mobile_fanout(self) -> None:
        check.SYSTEM = "Darwin"
        here_views, _ = check.chosen(["scripts/build-views.py", "clients/icons/svg/logo.svg"])
        self.assertIn("mac-check", here_views)
        self.assertNotIn("android-check", here_views)
        self.assertNotIn("ios-build-check", here_views)

        here_views_all, _ = check.chosen(["scripts/build-views.py", "clients/icons/svg/logo.svg"], all_platforms=True)
        self.assertIn("android-check", here_views_all)
        self.assertIn("ios-build-check", here_views_all)

        here_toml, _ = check.chosen(["runtime/Cargo.toml"])
        self.assertNotIn("rust-dependency-check", here_toml)
        self.assertIn("rust-viewer-lint", here_toml)
        here_lock, _ = check.chosen(["runtime/Cargo.lock"])
        self.assertIn("rust-dependency-check", here_lock)

        here_doc_views, _ = check.chosen(["documents/views/src/app.ts"])
        self.assertIn("documents-check", here_doc_views)
        self.assertNotIn("documents-app-check", here_doc_views)

        here_rust, _ = check.chosen(["runtime/src/folders.rs"])
        self.assertEqual(here_rust, ["translations-check", "rust-check"])

    def test_extract_diagnostics_keeps_errors_and_ignores_zero_failed_summary(self) -> None:
        noisy = "\n".join(
            ["test result: ok. 20 passed; 0 failed; 0 ignored"]
            + [f"warning: unused variable x{i}" for i in range(60)]
            + [
                "error[E0308]: mismatched types",
                "  --> runtime/src/foo.rs:10:5",
                "   | expected u32, found String",
            ]
        )
        out = check.extract_diagnostics(noisy)
        self.assertLessEqual(len(out), check.MAX_ERROR_LINES)
        self.assertTrue(any("error[E0308]" in line for line in out))
        self.assertFalse(any("0 failed" in line for line in out))

    def test_extract_diagnostics_matches_client_toolchains(self) -> None:
        for sample in [
            "/path/App.swift:42:10: error: cannot find 'foo' in scope",
            "src/canvas.cpp:18:5: fatal error: 'missing.hpp' file not found",
            "e: file:///app/Main.kt:12:4 Unresolved reference 'bar'",
            "* What went wrong:\nExecution failed for task ':app:compileDebugKotlin'.",
            "src/paste.ts(14,7): error TS2322: Type 'string' is not assignable to type 'number'.",
            "CMake Error at CMakeLists.txt:10 (find_package): missing Qt6",
            "Backend/AccountTests.cs(12,5): error CS0103: The name 'x' does not exist",
            "  Failed Kodosi.HostTests.SharingTests.Test [42 ms]",
            "[FAIL] Kodosi.HostTests.SharingTests.Test",
            "Assert.Equal() Failure",
            "Failed!  - Failed:     1, Passed:    92",
            "(fail) plain > keeps formatting [3.10ms]",
            "Testing failed:",
        ]:
            with self.subTest(sample):
                out = check.extract_diagnostics("ok\n" * 50 + sample + "\ntail\n")
                self.assertTrue(any(sample.splitlines()[0] in line for line in out))

    def test_runtime_test_only_changes_do_not_invalidate_client_cache_keys(self) -> None:
        base_key = check.fingerprint("mac-check", ["clients/macos/Sources/App.swift"])
        with_rust_test = check.fingerprint("mac-check", ["clients/macos/Sources/App.swift", "runtime/src/runtime/tests.rs"])
        self.assertEqual(base_key, with_rust_test)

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
                "import os, subprocess, sys, time\n"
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
                if proc.poll() is None:
                    worktree.terminate_tree([proc])


class WorktreeSeeding(unittest.TestCase):
    def test_strip_local_artifacts_fails_closed_on_empty_names(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            build_dir = Path(tmp) / "build"
            (build_dir / "demo").mkdir(parents=True)
            self.assertFalse(worktree._strip_local_artifacts(build_dir, set()))

    @unittest.skipUnless(sys.platform == "darwin" and shutil.which("cargo"), "APFS CoW seed test requires macOS + cargo")
    def test_seed_target_rebuilds_edited_worktree_dep_under_cargo_1_100(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            main = root / "main"
            wt = root / "wt"
            (main / "ws/crates/my-dep/src").mkdir(parents=True)
            (main / "ws/app/src").mkdir(parents=True)
            (main / "ws/Cargo.toml").write_text('[workspace]\nmembers = ["crates/my-dep", "app"]\nresolver = "2"\n', encoding="utf-8")
            (main / "ws/crates/my-dep/Cargo.toml").write_text('[package]\nname = "my-dep"\nversion = "0.1.0"\nedition = "2021"\n', encoding="utf-8")
            (main / "ws/crates/my-dep/src/lib.rs").write_text('pub fn tag() -> &\'static str { "MAIN-dep" }\n', encoding="utf-8")
            (main / "ws/app/Cargo.toml").write_text('[package]\nname = "my-app"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\nmy-dep = { path = "../crates/my-dep" }\n', encoding="utf-8")
            (main / "ws/app/src/main.rs").write_text('fn main() { println!("{} MAIN-app", my_dep::tag()); }\n', encoding="utf-8")

            env = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}
            subprocess.run(["git", "init", "-q"], cwd=main, env=env, check=True)
            subprocess.run(["git", "add", "."], cwd=main, env=env, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=main, env=env, check=True)
            subprocess.run(["git", "worktree", "add", "-q", "-b", "wt", str(wt)], cwd=main, env=env, check=True)

            dep_rs = wt / "ws/crates/my-dep/src/lib.rs"
            app_rs = wt / "ws/app/src/main.rs"
            dep_rs.write_text('pub fn tag() -> &\'static str { "WT-dep" }\n', encoding="utf-8")
            app_rs.write_text('fn main() { println!("{} WT-app", my_dep::tag()); }\n', encoding="utf-8")
            old = time.time() - 120
            os.utime(dep_rs, (old, old))
            os.utime(app_rs, (old, old))

            subprocess.run(["cargo", "build", "--quiet", "--manifest-path", str(main / "ws/Cargo.toml")], check=True)
            fake_ext = main / "ws/target/debug/build/third_party_dep/hash123"
            fake_ext.mkdir(parents=True)
            (fake_ext / "marker").write_text("keep", encoding="utf-8")

            local_names = worktree._local_package_names(wt / "ws")
            worktree._seed_subdir(main, wt, "ws", Path("debug/build"), local_names)

            seeded_build = wt / "ws/target/debug/build"
            self.assertTrue((seeded_build / "third_party_dep/hash123/marker").is_file())
            self.assertFalse((seeded_build / "my-dep").exists())
            self.assertFalse((seeded_build / "my-app").exists())

            out = subprocess.run(
                ["cargo", "run", "--quiet", "--manifest-path", str(wt / "ws/Cargo.toml")],
                capture_output=True, text=True, check=True,
            ).stdout.strip()
            self.assertEqual(out, "WT-dep WT-app")


if __name__ == "__main__":
    unittest.main()
