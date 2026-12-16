#!/usr/bin/env python3
"""Writes the static update site of one release, and the signed SHA256SUMS of its files."""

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
import tarfile
import tempfile
import zipfile
from email.utils import formatdate
from xml.etree import ElementTree
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REPOSITORY = "johnkozaris/Kodosi"
APT_KEY = ROOT / "clients/qt/packaging/linux/kodosi-archive-keyring.pgp"
WINDOWS_CERTIFICATE = ROOT / "clients/qt/packaging/windows/Kodosi.cer"
MACOS_CONFIG = ROOT / "clients/macos/Config/Release.xcconfig"
SPARKLE = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
BROWSER_LINK = ROOT / "libs/browser/crate/src/link.rs"
BROWSER_ENGINE = ROOT / "runtime/src/canvas/engine.rs"
APP_INSTALLER_WORKER = Path(__file__).resolve().parent / "appinstaller-worker.js"

_ED_P = (1 << 255) - 19
_ED_L = (1 << 252) + 27742317777372353535851937790883648493
_ED_D = (-121665 * pow(121666, _ED_P - 2, _ED_P)) % _ED_P
_ED_I = pow(2, (_ED_P - 1) // 4, _ED_P)


def _ed_add(
    a: tuple[int, int, int, int], b: tuple[int, int, int, int]
) -> tuple[int, int, int, int]:
    x1, y1, z1, t1 = a
    x2, y2, z2, t2 = b
    aa = (y1 - x1) * (y2 - x2) % _ED_P
    bb = (y1 + x1) * (y2 + x2) % _ED_P
    cc = 2 * _ED_D * t1 * t2 % _ED_P
    dd = 2 * z1 * z2 % _ED_P
    ee = (bb - aa) % _ED_P
    ff = (dd - cc) % _ED_P
    gg = (dd + cc) % _ED_P
    hh = (bb + aa) % _ED_P
    return (ee * ff % _ED_P, gg * hh % _ED_P, ff * gg % _ED_P, ee * hh % _ED_P)


def _ed_mul(scalar: int, point: tuple[int, int, int, int]) -> tuple[int, int, int, int]:
    acc = (0, 1, 1, 0)
    cur = point
    while scalar > 0:
        if scalar & 1:
            acc = _ed_add(acc, cur)
        cur = _ed_add(cur, cur)
        scalar >>= 1
    return acc


def _ed_decode(encoded: bytes) -> tuple[int, int, int, int] | None:
    if len(encoded) != 32:
        return None
    y = int.from_bytes(encoded, "little")
    sign = y >> 255
    y &= (1 << 255) - 1
    if y >= _ED_P:
        return None
    u = (y * y - 1) % _ED_P
    v = (_ED_D * y * y + 1) % _ED_P
    x2 = u * pow(v, _ED_P - 2, _ED_P) % _ED_P
    if x2 == 0:
        if sign:
            return None
        x = 0
    else:
        x = pow(x2, (_ED_P + 3) // 8, _ED_P)
        if (x * x - x2) % _ED_P != 0:
            x = (x * _ED_I) % _ED_P
        if (x * x - x2) % _ED_P != 0:
            return None
        if (x & 1) != sign:
            x = _ED_P - x
    return (x, y, 1, x * y % _ED_P)


_ED_BY = 4 * pow(5, _ED_P - 2, _ED_P) % _ED_P
_ED_B = _ed_decode(_ED_BY.to_bytes(32, "little"))
assert _ED_B is not None


def ed25519_verify(public_key: bytes, message: bytes | Path, signature: bytes) -> bool:
    if len(public_key) != 32 or len(signature) != 64:
        return False
    r_bytes, s_bytes = signature[:32], signature[32:]
    s = int.from_bytes(s_bytes, "little")
    if s >= _ED_L:
        return False
    a_point = _ed_decode(public_key)
    r_point = _ed_decode(r_bytes)
    if a_point is None or r_point is None:
        return False
    digest = hashlib.sha512(r_bytes + public_key)
    if isinstance(message, Path):
        with message.open("rb") as stream:
            while chunk := stream.read(1024 * 1024):
                digest.update(chunk)
    else:
        digest.update(message)
    h = int.from_bytes(digest.digest(), "little") % _ED_L
    lhs = _ed_mul(s, _ED_B)
    rhs = _ed_add(r_point, _ed_mul(h, a_point))
    return (lhs[0] * rhs[2] - rhs[0] * lhs[2]) % _ED_P == 0 and (lhs[1] * rhs[2] - rhs[1] * lhs[2]) % _ED_P == 0


def expected_browser_link() -> int:
    match = re.search(r"pub const VERSION:\s*u32\s*=\s*(\d+)\s*;", BROWSER_LINK.read_text("utf-8"))
    if match is None:
        fail(f"could not read VERSION from {BROWSER_LINK}")
    return int(match.group(1))


def expected_browser_key() -> bytes:
    match = re.search(r'const FEED_KEY:\s*&str\s*=\s*"([^"]+)"\s*;', BROWSER_ENGINE.read_text("utf-8"))
    if match is None:
        fail(f"could not read FEED_KEY from {BROWSER_ENGINE}")
    return base64.b64decode(match.group(1), validate=True)


def file_sha256(path: Path) -> str:
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def bytes_sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def fail(message: str) -> None:
    raise SystemExit(f"generate-update-site: {message}")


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
            for member in archive.getmembers():
                if member.name in ("control", "./control"):
                    control = archive.extractfile(member)
                    if control:
                        return control.read().decode("utf-8").strip()
    fail(f"{path.name} has no control file")
    return ""


def apt_repository(deb: Path, version: str, apt: Path) -> None:
    control = deb_control(deb)
    fields = dict(re.findall(r"^([A-Za-z-]+): (.*)$", control, re.MULTILINE))
    if fields.get("Version") != version or fields.get("Architecture") != "amd64":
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
    with zipfile.ZipFile(bundle) as outer:
        names = [name for name in outer.namelist() if name.endswith(".msix")]
        embedded = set()
        for name in names:
            with outer.open(name) as stream, zipfile.ZipFile(stream) as package:
                embedded.add(package.read("Kodosi.appinstaller"))
    if len(embedded) != 1:
        fail(f"the packages in {bundle.name} do not embed one App Installer file")
    data = embedded.pop()
    main = ElementTree.fromstring(data).find("{http://schemas.microsoft.com/appx/appinstaller/2021}MainBundle")
    if main is None or main.get("Version") != f"{version}.0" or not main.get("Uri", "").endswith(f"/{bundle.name}"):
        fail(f"the App Installer file in {bundle.name} is not for version {version}")
    return data


def sign(fingerprint: str, source: Path, output: Path, *mode: str) -> None:
    result = subprocess.run(
        ["gpg", "--batch", "--no-tty", "--yes", "--pinentry-mode", "error", "--digest-algo", "SHA512",
         "--local-user", f"{fingerprint}!", *mode, "--output", str(output), str(source)],
    )
    if result.returncode != 0:
        fail(f"gpg could not sign {source.name} with the key {fingerprint}")


def browser_feed(folder: Path) -> tuple[int, list[Path]]:
    feed, signature = folder / "engine.json", folder / "engine.json.sig"
    if not feed.is_file() or not signature.is_file():
        fail(f"{folder} has no engine.json and engine.json.sig")
    try:
        raw = feed.read_bytes()
        content = json.loads(raw.decode("utf-8"))
        engines, link = content["engines"], content["link"]
        signed = base64.b64decode(signature.read_text("utf-8").strip(), validate=True)
    except (ValueError, KeyError) as error:
        fail(f"the feed of Kodosi Browser cannot be read: {error}")
    if not engines or len(signed) != 64 or type(link) is not int:
        fail("the feed of Kodosi Browser has no engine, no signature or no version of the link")
    expected_link = expected_browser_link()
    if link != expected_link:
        fail(f"the feed of Kodosi Browser is for link {link}, but this release expects link {expected_link}")
    if not ed25519_verify(expected_browser_key(), raw, signed):
        fail("engine.json.sig does not verify with Kodosi's browser feed key")
    return link, [feed, signature]


def macos_feed(appcast: Path, image: Path, download: str) -> bytes:
    setting = re.search(r"^KODOSI_UPDATE_KEY\s*=\s*(\S+)$", MACOS_CONFIG.read_text("utf-8"), re.MULTILINE)
    if setting is None:
        fail(f"could not read KODOSI_UPDATE_KEY from {MACOS_CONFIG}")
    raw = appcast.read_bytes()
    content, _, block = raw.rpartition(b"<!-- sparkle-signatures:\n")
    fields = re.fullmatch(rb"edSignature: (\S+)\nlength: ([0-9]+)\n-->\n", block)
    if not fields or fields[2] != str(len(content)).encode("ascii"):
        fail("appcast.xml has no valid Sparkle signature block")
    try:
        key = base64.b64decode(setting[1], validate=True)
        signature = base64.b64decode(fields[1], validate=True)
        if not ed25519_verify(key, content, signature):
            fail("appcast.xml does not verify with Kodosi's update key")
        channel = ElementTree.fromstring(content).find("channel")
        if channel is None or channel.findtext(SPARKLE + "bundleIdentifier") != "com.kodosi.desktop":
            fail("appcast.xml does not name Kodosi's bundle identifier")
        url = f"{download}/{image.name}"
        enclosure = next((item for item in channel.findall("item/enclosure") if item.get("url") == url), None)
        if enclosure is None or enclosure.get("length") != str(image.stat().st_size):
            fail(f"appcast.xml does not describe {image.name}")
        signature = base64.b64decode(enclosure.get(SPARKLE + "edSignature", ""), validate=True)
        if not ed25519_verify(key, image, signature):
            fail(f"{image.name} does not match the signature in appcast.xml")
    except (ValueError, ElementTree.ParseError) as error:
        fail(f"the macOS feed cannot be read: {error}")
    return raw


def write_site(site: Path, version: str, files: dict[str, Path], appcast: Path, browser: Path) -> None:
    link, engine_feed = browser_feed(browser)
    download = f"https://github.com/{REPOSITORY}/releases/download/v{version}"
    (site / "macos").mkdir(parents=True)
    (site / "macos/appcast.xml").write_bytes(macos_feed(appcast, files["macos"], download))
    (site / "browser" / str(link)).mkdir(parents=True)
    for path in engine_feed:
        shutil.copyfile(path, site / "browser" / str(link) / path.name)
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
                    platform: {"name": path.name, "url": f"{download}/{path.name}", "sha256": file_sha256(path)}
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
        + "".join(f"/download/{platform} {download}/{files[platform].name} 302\n" for platform in downloads),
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
        # Verify as a client, against the keyring we distribute, not the signer's keychain.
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
