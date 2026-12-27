#!/usr/bin/env python3
"""Writes the static update site of one release, and the signed SHA256SUMS of its files. What an installed
app would refuse does not get there: a feed that another key signed, or a file of another version."""

from __future__ import annotations

import argparse
import base64
import gzip
import hashlib
import io
import json
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from email.utils import formatdate
from pathlib import Path
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "libs/browser/packaging"))
from browser_package import file_sha256, link_version
from ed25519 import verify

REPOSITORY = "johnkozaris/Kodosi"
# The apps that people have check each feed with the public key in here.
MACOS_KEY = (ROOT / "clients/macos/Config/Release.xcconfig", r"^KODOSI_UPDATE_KEY = (\S+)$")
BROWSER_KEY = (ROOT / "runtime/src/canvas/host/engine/install.rs", r'^const FEED_KEY: &str = "(\S+)";$')
SPARKLE = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
APP_INSTALLER = "{http://schemas.microsoft.com/appx/appinstaller/2021}"
APT_KEY = ROOT / "clients/qt/packaging/linux/kodosi-archive-keyring.pgp"
WINDOWS_CERTIFICATE = ROOT / "clients/qt/packaging/windows/Kodosi.cer"
APP_INSTALLER_WORKER = Path(__file__).resolve().parent / "appinstaller-worker.js"


def bytes_sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def fail(message: str) -> None:
    raise SystemExit(f"generate-update-site: {message}")


def download(version: str) -> str:
    return f"https://github.com/{REPOSITORY}/releases/download/v{version}"


def signed_by(shipped: tuple[Path, str], content: bytes, signature: str | bytes) -> bool:
    source, line = shipped
    key = re.search(line, source.read_text("utf-8"), re.MULTILINE)
    if key is None:
        fail(f"{source} names no public key")
    return verify(base64.b64decode(key[1]), content, base64.b64decode(signature))


def deb_control(path: Path) -> str:
    data = path.read_bytes()
    if not data.startswith(b"!<arch>\n"):
        fail(f"{path.name} is not a Debian package")
    offset = 8
    while offset + 60 <= len(data):
        header = data[offset : offset + 60]
        name = header[:16].decode("ascii").strip().rstrip("/")
        size = int(header[48:58].decode("ascii").strip())
        body = data[offset + 60 : offset + 60 + size]
        offset += 60 + size + size % 2
        if not name.startswith("control.tar"):
            continue
        if name.endswith(".zst"):
            from compression import zstd

            body = zstd.decompress(body)
        with tarfile.open(fileobj=io.BytesIO(body), mode="r:*") as archive:
            member = next(member for member in archive if member.name in ("control", "./control"))
            return archive.extractfile(member).read().decode("utf-8").strip()
    fail(f"{path.name} has no control file")
    return ""


def apt_repository(deb: Path, version: str, apt: Path) -> None:
    control = deb_control(deb)
    if not {f"Version: {version}", "Architecture: amd64"} <= set(control.splitlines()):
        fail(f"{deb.name} is not version {version} for amd64")
    stanza = (
        f"{control}\nFilename: pool/{version}/{deb.name}\n"
        f"Size: {deb.stat().st_size}\nSHA256: {file_sha256(deb)}\n"
    ).encode("utf-8")
    index = apt / "dists/stable/main/binary-amd64"
    index.mkdir(parents=True)
    compressed = gzip.compress(stanza, mtime=0)
    (index / "Packages").write_bytes(stanza)
    (index / "Packages.gz").write_bytes(compressed)
    listing = "".join(
        f" {bytes_sha256(data)} {len(data)} main/binary-amd64/{name}\n"
        for name, data in (("Packages", stanza), ("Packages.gz", compressed))
    )
    (apt / "dists/stable/Release").write_text(
        "Origin: Kodosi\nLabel: Kodosi\nSuite: stable\nCodename: stable\n"
        f"Date: {formatdate(usegmt=True)}\nArchitectures: amd64\nComponents: main\n"
        f"Description: Kodosi\nSHA256:\n{listing}",
        encoding="utf-8",
    )


