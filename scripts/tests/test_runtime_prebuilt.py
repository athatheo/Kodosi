import http.server
import importlib.util
import io
import os
import re
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS_DIR))
spec = importlib.util.spec_from_file_location("runtime_prebuilt", SCRIPTS_DIR / "runtime_prebuilt.py")
rp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rp)


def _init_repo(root: Path) -> None:
    subprocess.run(["git", "init", "--quiet"], cwd=root, check=True)
    subprocess.run(["git", "config", "user.email", "test@kodosi.local"], cwd=root, check=True)
    subprocess.run(["git", "config", "user.name", "Test"], cwd=root, check=True)
    (root / "runtime/src").mkdir(parents=True)
    (root / "runtime/src/lib.rs").write_text("pub fn v() -> u32 { 1 }\n", encoding="utf-8")
    (root / "protocol").mkdir()
    (root / "protocol/backend-api.json").write_text("{}\n", encoding="utf-8")
    (root / "Ghostty.lock").write_text("macos_ghostty_commit=abc\n", encoding="utf-8")
    (root / "VERSION").write_text("1.0.0\n", encoding="utf-8")
    subprocess.run(["git", "add", "."], cwd=root, check=True)
    subprocess.run(["git", "commit", "--quiet", "-m", "init"], cwd=root, check=True)


class _QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass


class _LocalReleaseServer:
    def __init__(self, directory: Path) -> None:
        handler = lambda *a, **kw: _QuietHandler(*a, directory=str(directory), **kw)  # noqa: E731
        self._server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self.url = f"http://127.0.0.1:{self._server.server_address[1]}"
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    def __enter__(self) -> str:
        self._thread.start()
        return self.url

    def __exit__(self, *_: object) -> None:
        self._server.shutdown()
        self._server.server_close()


