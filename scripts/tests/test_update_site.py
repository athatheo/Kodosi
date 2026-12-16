from __future__ import annotations

import base64
import hashlib
import importlib.util
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/release/generate-update-site.py"
APT_KEY = ROOT / "clients/qt/packaging/linux/kodosi-archive-keyring.pgp"
WINDOWS_CERTIFICATE = ROOT / "clients/qt/packaging/windows/Kodosi.cer"
VERSION = "1.2.3"
ENGINE_LINK = 7
ENGINE_FEED = (
    f'{{"version": "156.0.1-0.1.0", "link": {ENGINE_LINK}, '
    '"engines": {"linux-x64": {"url": "https://example.org/e.tar.gz", "sha256": "00", '
    '"program": "kodosi-browser/kodosi-browser"}}}\n'
)
# RFC 8032 section 7.1 test seed (test-only disposable keypair).
TEST_ED25519_SEED = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
RELEASE_FILES = {
    f"Kodosi-{VERSION}.dmg",
    f"kodosi_{VERSION}_amd64.deb",
    f"kodosi-{VERSION}-linux-x86_64.tar.gz",
    f"kodosi-bin-{VERSION}-1-x86_64.pkg.tar.zst",
    f"kodosi-{VERSION}-android-arm64.apk",
}
GNUPG: dict[str, str] = {}


def load_site_module():
    spec = importlib.util.spec_from_file_location("generate_update_site", SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def ed25519_encode_point(point: tuple[int, int, int, int], prime: int) -> bytes:
    x, y, z, _ = point
    z_inv = pow(z, prime - 2, prime)
    x_aff = x * z_inv % prime
    y_aff = y * z_inv % prime
    return (y_aff | ((x_aff & 1) << 255)).to_bytes(32, "little")


def ed25519_keypair(seed: bytes) -> tuple[bytes, int, bytes]:
    module = load_site_module()
    digest = hashlib.sha512(seed).digest()
    scalar = bytearray(digest[:32])
    scalar[0] &= 248
    scalar[31] &= 63
    scalar[31] |= 64
    a = int.from_bytes(scalar, "little")
    pub = ed25519_encode_point(module._ed_mul(a, module._ED_B), module._ED_P)
    return pub, a, digest[32:]


def ed25519_sign(seed: bytes, message: bytes) -> bytes:
    module = load_site_module()
    pub, a, prefix = ed25519_keypair(seed)
    r = int.from_bytes(hashlib.sha512(prefix + message).digest(), "little") % module._ED_L
    r_bytes = ed25519_encode_point(module._ed_mul(r, module._ED_B), module._ED_P)
    k = int.from_bytes(hashlib.sha512(r_bytes + pub + message).digest(), "little") % module._ED_L
    s = (r + k * a) % module._ED_L
    return r_bytes + s.to_bytes(32, "little")


def signed_appcast(bundle: str = "com.kodosi.desktop", image: bytes = b"disk image") -> bytes:
    archive_signature = base64.b64encode(ed25519_sign(TEST_ED25519_SEED, image)).decode()
    url = f"https://github.com/johnkozaris/Kodosi/releases/download/v{VERSION}/Kodosi-{VERSION}.dmg"
    xml = (
        '<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel>'
        f'<sparkle:bundleIdentifier>{bundle}</sparkle:bundleIdentifier>'
        f'<item><enclosure url="{url}" length="{len(image)}" sparkle:edSignature="{archive_signature}"/></item>'
        '</channel></rss>'
    ).encode()
    signature = base64.b64encode(ed25519_sign(TEST_ED25519_SEED, xml)).decode()
    return xml + f"<!-- sparkle-signatures:\nedSignature: {signature}\nlength: {len(xml)}\n-->\n".encode()


def prepare_checkout(checkout: Path, *, keyring_bytes: bytes, browser_pub: bytes, browser_link: int = ENGINE_LINK) -> Path:
    for source in (SCRIPT, SCRIPT.with_name("appinstaller-worker.js"), WINDOWS_CERTIFICATE):
        destination = checkout / source.relative_to(ROOT)
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, destination)
    keyring = checkout / "clients/qt/packaging/linux/kodosi-archive-keyring.pgp"
    keyring.parent.mkdir(parents=True, exist_ok=True)
    keyring.write_bytes(keyring_bytes)
    link_file = checkout / "libs/browser/crate/src/link.rs"
    link_file.parent.mkdir(parents=True, exist_ok=True)
    link_file.write_text(f"pub const VERSION: u32 = {browser_link};\n", encoding="utf-8")
    engine_file = checkout / "runtime/src/canvas/engine.rs"
    engine_file.parent.mkdir(parents=True, exist_ok=True)
    engine_file.write_text(
        f'const FEED_KEY: &str = "{base64.b64encode(browser_pub).decode("ascii")}";\n',
        encoding="utf-8",
    )
    config = checkout / "clients/macos/Config/Release.xcconfig"
    config.parent.mkdir(parents=True, exist_ok=True)
    config.write_text(f"KODOSI_UPDATE_KEY = {base64.b64encode(browser_pub).decode()}\n", encoding="utf-8")
    return checkout / SCRIPT.relative_to(ROOT)


