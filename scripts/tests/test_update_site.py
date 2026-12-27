from __future__ import annotations

import base64
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/release"))
from ed25519 import BASE, ORDER, hashed, pack, times, verify

SCRIPT = ROOT / "scripts/release/generate-update-site.py"
KEYRING = "clients/qt/packaging/linux/kodosi-archive-keyring.pgp"
LINK = "libs/browser/crate/src/link.rs"
SHIPPED_KEYS = ("clients/macos/Config/Release.xcconfig", "runtime/src/canvas/host/engine/install.rs")
COPIED = (
    "scripts/release/generate-update-site.py", "scripts/release/ed25519.py", "scripts/release/appinstaller-worker.js",
    "libs/browser/packaging/browser_package.py", LINK, "clients/qt/packaging/windows/Kodosi.cer", KEYRING, *SHIPPED_KEYS,
)
VERSION = "1.2.3"
DOWNLOAD = f"https://github.com/johnkozaris/Kodosi/releases/download/v{VERSION}"


class Signer:
    """A private key that only the tests know."""

    def __init__(self, seed: bytes) -> None:
        digest = hashlib.sha512(seed).digest()
        self.secret = int.from_bytes(digest[:32], "little") & (2**254 - 8) | 2**254
        self.prefix = digest[32:]
        self.key = pack(times(self.secret, BASE))

    def sign(self, message: bytes) -> str:
        nonce = hashed(self.prefix, message)
        start = pack(times(nonce, BASE))
        end = (nonce + hashed(start, self.key, message) * self.secret) % ORDER
        return base64.b64encode(start + end.to_bytes(32, "little")).decode()


OURS, OTHER = Signer(b"ours"), Signer(b"other")


def appcast(version: str = VERSION, app: str = "com.kodosi.desktop", signer: Signer = OURS) -> bytes:
    feed = (
        '<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel>'
        f"<sparkle:bundleIdentifier>{app}</sparkle:bundleIdentifier>"
        f'<item><enclosure url="{DOWNLOAD}/Kodosi-{version}.dmg" sparkle:edSignature="{signer.sign(b"disk image")}"/></item>'
        "</channel></rss>"
    ).encode()
    return feed + f"<!-- sparkle-signatures:\nedSignature: {signer.sign(feed)}\nlength: {len(feed)}\n-->\n".encode()


def app_installer(version: str) -> str:
    template = (ROOT / "clients/qt/packaging/windows/Kodosi.appinstaller.in").read_text("utf-8")
    return template.replace("@KODOSI_MSIX_VERSION@", f"{version}.0").replace("@PROJECT_VERSION@", version)


def debian_package(version: str = VERSION, processor: str = "amd64") -> bytes:
    control = f"Package: kodosi\nVersion: {version}\nArchitecture: {processor}\nDescription: Kodosi\n".encode()
    packed = io.BytesIO()
    with tarfile.open(fileobj=packed, mode="w:gz") as archive:
        info = tarfile.TarInfo("./control")
        info.size = len(control)
        archive.addfile(info, io.BytesIO(control))
    result = b"!<arch>\n"
    for name, data in (("debian-binary", b"2.0\n"), ("control.tar.gz", packed.getvalue())):
        result += f"{name:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(data):<10}`\n".encode() + data + b"\n" * (len(data) % 2)
    return result


def windows_bundle(x64: str = VERSION, arm64: str = VERSION) -> bytes:
    bundle = io.BytesIO()
    with zipfile.ZipFile(bundle, "w") as outer:
        for processor, version in (("x64", x64), ("arm64", arm64)):
            package = io.BytesIO()
            with zipfile.ZipFile(package, "w") as inner:
                inner.writestr("Kodosi.appinstaller", app_installer(version))
            outer.writestr(f"kodosi-{processor}.msix", package.getvalue())
    return bundle.getvalue()