class RuntimePrebuiltContractTests(unittest.TestCase):
    def test_inputs_hash_tracks_unstaged_untracked_deleted_protocol_and_ghostty(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _init_repo(root)
            base = rp.inputs_sha256(root)

            # Unstaged edit changes hash
            (root / "runtime/src/lib.rs").write_text("pub fn v() -> u32 { 2 }\n", encoding="utf-8")
            edited = rp.inputs_sha256(root)
            self.assertNotEqual(base, edited)

            # Untracked file inside runtime/ changes hash
            (root / "runtime/src/extra.rs").write_text("// extra\n", encoding="utf-8")
            untracked = rp.inputs_sha256(root)
            self.assertNotEqual(edited, untracked)
            (root / "runtime/src/extra.rs").unlink()

            # Target dir inside runtime/ is ignored
            (root / "runtime/target/debug").mkdir(parents=True)
            (root / "runtime/target/debug/junk").write_bytes(b"ignored")
            self.assertEqual(rp.inputs_sha256(root), edited)

            # Protocol and Ghostty.lock edits change hash
            (root / "protocol/backend-api.json").write_text('{"v":1}\n', encoding="utf-8")
            proto = rp.inputs_sha256(root)
            self.assertNotEqual(edited, proto)

            (root / "Ghostty.lock").write_text("macos_ghostty_commit=def\n", encoding="utf-8")
            self.assertNotEqual(proto, rp.inputs_sha256(root))

            # Deletion changes hash
            (root / "VERSION").unlink()
            self.assertNotEqual(rp.inputs_sha256(root), proto)

    def test_non_dev_and_override_envs_always_bypass_prebuilt(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _init_repo(root)
            rp.write_lock(root, {"macos_arm64_sha256": "0" * 64})
            out = root / "out"
            for profile in ("release", "dist"):
                self.assertIsNone(rp.try_fetch(root, "macos-arm64", out, profile=profile, env={}))
            for env in (
                {"KODOSI_RUNTIME_FROM_SOURCE": "1"},
                {"KODOSI_WORKING_TREE_VALIDATION": "1"},
                {"KODOSI_GHOSTTY_DIR": "/tmp/custom-ghostty"},
            ):
                self.assertIsNone(rp.try_fetch(root, "macos-arm64", out, profile="dev", env=env))
            self.assertIsNone(rp.prebuilt_target_for_cargo("aarch64-apple-darwin", True, None, program=True))
            self.assertEqual(rp.prebuilt_target_for_cargo("aarch64-apple-darwin", True, None, program=False), "macos-arm64")
            self.assertEqual(
                rp.prebuilt_target_for_cargo("aarch64-apple-ios-sim", False, "kodosi-ffi-c/talk", program=False),
                "ios-arm64-sim",
            )

    def test_verified_fetch_unpacks_and_local_rust_edit_falls_back(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "repo"
            root.mkdir()
            _init_repo(root)
            built = Path(tmp) / "built"
            (built / "include").mkdir(parents=True)
            (built / "libkodosi_ffi_c.a").write_bytes(b"archive-bytes")
            (built / "include/kodosi_runtime.h").write_text("int kodosi_ok(void);\n", encoding="utf-8")

            served = Path(tmp) / "served"
            archive = served / "kodosi-runtime-dev-macos-arm64.tar.gz"
            sha = rp.pack("macos-arm64", built, archive)
            rp.write_lock(root, {"macos_arm64_sha256": sha})

            out = Path(tmp) / "out"
            with _LocalReleaseServer(served) as url:
                fetched = rp.try_fetch(root, "macos-arm64", out, profile="dev", env={}, base_url=url)
                self.assertEqual(fetched, out.resolve())
                self.assertEqual((out / "libkodosi_ffi_c.a").read_bytes(), b"archive-bytes")
                self.assertEqual((out / "include/kodosi_runtime.h").read_text(encoding="utf-8"), "int kodosi_ok(void);\n")

                # Editing Rust source makes inputs mismatch -> automatic fallback (None)
                (root / "runtime/src/lib.rs").write_text("pub fn v() -> u32 { 99 }\n", encoding="utf-8")
                self.assertIsNone(rp.try_fetch(root, "macos-arm64", out, profile="dev", env={}, base_url=url))

    def test_tampered_archive_sha256_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "repo"
            root.mkdir()
            _init_repo(root)
            served = Path(tmp) / "served"
            served.mkdir()
            (served / "kodosi-runtime-dev-macos-arm64.tar.gz").write_bytes(b"tampered")
            rp.write_lock(root, {"macos_arm64_sha256": "a" * 64})

            with _LocalReleaseServer(served) as url:
                with self.assertRaises(SystemExit):
                    rp.try_fetch(root, "macos-arm64", Path(tmp) / "out", profile="dev", env={}, base_url=url)

    def test_path_traversal_or_symlink_in_archive_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "repo"
            root.mkdir()
            _init_repo(root)
            served = Path(tmp) / "served"
            served.mkdir()
            bad_tar = served / "kodosi-runtime-dev-android-arm64.tar.gz"
            with tarfile.open(bad_tar, "w:gz") as tar:
                info = tarfile.TarInfo(name="../escape.so")
                payload = b"evil"
                info.size = len(payload)
                tar.addfile(info, io.BytesIO(payload))
            rp.write_lock(root, {"android_arm64_sha256": rp._file_sha256(bad_tar)})

            with _LocalReleaseServer(served) as url:
                with self.assertRaises(SystemExit):
                    rp.try_fetch(root, "android-arm64", Path(tmp) / "out", profile="dev", env={}, base_url=url)
            self.assertFalse((Path(tmp) / "escape.so").exists())

    def test_offline_download_error_falls_back_gracefully(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "repo"
            root.mkdir()
            _init_repo(root)
            rp.write_lock(root, {"macos_arm64_sha256": "b" * 64})
            result = rp.try_fetch(
                root, "macos-arm64", Path(tmp) / "out", profile="dev", env={}, base_url="http://127.0.0.1:1"
            )
            self.assertIsNone(result)

    def test_cargo_env_macos_deployment_target_matches_macos_config(self) -> None:
        repo = SCRIPTS_DIR.parent
        expected = (repo / "clients/macos/Config/macOSDeploymentTarget").read_text(encoding="utf-8").strip()
        cargo_config = (repo / ".cargo/config.toml").read_text(encoding="utf-8")
        match = re.search(r'MACOSX_DEPLOYMENT_TARGET\s*=\s*\{\s*value\s*=\s*"([^"]+)"', cargo_config)
        self.assertIsNotNone(match, ".cargo/config.toml must pin MACOSX_DEPLOYMENT_TARGET")
        self.assertEqual(match.group(1), expected)


if __name__ == "__main__":
    unittest.main()