def setUpModule() -> None:
    home = tempfile.mkdtemp(prefix="kg", dir="/tmp")
    GNUPG.update({**os.environ, "GNUPGHOME": home})
    subprocess.run(
        ["gpg", "--batch", "--pinentry-mode", "loopback", "--passphrase", "", "--quick-gen-key",
         "Kodosi Test <test@example.org>", "ed25519", "sign", "never"],
        env=GNUPG, check=True, capture_output=True,
    )
    keys = subprocess.run(
        ["gpg", "--batch", "--with-colons", "--list-secret-keys"], env=GNUPG, check=True, capture_output=True, text=True
    ).stdout
    GNUPG["fingerprint"] = next(line.split(":")[9] for line in keys.splitlines() if line.startswith("fpr:"))
    pub, _, _ = ed25519_keypair(TEST_ED25519_SEED)
    test_keyring = subprocess.check_output(["gpg", "--export", GNUPG["fingerprint"]], env=GNUPG)
    prepare_checkout(Path(home) / "checkout", keyring_bytes=test_keyring, browser_pub=pub)
    prepare_checkout(Path(home) / "real-apt-checkout", keyring_bytes=APT_KEY.read_bytes(), browser_pub=pub)


def tearDownModule() -> None:
    subprocess.run(["gpgconf", "--kill", "gpg-agent"], env=GNUPG, capture_output=True)
    shutil.rmtree(GNUPG["GNUPGHOME"])


def verified(keyring: Path, *files: Path) -> bool:
    return subprocess.run(["gpgv", "--keyring", keyring, *files], env=GNUPG, capture_output=True).returncode == 0


def ar_member(name: str, data: bytes) -> bytes:
    header = f"{name:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(data):<10}`\n".encode("ascii")
    return header + data + (b"\n" if len(data) % 2 else b"")


def debian_package(version: str) -> bytes:
    control = f"Package: kodosi\nVersion: {version}\nArchitecture: amd64\nMaintainer: Kodosi\nDescription: Kodosi\n"
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        info = tarfile.TarInfo("./control")
        info.size = len(control)
        archive.addfile(info, io.BytesIO(control.encode("utf-8")))
    return b"!<arch>\n" + ar_member("debian-binary", b"2.0\n") + ar_member("control.tar.gz", buffer.getvalue())


def windows_bundle(version: str) -> bytes:
    appinstaller = (
        '<AppInstaller xmlns="http://schemas.microsoft.com/appx/appinstaller/2021" Version="1.0.0.0" '
        'Uri="https://updates.kodosi.com/windows/Kodosi.appinstaller"><MainBundle Name="com.kodosi.Kodosi" '
        f'Publisher="CN=Kodosi" Version="{version}.0" '
        f'Uri="https://github.com/johnkozaris/Kodosi/releases/download/v{version}/Kodosi-{version}.msixbundle"/>'
        "</AppInstaller>"
    )
    bundle = io.BytesIO()
    with zipfile.ZipFile(bundle, "w") as outer:
        for arch in ("x64", "arm64"):
            package = io.BytesIO()
            with zipfile.ZipFile(package, "w") as inner:
                inner.writestr("Kodosi.appinstaller", appinstaller)
            outer.writestr(f"kodosi-{VERSION}-windows-{arch}.msix", package.getvalue())
    return bundle.getvalue()