def windows_appinstaller(bundle: Path, version: str) -> bytes:
    """Each package has the same App Installer file. It points Windows to this bundle."""
    found = set()
    with zipfile.ZipFile(bundle) as outer:
        for name in outer.namelist():
            if name.endswith(".msix"):
                with outer.open(name) as stream, zipfile.ZipFile(stream) as package:
                    found.add(package.read("Kodosi.appinstaller"))
    if len(found) != 1:
        fail(f"the packages in {bundle.name} do not have the same App Installer file")
    [update] = found
    main = ElementTree.fromstring(update).find(f"{APP_INSTALLER}MainBundle")
    if (main.get("Version"), main.get("Uri")) != (f"{version}.0", f"{download(version)}/{bundle.name}"):
        fail(f"the App Installer file in {bundle.name} is not for version {version}")
    return update


def sign(fingerprint: str, source: Path, output: Path, *mode: str) -> None:
    result = subprocess.run(
        ["gpg", "--batch", "--no-tty", "--yes", "--pinentry-mode", "error", "--digest-algo", "SHA512",
         "--local-user", f"{fingerprint}!", *mode, "--output", str(output), str(source)],
    )
    if result.returncode != 0:
        fail(f"gpg could not sign {source.name} with the key {fingerprint}")


def macos_feed(appcast: Path, image: Path, version: str) -> bytes:
    feed = appcast.read_bytes()
    content, _, block = feed.rpartition(b"<!-- sparkle-signatures:\n")
    signature = re.fullmatch(rb"edSignature: (\S+)\nlength: (\d+)\n-->\n", block)
    if signature is None or int(signature[2]) != len(content) or not signed_by(MACOS_KEY, content, signature[1]):
        fail("appcast.xml is not signed with the key inside the Mac app")
    channel = ElementTree.fromstring(content).find("channel")
    if channel.findtext(f"{SPARKLE}bundleIdentifier") != "com.kodosi.desktop":
        fail("appcast.xml does not name the Mac app")
    update = channel.find(f"item/enclosure[@url='{download(version)}/{image.name}']")
    if update is None or not signed_by(MACOS_KEY, image.read_bytes(), update.get(f"{SPARKLE}edSignature", "")):
        fail(f"appcast.xml is not for {image.name}")
    return feed


def browser_feed(folder: Path, site: Path) -> None:
    files = [folder / "engine.json", folder / "engine.json.sig"]
    if not all(path.is_file() for path in files):
        fail(f"{folder} has no engine.json and engine.json.sig")
    feed, signature = (path.read_bytes() for path in files)
    if not signed_by(BROWSER_KEY, feed, signature):
        fail("engine.json is not signed with the key inside Kodosi")
    link = json.loads(feed)["link"]
    if link != link_version():
        fail(f"the feed of Kodosi Browser is for link {link}, but this release expects link {link_version()}")
    (site / "browser" / str(link)).mkdir(parents=True)
    for path in files:
        shutil.copyfile(path, site / "browser" / str(link) / path.name)