class UpdateSiteTest(unittest.TestCase):
    """apt, Windows and the installed apps read the site. Only keys they trust may sign it."""

    def setUp(self) -> None:
        # The socket of gpg-agent needs a short path.
        folder = tempfile.TemporaryDirectory(prefix="kg", dir="/tmp" if os.name == "posix" else None)
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.env = {**os.environ, "GNUPGHOME": str(self.root / "gpg")}
        (self.root / "gpg").mkdir(mode=0o700)
        self.addCleanup(subprocess.run, ["gpgconf", "--kill", "gpg-agent"], env=self.env, capture_output=True)
        self.keys = [self.key(name) for name in ("published", "other")]
        self.checkout = self.root / "checkout"
        for name in COPIED:
            (self.checkout / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, self.checkout / name)
        exported = subprocess.check_output(["gpg", "--export", self.keys[0]], env=self.env)
        (self.checkout / KEYRING).write_bytes(exported)
        for name in SHIPPED_KEYS:
            source = (self.checkout / name).read_text("utf-8")
            [shipped] = set(re.findall(r"\b[A-Za-z0-9+/]{43}=", source))
            (self.checkout / name).write_text(source.replace(shipped, base64.b64encode(OURS.key).decode()), "utf-8")
        self.release = self.root / "release"
        self.files = {
            f"Kodosi-{VERSION}.dmg": b"disk image",
            f"kodosi_{VERSION}_amd64.deb": debian_package(),
            f"kodosi-{VERSION}-linux-x86_64.tar.gz": b"archive",
            f"kodosi-bin-{VERSION}-1-x86_64.pkg.tar.zst": b"arch package",
            f"kodosi-{VERSION}-android-arm64.apk": b"android package",
            f"Kodosi-{VERSION}.msixbundle": windows_bundle(),
        }
        self.link = (ROOT / LINK).read_text("utf-8").partition("VERSION: u32 = ")[2].partition(";")[0]
        engines = f'{{"link": {self.link}}}'.encode()
        self.feeds = {"engine.json": engines, "engine.json.sig": OURS.sign(engines).encode(), "appcast.xml": appcast()}
        self.prepare({})

    def prepare(self, changed: dict[str, bytes]) -> None:
        """Puts a good release there, with these files in place of its own."""
        shutil.rmtree(self.release, ignore_errors=True)
        self.release.mkdir()
        for folder, files in ((self.release, self.files), (self.root, self.feeds)):
            for name, data in files.items():
                (folder / name).write_bytes(changed.get(name, data))

    def key(self, name: str) -> str:
        subprocess.run(
            ["gpg", "--batch", "--pinentry-mode", "loopback", "--passphrase", "", "--quick-gen-key", name, "ed25519", "sign"],
            env=self.env, check=True, capture_output=True,
        )
        listed = subprocess.check_output(["gpg", "--batch", "--with-colons", "--list-secret-keys", name], env=self.env, text=True)
        return next(line.split(":")[9] for line in listed.splitlines() if line.startswith("fpr:"))

    def generate(self, site: Path, key: str) -> subprocess.CompletedProcess[bytes]:
        return subprocess.run(
            [sys.executable, self.checkout / SCRIPT.relative_to(ROOT), self.release, site, "--version", VERSION,
             "--appcast", self.root / "appcast.xml", "--browser", self.root, "--sign", key],
            capture_output=True, env=self.env,
        )

    def signed(self, *files: Path) -> bool:
        checked = subprocess.run(["gpgv", "--keyring", self.checkout / KEYRING, *files], env=self.env, capture_output=True)
        return checked.returncode == 0

    def test_the_site_says_where_everything_is_and_only_the_published_key_signs_it(self) -> None:
        site = self.root / "site"
        result = self.generate(site, self.keys[0])
        self.assertEqual(result.returncode, 0, result.stderr)
        packages = (site / "apt/dists/stable/main/binary-amd64/Packages").read_bytes()
        self.assertIn(f"Filename: pool/{VERSION}/kodosi_{VERSION}_amd64.deb".encode(), packages)
        index = (site / "apt/dists/stable/Release").read_text(encoding="utf-8")
        self.assertIn(f" {hashlib.sha256(packages).hexdigest()} {len(packages)} main/binary-amd64/Packages\n", index)
        redirects = (site / "_redirects").read_text(encoding="utf-8")
        for platform, name in (("macos", f"Kodosi-{VERSION}.dmg"), ("windows", f"Kodosi-{VERSION}.msixbundle")):
            self.assertIn(f"/download/{platform} {DOWNLOAD}/{name} 302\n", redirects)
        listing = json.loads((site / "release.json").read_text(encoding="utf-8"))
        self.assertEqual(listing["files"]["linux"]["url"], f"{DOWNLOAD}/kodosi_{VERSION}_amd64.deb")
        self.assertEqual((site / "windows/Kodosi.appinstaller").read_text(encoding="utf-8"), app_installer(VERSION))
        self.assertEqual((site / "macos/appcast.xml").read_bytes(), self.feeds["appcast.xml"])
        for name in ("engine.json", "engine.json.sig"):
            self.assertEqual((site / f"browser/{self.link}" / name).read_bytes(), self.feeds[name])

        sums, signature = self.release / "SHA256SUMS", self.release / "SHA256SUMS.asc"
        listed = dict(reversed(line.split("  ")) for line in sums.read_text(encoding="utf-8").splitlines())
        self.assertEqual(listed, {name: hashlib.sha256(data).hexdigest() for name, data in self.files.items()})
        self.assertTrue(self.signed(signature, sums))
        self.assertTrue(self.signed(site / "apt/dists/stable/InRelease"))

        published = (sums.read_bytes(), signature.read_bytes())
        self.assertNotEqual(self.generate(self.root / "rejected", self.keys[1]).returncode, 0)
        self.assertFalse((self.root / "rejected").exists())
        self.assertEqual((sums.read_bytes(), signature.read_bytes()), published)

    def test_a_release_that_the_installed_apps_would_refuse_is_not_written(self) -> None:
        image, debian, bundle = f"Kodosi-{VERSION}.dmg", f"kodosi_{VERSION}_amd64.deb", f"Kodosi-{VERSION}.msixbundle"
        engines = self.feeds["engine.json"]
        older = b'{"link": 1}'
        for why, changed, words in (
            ("the Mac feed is not signed", {"appcast.xml": b"<rss/>"}, "key inside the Mac app"),
            ("another key signed the Mac feed", {"appcast.xml": appcast(signer=OTHER)}, "key inside the Mac app"),
            ("the Mac feed changed", {"appcast.xml": appcast().replace(b"item", b"idem")}, "key inside the Mac app"),
            ("the Mac feed is for another app", {"appcast.xml": appcast(app="com.example")}, "does not name the Mac app"),
            ("the Mac feed is for an older version", {"appcast.xml": appcast("1.2.2")}, f"not for {image}"),
            ("the disk image is not the one in the feed", {image: b"made again"}, f"not for {image}"),
            ("another key signed the browser feed", {"engine.json.sig": OTHER.sign(engines).encode()}, "key inside Kodosi"),
            ("the browser feed is for another link",
             {"engine.json": older, "engine.json.sig": OURS.sign(older).encode()}, "expects link"),
            ("the Debian package is older", {debian: debian_package("1.2.2")}, f"not version {VERSION}"),
            ("the Debian package is for ARM", {debian: debian_package(processor="arm64")}, "for amd64"),
            ("the Windows packages are older", {bundle: windows_bundle("1.2.2", "1.2.2")}, f"not for version {VERSION}"),
            ("one Windows package is older", {bundle: windows_bundle(arm64="1.2.2")}, "the same App Installer file"),
        ):
            with self.subTest(why):
                self.prepare(changed)
                site = self.root / why
                result = self.generate(site, self.keys[0])
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(words, result.stderr.decode())
                self.assertFalse(site.exists())
                self.assertFalse((self.release / "SHA256SUMS").exists())


class SignatureTest(unittest.TestCase):
    def test_signatures_are_verified_as_the_standard_says(self) -> None:
        # RFC 8032, section 7.1, test 3.
        key = bytes.fromhex("fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025")
        signature = bytes.fromhex(
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac"
            "18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a"
        )
        self.assertTrue(verify(key, bytes.fromhex("af82"), signature))
        self.assertFalse(verify(key, bytes.fromhex("af83"), signature))
        self.assertFalse(verify(OURS.key, bytes.fromhex("af82"), signature))


if __name__ == "__main__":
    unittest.main()