def generate(
    root: Path,
    package_version: str,
    windows_version: str | None = None,
    browser: bool = True,
    browser_feed_text: str = ENGINE_FEED,
    browser_signature: bytes | None = None,
    site: str = "site",
    key: str | None = None,
    script: Path | None = None,
    appcast: bytes | None = None,
) -> subprocess.CompletedProcess[bytes]:
    release = root / "release"
    release.mkdir(exist_ok=True)
    feed = root / "browser"
    feed.mkdir(exist_ok=True)
    if browser:
        raw = browser_feed_text.encode("utf-8")
        (feed / "engine.json").write_bytes(raw)
        sig = browser_signature if browser_signature is not None else ed25519_sign(TEST_ED25519_SEED, raw)
        (feed / "engine.json.sig").write_text(base64.b64encode(sig).decode() + "\n", encoding="utf-8")
    if windows_version:
        (release / f"Kodosi-{VERSION}.msixbundle").write_bytes(windows_bundle(windows_version))
    (release / f"Kodosi-{VERSION}.dmg").write_bytes(b"disk image")
    (release / f"kodosi_{VERSION}_amd64.deb").write_bytes(debian_package(package_version))
    (release / f"kodosi-{VERSION}-linux-x86_64.tar.gz").write_bytes(b"archive")
    (release / f"kodosi-bin-{VERSION}-1-x86_64.pkg.tar.zst").write_bytes(b"arch package")
    (release / f"kodosi-{VERSION}-android-arm64.apk").write_bytes(b"android package")
    (root / "appcast.xml").write_bytes(appcast if appcast is not None else signed_appcast())
    generator = script or Path(GNUPG["GNUPGHOME"]) / "checkout" / SCRIPT.relative_to(ROOT)
    return subprocess.run(
        [sys.executable, generator, str(release), str(root / site), "--version", VERSION,
         "--appcast", str(root / "appcast.xml"), "--browser", str(feed), "--sign", key or GNUPG["fingerprint"]],
        capture_output=True,
        env=GNUPG,
    )


