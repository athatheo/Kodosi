"""The lints that `just check` adds for runtime code that the build on a developer's computer leaves out."""

import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("check", Path(__file__).resolve().parents[1] / "check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

WINDOWS, IOS, ANDROID = "windows-rust-lint", "ios-rust-lint", "android-rust-lint"
EACH = {WINDOWS, IOS, ANDROID}


def lints(text: str, system: str = "Darwin", whole_module: bool = False) -> set[str]:
    check.SYSTEM = system
    ((gate, _),) = check.gates(f"#[cfg({text})]")
    return check.lints_of(gate, whole_module)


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
        self.assertEqual(check.lints_of(gate), {IOS, ANDROID})
        ((gate, _),) = check.gates('#[cfg_attr(windows, path = "console_windows.rs")]')
        self.assertEqual(check.lints_of(gate), {WINDOWS})


if __name__ == "__main__":
    unittest.main()