def write_site(site: Path, version: str, files: dict[str, Path], appcast: Path, browser: Path) -> None:
    browser_feed(browser, site)
    (site / "macos").mkdir()
    (site / "macos/appcast.xml").write_bytes(macos_feed(appcast, files["macos"], version))
    apt = site / "apt"
    apt_repository(files["linux"], version, apt)
    shutil.copyfile(APT_KEY, apt / "kodosi-archive-keyring.pgp")
    downloads = ["macos", "linux", "android"]
    if "windows" in files:
        (site / "windows").mkdir()
        (site / "windows/Kodosi.appinstaller").write_bytes(windows_appinstaller(files["windows"], version))
        shutil.copyfile(WINDOWS_CERTIFICATE, site / "windows/Kodosi.cer")
        (site / "_headers").write_text(
            "/windows/Kodosi.appinstaller\n  Content-Type: application/appinstaller\n", encoding="utf-8"
        )
        worker = APP_INSTALLER_WORKER.read_text(encoding="utf-8")
        (site / "_worker.js").write_text(worker.replace("__MODIFIED__", formatdate(usegmt=True)), encoding="utf-8")
        (site / "_routes.json").write_text(
            json.dumps({"version": 1, "include": ["/windows/Kodosi.appinstaller"], "exclude": []}) + "\n",
            encoding="utf-8",
        )
        downloads.append("windows")
    (site / "release.json").write_text(
        json.dumps(
            {
                "version": version,
                "files": {
                    platform: {"name": path.name, "url": f"{download(version)}/{path.name}", "sha256": file_sha256(path)}
                    for platform, path in files.items()
                },
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    (site / "robots.txt").write_text("User-agent: *\nDisallow: /\n", encoding="utf-8")
    (site / "_redirects").write_text(
        f"/apt/pool/:version/:file https://github.com/{REPOSITORY}/releases/download/v:version/:file 302\n"
        + "".join(f"/download/{platform} {download(version)}/{files[platform].name} 302\n" for platform in downloads),
        encoding="utf-8",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("release", type=Path, help="the folder with the files of the release")
    parser.add_argument("site", type=Path, help="the folder of the update site to write")
    parser.add_argument("--version", required=True)
    parser.add_argument("--appcast", type=Path, required=True, help="appcast.xml from generate-appcast.sh")
    parser.add_argument(
        "--browser", type=Path, required=True, help="the folder with engine.json and engine.json.sig from generate-engine-feed.py"
    )
    parser.add_argument(
        "--sign", metavar="FINGERPRINT", required=True, help="the OpenPGP key that signs SHA256SUMS and the apt index"
    )
    arguments = parser.parse_args()
    version, release, site = arguments.version, arguments.release, arguments.site
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        fail("the version must be MAJOR.MINOR.PATCH")
    files = {
        "macos": release / f"Kodosi-{version}.dmg",
        "linux": release / f"kodosi_{version}_amd64.deb",
        "linuxArchive": release / f"kodosi-{version}-linux-x86_64.tar.gz",
        "archLinux": release / f"kodosi-bin-{version}-1-x86_64.pkg.tar.zst",
        "android": release / f"kodosi-{version}-android-arm64.apk",
    }
    for path in files.values():
        if not path.is_file():
            fail(f"{path} is missing")
    bundle = release / f"Kodosi-{version}.msixbundle"
    if bundle.is_file():
        files["windows"] = bundle
    if site.exists():
        fail(f"{site} exists; give a new folder")
    site.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=site.parent) as tmp_site, tempfile.TemporaryDirectory(dir=release) as tmp_sums:
        staged = Path(tmp_site) / "site"
        write_site(staged, version, files, arguments.appcast, arguments.browser)
        sums = Path(tmp_sums) / "SHA256SUMS"
        signature = sums.with_suffix(".asc")
        sums.write_text(
            "".join(f"{file_sha256(p)}  {p.name}\n" for p in sorted(release.iterdir())
                    if p.is_file() and p.name not in (sums.name, signature.name)),
            encoding="utf-8",
        )
        index = staged / "apt/dists/stable/InRelease"
        sign(arguments.sign, sums, signature, "--detach-sign", "--armor")
        sign(arguments.sign, index.with_name("Release"), index, "--clearsign")
        keyring = (staged / "apt/kodosi-archive-keyring.pgp").resolve()
        for signed in ((signature, sums), (index,)):
            if subprocess.run(["gpgv", "--keyring", keyring, *signed], check=False).returncode:
                fail(f"{signed[0].name} does not verify with the published apt keyring")
        sums.replace(release / sums.name)
        signature.replace(release / signature.name)
        staged.rename(site)
    print(f"[*] Wrote the update site of {version} in {site}")


if __name__ == "__main__":
    main()