class UpdateSiteTest(unittest.TestCase):
    def test_the_site_lists_the_release_and_sends_downloads_to_github(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.assertEqual(generate(root, VERSION).returncode, 0)
            site = root / "site"
            packages = (site / "apt/dists/stable/main/binary-amd64/Packages").read_bytes()
            self.assertIn(f"Filename: pool/{VERSION}/kodosi_{VERSION}_amd64.deb".encode(), packages)
            release = (site / "apt/dists/stable/Release").read_text(encoding="utf-8")
            self.assertIn(f" {hashlib.sha256(packages).hexdigest()} {len(packages)} main/binary-amd64/Packages\n", release)
            redirects = (site / "_redirects").read_text(encoding="utf-8")
            download = f"https://github.com/johnkozaris/Kodosi/releases/download/v{VERSION}"
            self.assertIn(f"/download/macos {download}/Kodosi-{VERSION}.dmg 302\n", redirects)
            self.assertIn(f"/download/android {download}/kodosi-{VERSION}-android-arm64.apk 302\n", redirects)
            self.assertIn("/apt/pool/:version/:file https://github.com/johnkozaris/Kodosi/releases/download/v:version/:file 302\n", redirects)
            listing = json.loads((site / "release.json").read_text(encoding="utf-8"))
            self.assertEqual(listing["files"]["linux"]["url"], f"{download}/kodosi_{VERSION}_amd64.deb")
            sums = (root / "release/SHA256SUMS").read_text(encoding="utf-8")
            self.assertIn(f"{hashlib.sha256(b'disk image').hexdigest()}  Kodosi-{VERSION}.dmg\n", sums)
            self.assertEqual({line.split("  ")[1] for line in sums.splitlines()}, RELEASE_FILES)
            keyring = site / "apt/kodosi-archive-keyring.pgp"
            self.assertTrue(verified(keyring, root / "release/SHA256SUMS.asc", root / "release/SHA256SUMS"))
            self.assertTrue(verified(keyring, site / "apt/dists/stable/InRelease"))
            self.assertEqual((site / "macos/appcast.xml").read_bytes(), (root / "appcast.xml").read_bytes())
            self.assertEqual((site / "robots.txt").read_text(encoding="utf-8"), "User-agent: *\nDisallow: /\n")
            self.assertEqual((site / "browser/7/engine.json").read_text(encoding="utf-8"), ENGINE_FEED)
            self.assertTrue((site / "browser/7/engine.json.sig").is_file())

    def test_a_second_run_signs_only_the_release_files(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.assertEqual(generate(root, VERSION).returncode, 0)
            self.assertEqual(generate(root, VERSION, site="site-again").returncode, 0)
            sums = (root / "release/SHA256SUMS").read_text(encoding="utf-8")
            self.assertEqual({line.split("  ")[1] for line in sums.splitlines()}, RELEASE_FILES)
            self.assertTrue(verified(root / "site-again/apt/kodosi-archive-keyring.pgp", root / "release/SHA256SUMS.asc", root / "release/SHA256SUMS"))

    def test_a_signer_outside_the_distributed_keyring_cannot_replace_a_release(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.assertEqual(generate(root, VERSION).returncode, 0)
            sums = root / "release/SHA256SUMS"
            signature = sums.with_suffix(".asc")
            published = (sums.read_bytes(), signature.read_bytes())
            # The real apt keyring trusts the release key, not our otherwise valid disposable signer.
            real_apt_script = Path(GNUPG["GNUPGHOME"]) / "real-apt-checkout" / SCRIPT.relative_to(ROOT)
            result = generate(root, VERSION, windows_version=VERSION, site="rejected", script=real_apt_script)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"keyring", result.stderr)
            self.assertFalse((root / "rejected").exists())
            self.assertEqual((sums.read_bytes(), signature.read_bytes()), published)

    def test_macos_updates_are_bound_to_the_signed_feed_bundle_and_disk_image(self) -> None:
        for reason, appcast in (
            ("unsigned feed", b"<rss/>"),
            ("changed feed", signed_appcast().replace(b"item", b"evil")),
            ("different app", signed_appcast(bundle="com.example.other")),
            ("different image", signed_appcast(image=b"other data")),
        ):
            with self.subTest(reason=reason), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                result = generate(root, VERSION, appcast=appcast)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b"appcast.xml", result.stderr)
                self.assertFalse((root / "site").exists())

    def test_a_browser_feed_with_a_forged_signature_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            result = generate(root, VERSION, browser_signature=bytes(64))
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"browser feed key", result.stderr)
            self.assertFalse((root / "site").exists())

    def test_a_browser_feed_for_another_link_version_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            stale = ENGINE_FEED.replace(f'"link": {ENGINE_LINK}', f'"link": {ENGINE_LINK - 1}')
            result = generate(root, VERSION, browser_feed_text=stale)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"expects link", result.stderr)
            self.assertFalse((root / "site").exists())

    def test_ed25519_verifier_matches_rfc8032_test_vector(self) -> None:
        module = load_site_module()
        pub = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        sig = bytes.fromhex(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155"
            "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        )
        self.assertTrue(module.ed25519_verify(pub, b"", sig))
        self.assertFalse(module.ed25519_verify(pub, b"x", sig))
        self.assertGreater(module.expected_browser_link(), 0)
        self.assertEqual(len(module.expected_browser_key()), 32)

    def test_a_release_without_its_signing_key_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            result = generate(root, VERSION, key="0" * 40)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"could not sign SHA256SUMS", result.stderr)
            self.assertFalse((root / "site").exists())
            self.assertFalse((root / "release/SHA256SUMS.asc").exists())

    def test_a_site_without_the_feed_of_kodosi_browser_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            result = generate(root, VERSION, browser=False)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"engine.json", result.stderr)
            self.assertFalse((root / "site").exists())

    def test_a_package_of_another_version_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            assert_rejected(self, generate(Path(temporary), "1.2.2"))

    def test_a_windows_bundle_gives_the_update_file_that_its_packages_embed(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.assertEqual(generate(root, VERSION, VERSION).returncode, 0)
            site = root / "site"
            appinstaller = (site / "windows/Kodosi.appinstaller").read_text(encoding="utf-8")
            self.assertIn(f'Version="{VERSION}.0"', appinstaller)
            self.assertIn("Content-Type: application/appinstaller", (site / "_headers").read_text(encoding="utf-8"))
            routes = json.loads((site / "_routes.json").read_text(encoding="utf-8"))
            self.assertEqual(routes["include"], ["/windows/Kodosi.appinstaller"])
            worker = (site / "_worker.js").read_text(encoding="utf-8")
            self.assertRegex(worker, r'const MODIFIED = "\w{3}, \d{2} \w{3} \d{4} \d{2}:\d{2}:\d{2} GMT";')
            self.assertEqual((site / "windows/Kodosi.cer").read_bytes(), WINDOWS_CERTIFICATE.read_bytes())
            download = f"https://github.com/johnkozaris/Kodosi/releases/download/v{VERSION}"
            redirects = (site / "_redirects").read_text(encoding="utf-8")
            self.assertIn(f"/download/windows {download}/Kodosi-{VERSION}.msixbundle 302\n", redirects)
            listing = json.loads((site / "release.json").read_text(encoding="utf-8"))
            self.assertEqual(listing["files"]["windows"]["name"], f"Kodosi-{VERSION}.msixbundle")

    def test_a_windows_bundle_of_another_version_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            assert_rejected(self, generate(Path(temporary), VERSION, "1.2.2"))


def assert_rejected(test: unittest.TestCase, result: subprocess.CompletedProcess[bytes]) -> None:
    test.assertNotEqual(result.returncode, 0, "the generator accepted a package of another version")


if __name__ == "__main__":
    unittest.main()
