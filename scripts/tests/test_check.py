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

WINDOWS, IOS, ANDROID = "windows-rust-lint", "ios-rust-lint", "android-rust-lint"
EACH = {WINDOWS, IOS, ANDROID}
RUNTIME_LINTS = [build for build in check.PLATFORM_BUILDS if build[0] in EACH]


def lints(text: str, system: str = "Darwin", whole_module: bool = False) -> set[str]:
    check.SYSTEM = system
    ((gate, _),) = check.gates(f"#[cfg({text})]")
    return check.needed(gate, RUNTIME_LINTS, whole_module)


def checks_of_module(place: str, file: str, system: str) -> set[str]:
    check.SYSTEM = system
    (gate,) = [gate for found, gate in check.gated_modules() if found == place]
    return check.needed(gate, check.builds_of(file), whole_module=True)


class PlatformLints(unittest.TestCase):
    def test_code_next_to_a_gate_needs_each_system_that_takes_the_other_case(self) -> None:
        for gate, needed in [
            ("unix", {WINDOWS}),
            ("not(unix)", {WINDOWS}),
            ("windows", {WINDOWS}),
            ('target_os = "macos"', EACH),
            ('not(target_os = "macos")', EACH),
            ('target_os = "ios"', {IOS}),
            ('any(target_os = "macos", target_os = "ios")', {WINDOWS, ANDROID}),
            ('target_os = "linux"', set()),
            ("all(test, windows)", {WINDOWS}),
        ]:
            with self.subTest(gate):
                self.assertEqual(lints(gate), needed)

    def test_a_gate_that_this_computer_builds_both_ways_needs_no_lint(self) -> None:
        for gate in ("test", 'feature = "host"', "debug_assertions"):
            with self.subTest(gate):
                self.assertEqual(lints(gate), set())

    def test_the_phones_have_no_host_and_windows_has_one(self) -> None:
        self.assertEqual(lints('all(unix, feature = "host")'), {WINDOWS})
        self.assertEqual(lints('all(target_vendor = "apple", feature = "host")'), {WINDOWS})
        self.assertEqual(lints('all(any(target_os = "ios", target_os = "android"), feature = "host")'), set())

    def test_a_whole_module_needs_only_the_systems_that_have_it_when_this_computer_does_not(self) -> None:
        for gate, needed in [
            ("unix", set()),
            ("windows", {WINDOWS}),
            ('target_os = "ios"', {IOS}),
            ('target_os = "linux"', set()),
            ('any(target_os = "macos", target_os = "linux", windows)', set()),
            ('any(all(test, unix), not(feature = "host"))', set()),
            ('not(target_os = "macos")', EACH),
        ]:
            with self.subTest(gate):
                self.assertEqual(lints(gate, whole_module=True), needed)

    def test_the_computer_of_the_developer_decides(self) -> None:
        self.assertEqual(lints('target_os = "linux"', system="Linux"), EACH)
        self.assertEqual(lints("windows", system="Windows"), {IOS, ANDROID})
        self.assertEqual(lints("windows", system="Windows", whole_module=True), set())

    def test_a_gate_over_several_lines_and_a_gate_of_an_attribute_are_read(self) -> None:
        check.SYSTEM = "Darwin"
        several = '#[cfg(any(\n+        target_os = "macos",\n+        windows,\n+    ))]\n fn a() {}'
        ((gate, _),) = check.gates(several)
        self.assertEqual(check.needed(gate, RUNTIME_LINTS), {IOS, ANDROID})
        ((gate, _),) = check.gates('#[cfg_attr(windows, path = "console_windows.rs")]')
        self.assertEqual(check.needed(gate, RUNTIME_LINTS), {WINDOWS})

    def test_the_phones_compile_no_crate_that_only_the_host_takes(self) -> None:
        check.SYSTEM = "Darwin"
        ((gate, _),) = check.gates('#[cfg(target_os = "macos")]')
        self.assertEqual(check.needed(gate, check.builds_of("runtime/src/lib.rs")) & EACH, EACH)
        self.assertEqual(check.needed(gate, check.builds_of("documents/crates/documents/src/lib.rs")) & EACH, {WINDOWS})

    def test_only_the_app_of_its_system_compiles_kodosi_screen(self) -> None:
        windows = ("screen/crates/helper/src/windows", "screen/crates/helper/src/windows/app.rs")
        self.assertEqual(checks_of_module(*windows, system="Darwin"), {"windows-check"})
        mac = ("screen/crates/helper/src/mac", "screen/crates/helper/src/mac/app.rs")
        self.assertEqual(checks_of_module(*mac, system="Linux"), {"mac-check"})

    def test_the_mac_check_compiles_what_only_macos_builds_of_the_runtime_and_its_crates(self) -> None:
        handover = ("screen/crates/screen/src/handover", "screen/crates/screen/src/handover.rs")
        self.assertEqual(checks_of_module(*handover, system="Linux"), {"mac-check"})
        self.assertEqual(checks_of_module(*handover, system="Windows"), {"mac-check"})
        check.SYSTEM = "Linux"
        ((gate, _),) = check.gates('#[cfg(target_os = "macos")]')
        self.assertEqual(check.needed(gate, check.builds_of("runtime/src/folders.rs")), {"mac-check"})
        ((gate, _),) = check.gates('#[cfg(all(target_os = "macos", not(feature = "host")))]')
        self.assertEqual(check.needed(gate, check.builds_of("screen/crates/screen/src/link.rs")), {"mac-check"})

    def test_standalone_libraries_trigger_only_their_own_check(self) -> None:
        check.SYSTEM = "Darwin"
        here, _ = check.chosen(["notes/crates/notes/src/notes.rs"])
        self.assertIn("notes-check", here)
        self.assertIn("rust-check", here)
        for unrelated in ("documents-check", "browser-check", "stream-check", "screen-check"):
            self.assertNotIn(unrelated, here)

    def test_fast_checks_order_before_heavy_checks(self) -> None:
        check.SYSTEM = "Darwin"
        here, _ = check.chosen(["runtime/src/protocol.rs", "runtime/texts/de.json"])
        self.assertEqual(here[0], "translations-check")
        self.assertIn("rust-check", here)

    def test_extract_diagnostics_keeps_errors_and_caps_lines(self) -> None:
        noisy = "\n".join(
            [f"warning: unused variable x{i}" for i in range(60)]
            + [
                "error[E0308]: mismatched types",
                "  --> runtime/src/foo.rs:10:5",
                "   | expected u32, found String",
            ]
        )
        out = check.extract_diagnostics(noisy)
        self.assertLessEqual(len(out), check.MAX_ERROR_LINES)
        self.assertTrue(any("error[E0308]" in line for line in out))

    def test_extract_diagnostics_matches_client_toolchains(self) -> None:
        for sample in [
            "/path/App.swift:42:10: error: cannot find 'foo' in scope",
            "src/canvas.cpp:18:5: fatal error: 'missing.hpp' file not found",
            "e: file:///app/Main.kt:12:4 Unresolved reference 'bar'",
            "* What went wrong:\nExecution failed for task ':app:compileDebugKotlin'.",
            "src/paste.ts(14,7): error TS2322: Type 'string' is not assignable to type 'number'.",
            "CMake Error at CMakeLists.txt:10 (find_package): missing Qt6",
            "Backend/AccountTests.cs(12,5): error CS0103: The name 'x' does not exist",
        ]:
            with self.subTest(sample):
                out = check.extract_diagnostics("ok\n" * 50 + sample + "\ntail\n")
                self.assertTrue(any(sample.splitlines()[0] in line for line in out))

    def test_shared_apple_defaults_to_mac_and_adds_ios_under_all_platforms(self) -> None:
        check.SYSTEM = "Darwin"
        here, _ = check.chosen(["clients/apple/Sources/KodosiBridge/CommandSink.swift"])
        self.assertIn("mac-check", here)
        self.assertNotIn("ios-build-check", here)
        self.assertNotIn("ios-check", here)

        here_all, _ = check.chosen(["clients/apple/Sources/KodosiBridge/CommandSink.swift"], all_platforms=True)
        self.assertIn("mac-check", here_all)
        self.assertIn("ios-build-check", here_all)
        self.assertNotIn("ios-check", here_all)

        here_ios, _ = check.chosen(
            ["clients/apple/Sources/KodosiBridge/CommandSink.swift", "clients/ios/Sources/AppModel.swift"],
            all_platforms=True,
        )
        self.assertIn("ios-check", here_ios)
        self.assertNotIn("ios-build-check", here_ios)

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
        here_lock, _ = check.chosen(["runtime/Cargo.lock"])
        self.assertIn("rust-dependency-check", here_lock)

        here_doc_views, _ = check.chosen(["documents/views/src/app.ts"])
        self.assertIn("documents-check", here_doc_views)
        self.assertNotIn("documents-app-check", here_doc_views)

    def test_runtime_test_only_changes_do_not_invalidate_client_cache_keys(self) -> None:
        patterns = check.recipe_patterns()
        base_key = check.fingerprint("mac-check", ["clients/macos/Sources/App.swift"], patterns)
        with_rust_test = check.fingerprint(
            "mac-check", ["clients/macos/Sources/App.swift", "runtime/src/runtime/tests.rs"], patterns
        )
        self.assertEqual(base_key, with_rust_test)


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
            (main / "ws/Cargo.toml").write_text(
                '[workspace]\nmembers = ["crates/my-dep", "app"]\nresolver = "2"\n',
                encoding="utf-8",
            )
            (main / "ws/crates/my-dep/Cargo.toml").write_text(
                '[package]\nname = "my-dep"\nversion = "0.1.0"\nedition = "2021"\n',
                encoding="utf-8",
            )
            (main / "ws/crates/my-dep/src/lib.rs").write_text(
                'pub fn tag() -> &\'static str { "MAIN-dep" }\n',
                encoding="utf-8",
            )
            (main / "ws/app/Cargo.toml").write_text(
                '[package]\nname = "my-app"\nversion = "0.1.0"\nedition = "2021"\n'
                '[dependencies]\nmy-dep = { path = "../crates/my-dep" }\n',
                encoding="utf-8",
            )
            (main / "ws/app/src/main.rs").write_text(
                'fn main() { println!("{} MAIN-app", my_dep::tag()); }\n',
                encoding="utf-8",
            )

            env = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}
            subprocess.run(["git", "init", "-q"], cwd=main, env=env, check=True)
            subprocess.run(["git", "add", "."], cwd=main, env=env, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=main, env=env, check=True)
            subprocess.run(["git", "worktree", "add", "-q", "-b", "wt", str(wt)], cwd=main, env=env, check=True)

            # Edit worktree sources with older mtime than main's subsequent build.
            dep_rs = wt / "ws/crates/my-dep/src/lib.rs"
            app_rs = wt / "ws/app/src/main.rs"
            dep_rs.write_text('pub fn tag() -> &\'static str { "WT-dep" }\n', encoding="utf-8")
            app_rs.write_text('fn main() { println!("{} WT-app", my_dep::tag()); }\n', encoding="utf-8")
            old = time.time() - 120
            os.utime(dep_rs, (old, old))
            os.utime(app_rs, (old, old))

            # Build main AFTER wt edits (reproducing the exact stale-fingerprint hazard).
            subprocess.run(["cargo", "build", "--quiet", "--manifest-path", str(main / "ws/Cargo.toml")], check=True)
            # Plant a fake third-party crate dir to verify non-local deps are preserved.
            fake_ext = main / "ws/target/debug/build/third_party_dep/hash123"
            fake_ext.mkdir(parents=True)
            (fake_ext / "marker").write_text("keep", encoding="utf-8")

            local_names = worktree._local_package_names(wt / "ws")
            self.assertIn("my-dep", local_names)
            self.assertIn("my_dep", local_names)
            self.assertIn("my-app", local_names)

            worktree._seed_subdir(main, wt, "ws", Path("debug/build"), local_names)

            seeded_build = wt / "ws/target/debug/build"
            self.assertTrue((seeded_build / "third_party_dep/hash123/marker").is_file())
            self.assertFalse((seeded_build / "my-dep").exists())
            self.assertFalse((seeded_build / "my_dep").exists())
            self.assertFalse((seeded_build / "my-app").exists())

            out = subprocess.run(
                ["cargo", "run", "--quiet", "--manifest-path", str(wt / "ws/Cargo.toml")],
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            self.assertEqual(out, "WT-dep WT-app")


if __name__ == "__main__":
    unittest.main()
