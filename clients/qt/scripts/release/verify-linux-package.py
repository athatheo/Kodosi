#!/usr/bin/env python3
"""Check a Debian, portable or Arch package of Kodosi."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from package_evidence import translation_files, verify_rust_licenses, verify_source_identity
from release_source import product_version, source_identity

ROOT = Path(__file__).resolve().parents[2]
GHOSTTY = ROOT.parents[1] / "third_party/ghostty"
KINDS = {".deb": "deb", ".tar.gz": "tgz", ".pkg.tar.zst": "arch"}
DOC = "usr/share/doc/kodosi"
PRIVATE = "usr/lib/kodosi"
WEB_ENGINE_PROCESS = f"{PRIVATE}/libexec/QtWebEngineProcess"
DESKTOP = "usr/share/applications/com.kodosi.Kodosi.desktop"
METAINFO = "usr/share/metainfo/com.kodosi.Kodosi.metainfo.xml"
PLUGINS = (
    "plugins/networkinformation/libqnetworkmanager.so",
    "plugins/platforms/libqxcb.so",
    "plugins/platforms/libqwayland.so",
    "plugins/platforms/libqoffscreen.so",
    "plugins/platformthemes/libqgtk3.so",
    "plugins/platformthemes/libqxdgdesktopportal.so",
    "qml/QtQuick/Controls/libqtquickcontrols2plugin.so",
)
DEBIAN_DEPENDENCIES = ("libopengl0", "libxi6", "libxtst6", "desktop-file-utils", "xdg-desktop-portal", "xdg-utils")


class PackageError(Exception):
    pass


def fail(message: str) -> None:
    raise PackageError(message)


def run(*command: str) -> str:
    environment = {key: value for key, value in os.environ.items() if key != "LD_LIBRARY_PATH"}
    result = subprocess.run(
        command,
        env=environment,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if result.returncode != 0:
        fail(f"{' '.join(command)} failed: {(result.stderr or result.stdout).strip()}")
    return result.stdout


def extract(package: Path, kind: str, stage: Path, version: str) -> Path:
    if kind == "deb":
        run("dpkg-deb", "-x", str(package), str(stage))
        return stage
    if kind == "arch":
        run("tar", "--zstd", "-xf", str(package), "-C", str(stage))
        return stage
    run("tar", "-xzf", str(package), "-C", str(stage))
    root = stage / f"kodosi-{version}-Linux"
    if not root.is_dir():
        fail(f"the archive has no folder kodosi-{version}-Linux")
    return root


def same(root: Path, name: str, source: Path) -> None:
    path = root / name
    if not path.is_file():
        fail(f"{name} is missing")
    if path.read_bytes() != source.read_bytes():
        fail(f"{name} differs from {source}")


def check_source_identity(root: Path, checkout: dict[str, object]) -> None:
    identity = root / DOC / "provenance/source-identity.json"
    if not identity.is_file():
        fail(f"{DOC}/provenance/source-identity.json is missing")
    try:
        verify_source_identity(identity.read_bytes(), checkout)
    except ValueError as error:
        fail(str(error))


def check_rust_licenses(packaged: Path, generated: Path) -> None:
    try:
        verify_rust_licenses(
            {
                path.relative_to(packaged).as_posix(): path.read_bytes()
                for path in packaged.rglob("*")
                if path.is_file()
            },
            generated,
        )
    except ValueError as error:
        fail(str(error))


def check_evidence(root: Path, build_dir: Path) -> None:
    check_rust_licenses(root / DOC / "rust", build_dir / "generated/rust-dependency-licenses")
    check_rust_licenses(root / DOC / "screen", build_dir / "generated/screen-helper/notices")
    check_rust_licenses(root / DOC / "desktop", build_dir / "generated/desktop-helper/notices")
    same(root, f"{PRIVATE}/bin/kodosi-desktop.sha256", build_dir / "generated/desktop-helper/bin/kodosi-desktop.sha256")
    same(root, f"{PRIVATE}/bin/kodosi-desktop", build_dir / "generated/desktop-helper/bin/kodosi-desktop")
    same(root, f"{DOC}/provenance/dependencies.lock.json", ROOT / "dependencies.lock.json")

    for name in ("LICENSE", "LICENSE-GHOSTTY", "LinuxGhostty.ref", "THIRD_PARTY_NOTICES.md"):
        same(root, f"{DOC}/ghostty/{name}", GHOSTTY / name)
    inventory = GHOSTTY / "ThirdPartyNotices/linux-vt-inventory.json"
    same(root, f"{DOC}/ghostty/linux-vt-inventory.json", inventory)
    texts = {
        notice
        for component in json.loads(inventory.read_text(encoding="utf-8"))["components"]
        for notice in component["notices"]
    } - {"LICENSE-GHOSTTY"}
    folder = root / DOC / "ghostty/ThirdPartyNotices/licenses"
    packaged = {path.name for path in folder.iterdir()} if folder.is_dir() else set()
    if packaged != texts:
        fail(
            "the Ghostty license texts differ from linux-vt-inventory.json: "
            f"missing {sorted(texts - packaged)}, extra {sorted(packaged - texts)}"
        )
    for name in sorted(texts):
        same(
            root,
            f"{DOC}/ghostty/ThirdPartyNotices/licenses/{name}",
            GHOSTTY / "ThirdPartyNotices/licenses" / name,
        )

    for source in sorted((ROOT / "packaging/licenses/provider-icons").iterdir()):
        same(root, f"usr/share/licenses/kodosi-qt/provider-icons/{source.name}", source)
    for source in sorted((ROOT.parents[1] / "clients/assets/fonts").glob("*.txt")):
        same(root, f"usr/share/licenses/kodosi-qt/fonts/{source.name}", source)
    same(
        root,
        f"{DOC}/NATIVE-DESKTOP-INTEGRATION-NOTICE.txt",
        ROOT / "packaging/linux/NATIVE-DESKTOP-INTEGRATION-NOTICE.txt",
    )
    run(
        sys.executable,
        str(ROOT / "scripts/release/verify-native-license-evidence.py"),
        "--installed-root",
        str(root),
    )


def check_debian_dependencies(package: Path) -> None:
    depends = run("dpkg-deb", "-f", str(package), "Depends").strip().split(", ")
    names = {item.split(" ", 1)[0] for item in depends}
    missing = [name for name in DEBIAN_DEPENDENCIES if name not in names]
    if missing:
        fail(f"the package does not depend on {', '.join(missing)}")


def check_files(root: Path, qt_version: str, webengine_version: str) -> None:
    for name in (
        "usr/bin/kodosi",
        "usr/bin/kodosi-qt",
        f"{PRIVATE}/bin/kodosi",
        f"{PRIVATE}/bin/kodosi-qt",
        f"{PRIVATE}/bin/kodosi-screen",
        f"{PRIVATE}/bin/kodosi-desktop",
        f"{PRIVATE}/bin/agent-browser",
        WEB_ENGINE_PROCESS,
    ):
        path = root / name
        if not path.is_file() or not os.access(path, os.X_OK):
            fail(f"{name} is missing or is not executable")
    for name in (
        f"{PRIVATE}/bin/qt.conf",
        f"{PRIVATE}/bin/DocumentViews/index.html",
        f"{PRIVATE}/bin/DocumentViews/content-security-policy.txt",
        f"{PRIVATE}/bin/DocumentViews/licenses.md",
        f"{PRIVATE}/bin/NotesViews/index.html",
        f"{PRIVATE}/bin/CodeViews/index.html",
        f"{PRIVATE}/bin/CodeViews/content-security-policy.txt",
        f"{PRIVATE}/bin/CodeViews/licenses.md",
        f"{DOC}/agent-browser/LICENSE",
        DESKTOP,
        METAINFO,
        "usr/share/icons/hicolor/256x256/apps/com.kodosi.Kodosi.png",
        *(f"{PRIVATE}/lib/libQt6{module}.so.{qt_version}" for module in ("Core", "DBus", "Widgets")),
        f"{PRIVATE}/lib/libQt6WebEngineCore.so.{webengine_version}",
        *(f"{PRIVATE}/{plugin}" for plugin in PLUGINS),
        f"{PRIVATE}/resources/qtwebengine_resources.pak",
        f"{PRIVATE}/translations/qtwebengine_locales/en-US.pak",
        *(
            f"{PRIVATE}/translations/{name}"
            for name in translation_files(ROOT / "i18n", ROOT / ".tools/Qt/gcc_64/translations")
        ),
    ):
        if not (root / name).is_file():
            fail(f"{name} is missing")
    settings = (root / PRIVATE / "bin/qt.conf").read_text(encoding="utf-8").splitlines()
    for line in ("Prefix = ../../..", f"LibraryExecutables = {PRIVATE.removeprefix('usr/')}/libexec", f"Data = {PRIVATE.removeprefix('usr/')}"):
        if line not in settings:
            fail(f"{PRIVATE}/bin/qt.conf has no line {line!r}")
    same(root, f"{PRIVATE}/libexec/qt.conf", root / PRIVATE / "bin/qt.conf")
    outside = sorted(path.name for path in (root / "usr").iterdir() if path.name not in {"bin", "lib", "share"})
    if outside:
        fail(f"the package puts files outside usr/bin, usr/lib and usr/share: {', '.join(outside)}")
    escaped = sorted(
        path.name
        for path in (root / "usr/lib").iterdir()
        if path.name.startswith(("libQt6", "libicu"))
    )
    if escaped:
        fail(f"the Qt or ICU runtime is outside {PRIVATE}: {', '.join(escaped)}")


def check_repository(package: Path, root: Path) -> None:
    same(root, "etc/apt/sources.list.d/kodosi.sources", ROOT / "packaging/linux/kodosi.sources")
    same(root, "etc/apt/keyrings/kodosi-archive-keyring.pgp", ROOT / "packaging/linux/kodosi-archive-keyring.pgp")
    same(root, "etc/apparmor.d/kodosi", ROOT / "packaging/linux/apparmor/kodosi")
    if run("dpkg-deb", "-I", str(package), "postinst") != (ROOT / "packaging/linux/postinst").read_text("utf-8"):
        fail("the postinst of the package differs from packaging/linux/postinst")
    if run("dpkg-deb", "-I", str(package), "conffiles") != (ROOT / "packaging/linux/conffiles").read_text("utf-8"):
        fail("the conffiles of the package differ from packaging/linux/conffiles")


def check_links(root: Path) -> None:
    cli = root / PRIVATE / "bin/kodosi"
    if not re.search(r"^\s*Class:\s+ELF64$", run("readelf", "-h", str(cli)), re.MULTILINE):
        fail(f"{PRIVATE}/bin/kodosi is not a 64-bit ELF program")
    private = os.path.normpath(root / PRIVATE) + os.sep
    for name in (f"{PRIVATE}/bin/kodosi", f"{PRIVATE}/bin/kodosi-qt", f"{PRIVATE}/bin/kodosi-screen", f"{PRIVATE}/bin/kodosi-desktop", WEB_ENGINE_PROCESS, *(f"{PRIVATE}/{plugin}" for plugin in PLUGINS)):
        output = run("ldd", str(root / name))
        if "not found" in output:
            fail(f"{name} needs a library that the system and the package do not have:\n{output}")
        for line in output.splitlines():
            if "libQt6" not in line and "libicu" not in line:
                continue
            fields = line.split()
            target = fields[2] if len(fields) > 2 and fields[1] == "=>" else ""
            if not os.path.normpath(target).startswith(private):
                fail(f"{name} links a library outside {PRIVATE}: {line.strip()}")


def check_home(root: Path) -> None:
    home = str(Path.home()).encode("utf-8")
    for path in sorted(root.rglob("*")):
        if path.is_symlink() or not path.is_file():
            continue
        data = path.read_bytes()
        if (start := data.find(home)) >= 0:
            end = min(position for position in (data.find(b"\0", start), data.find(b"\n", start), len(data)) if position >= 0)
            named = data[start:end][:300].decode("utf-8", "replace")
            fail(f"{path.relative_to(root).as_posix()} names the home folder of the build: {named}")


def check_desktop(root: Path) -> None:
    lines = (root / DESKTOP).read_text(encoding="utf-8").splitlines()
    for line in ("Exec=kodosi-qt %u", "MimeType=x-scheme-handler/kodosi;"):
        if line not in lines:
            fail(f"{DESKTOP} has no line {line!r}")
    run("desktop-file-validate", str(root / DESKTOP))
    run("update-desktop-database", str(root / "usr/share/applications"))
    cache = (root / "usr/share/applications/mimeinfo.cache").read_text(encoding="utf-8")
    if not re.search(r"^x-scheme-handler/kodosi=.*com\.kodosi\.Kodosi\.desktop", cache, re.MULTILINE):
        fail("the desktop file does not open kodosi:// links")
    run("appstreamcli", "validate", "--no-net", str(root / METAINFO))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path, help="a .deb, .tar.gz or .pkg.tar.zst file")
    parser.add_argument(
        "--build-dir",
        required=True,
        type=Path,
        help="the release build folder that has the generated Rust license inventory",
    )
    arguments = parser.parse_args()
    package = arguments.package.resolve()
    kind = next((kind for suffix, kind in KINDS.items() if package.name.endswith(suffix)), None)
    try:
        if kind is None or not package.is_file():
            fail("the package must be an existing .deb, .tar.gz or .pkg.tar.zst file")
        try:
            checkout = source_identity(ROOT)
            version = product_version(ROOT)
            frameworks = json.loads((ROOT / "dependencies.lock.json").read_bytes())["frameworks"]
            qt_version = frameworks["qt"]["version"]
            webengine_version = frameworks["qtwebengine"]["version"]
        except (OSError, ValueError, KeyError) as error:
            fail(f"cannot read the checkout: {error}")
        (ROOT / "build").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="package-check-", dir=ROOT / "build") as stage:
            root = extract(package, kind, Path(stage), version)
            check_source_identity(root, checkout)
            check_evidence(root, arguments.build_dir.resolve())
            if kind == "deb":
                check_debian_dependencies(package)
                check_repository(package, root)
            check_files(root, qt_version, webengine_version)
            check_links(root)
            check_home(root)
            check_desktop(root)
    except PackageError as error:
        raise SystemExit(f"Linux package error: {package.name}: {error}") from None
    print(f"Linux package checked: {package.name}")


if __name__ == "__main__":
    main()
