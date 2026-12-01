#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path

from canonical_json import canonical_json


ROOT = Path(__file__).resolve().parents[2]
QT_MODULES = (
    "qtbase",
    "qtdeclarative",
    "qtsvg",
    "qtwayland",
    "qtpositioning",
    "qtwebchannel",
    "qtmultimedia",
    "qtwebengine",
)
SBOM_FORMATS = {
    "spdx": "spdx-tag-value",
    "spdx.json": "spdx-json",
    "cdx.json": "cyclonedx-json",
}
# Qt WebEngine uses an independent version number and ships Chromium in a separate SBOM.
WEBENGINE_SBOMS = ("qtwebengine", "qtwebengine-chromium-webengine")
QT_ARCHIVE_SHA256 = {
    "qtbase": "cd837bb9fd631e20439a04eaa0c2f252f19ad92fdf5adf10229d0fbc2fab2d53",
    "qtdeclarative": "91853e52d7ba958bfd85ea46b5efcf4a3b28b02e7bcd0e7c97a7b797ed6d1ecc",
    "qtsvg": "6a7157a9a0556a129ae6582c7fbe57a0d6c0b83083cfcbd38d5d4a93b30c46e1",
    "qtwayland": "226cafcfd3b8c009f178d157d0772f902f6ee693ee39d219aba50eef0473c143",
    "qtpositioning": "8d8a27660c52c45ad71ab552968c1b073912cd09a4eb864ef67b7d6133e74fef",
    "qtwebchannel": "1bbaf9a23f807f3d1dd749b85bd9c145e8ee9ca9361e00b2321897904209d09e",
    "qtmultimedia": "5a125bc2bede8c6512296e0f3204a9922741fd144fcae7d4a66b3c007bb125e3",
}
# Qt WebEngine is published separately as a Qt repository extension.
QT_WEBENGINE_ARCHIVE = (
    "https://download.qt.io/online/qtsdkrepository/all_os/extensions/qtwebengine/6121/61400/src_doc_examples/"
    "extensions.qtwebengine.6121.61400.src/6.12.1-0-202611261246qtwebengine-everywhere-src-6.140.0.tar.xz",
    "3a2e0225bb1a65795dcbd4b150279085d19d956a",
    "dcaf1b9e65457ae04d36964676db928e191de4023e56b9001aa1cd0b18c65e69",
)
# Qt Multimedia ships these FFmpeg libraries.
FFMPEG_LIBRARIES = ("libavcodec", "libavutil", "libswresample")
REQUIRED_FFMPEG_LICENSES = {"LICENSE.md", "COPYING.LGPLv2.1"}
REQUIRED_QT_LICENSES = {
    "GPL-2.0-only.txt",
    "GPL-3.0-only.txt",
    "LGPL-3.0-only.txt",
    "Qt-GPL-exception-1.0.txt",
}


def fail(message: str) -> None:
    raise SystemExit(f"native license evidence error: {message}")


def file_sha256(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def load_json(path: Path) -> tuple[dict, bytes]:
    try:
        payload = path.read_bytes()
        value = json.loads(payload)
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as error:
        fail(f"cannot read {path}: {error}")
    if not isinstance(value, dict):
        fail(f"{path} must contain a JSON object")
    return value, payload


def require_relative_file(root: Path, relative: str) -> Path:
    candidate = Path(relative)
    if (
        candidate.is_absolute()
        or ".." in candidate.parts
        or candidate.as_posix() != relative
    ):
        fail(f"unsafe evidence path: {relative}")
    path = root / candidate
    if path.is_symlink() or not path.is_file():
        fail(f"evidence is not a regular file: {relative}")
    return path


def read_soname(path: Path) -> str:
    result = subprocess.run(
        ["readelf", "-d", str(path)],
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if result.returncode != 0:
        fail(f"cannot inspect ELF metadata for {path.name}: {result.stderr.strip()}")
    match = re.search(r"\(SONAME\).*\[([^]]+)\]", result.stdout)
    if not match:
        fail(f"ELF library has no SONAME: {path.name}")
    return match.group(1)


def verify_committed_files(license_root: Path, manifest: dict, qt_version: str, ffmpeg_version: str) -> None:
    rows = manifest.get("committedFiles")
    if not isinstance(rows, list) or not rows:
        fail("committed evidence file list is malformed")
    expected: set[str] = set()
    for row in rows:
        if (
            not isinstance(row, dict)
            or set(row) != {"path", "sha256", "source"}
            or not isinstance(row["path"], str)
            or not isinstance(row["sha256"], str)
            or not re.fullmatch(r"[0-9a-f]{64}", row["sha256"])
            or row["source"] not in {*QT_MODULES, "icu", "ffmpeg"}
        ):
            fail("committed evidence row is malformed")
        if row["path"] in expected:
            fail(f"duplicate committed evidence path: {row['path']}")
        expected.add(row["path"])
        path = require_relative_file(license_root, row["path"])
        if file_sha256(path) != row["sha256"]:
            fail(f"committed evidence digest changed: {row['path']}")
    actual = {
        path.relative_to(license_root).as_posix()
        for base in (
            license_root / "qt" / qt_version,
            license_root / "icu" / "73.2",
            license_root / "ffmpeg" / ffmpeg_version,
        )
        for path in base.rglob("*")
        if path.is_file() or path.is_symlink()
    }
    if actual != expected:
        fail("committed native license evidence file set changed")
    qt_licenses = {
        Path(path).name
        for path in expected
        if path.startswith(f"qt/{qt_version}/LICENSES/")
    }
    if not REQUIRED_QT_LICENSES.issubset(qt_licenses):
        fail("required Qt LGPL/GPL license texts are missing")
    ffmpeg_licenses = {Path(path).name for path in expected if path.startswith(f"ffmpeg/{ffmpeg_version}/")}
    if not REQUIRED_FFMPEG_LICENSES.issubset(ffmpeg_licenses):
        fail("required FFmpeg license texts are missing")
    if any("LicenseRef-Qt-Commercial" in path for path in expected):
        fail("commercial Qt license text must not be redistributed as entitlement")
    icu_names = {
        Path(path).name for path in expected if path.startswith("icu/73.2/")
    }
    if not {"LICENSE", "license.html", "README.txt"}.issubset(icu_names):
        fail("ICU license and copyright evidence is incomplete")


def verify_source_archives(manifest: dict, qt_version: str, ffmpeg: dict) -> None:
    release = f"https://download.qt.io/official_releases/qt/{qt_version.rsplit('.', 1)[0]}/{qt_version}"
    expected = {
        module: (
            f"{release}/submodules/{module}-everywhere-src-{qt_version}.tar.xz",
            f"v{qt_version}",
            sha256,
        )
        for module, sha256 in QT_ARCHIVE_SHA256.items()
    } | {
        "qtwebengine": QT_WEBENGINE_ARCHIVE,
        "ffmpeg": (ffmpeg["source"], f"n{ffmpeg['version']}", ffmpeg["sha256"]),
        "icu": (
            "https://github.com/unicode-org/icu/releases/download/"
            "release-73-2/icu4c-73_2-src.tgz",
            "release-73-2",
            "818a80712ed3caacd9b652305e01afc7fa167e6f2e94996da44b90c2ab604ce1",
        ),
    }
    rows = manifest.get("sourceArchives")
    if not isinstance(rows, list) or len(rows) != len(expected):
        fail("source archive evidence is malformed")
    measured: dict[str, tuple[str, str, str]] = {}
    for row in rows:
        if (
            not isinstance(row, dict)
            or set(row) != {"name", "url", "ref", "sha256"}
            or not isinstance(row["name"], str)
            or not isinstance(row["url"], str)
            or not isinstance(row["ref"], str)
            or not isinstance(row["sha256"], str)
            or not re.fullmatch(r"[0-9a-f]{64}", row["sha256"])
        ):
            fail("source archive evidence row is malformed")
        measured[row["name"]] = (row["url"], row["ref"], row["sha256"])
    if measured != expected:
        fail("native license source archive metadata changed")


def verify_sboms(root: Path, folder: str, manifest: dict, qt_version: str, webengine_version: str) -> None:
    qt = manifest.get("qt")
    if (
        not isinstance(qt, dict)
        or set(qt) != {
            "version",
            "webEngineVersion",
            "binaryDistribution",
            "modules",
            "sboms",
        }
        or qt["version"] != qt_version
        or qt["webEngineVersion"] != webengine_version
        or qt["binaryDistribution"] != "linux_gcc_64"
        or qt["modules"] != list(QT_MODULES)
        or not isinstance(qt["sboms"], list)
    ):
        fail("Qt evidence identity is malformed")
    expected_names = {
        f"{module}-{qt_version}.{suffix}"
        for module in QT_MODULES
        if module != "qtwebengine"
        for suffix in SBOM_FORMATS
    } | {
        f"{part}-{webengine_version}.{suffix}"
        for part in WEBENGINE_SBOMS
        for suffix in SBOM_FORMATS
    }
    actual_names: set[str] = set()
    for row in qt["sboms"]:
        if (
            not isinstance(row, dict)
            or set(row) != {"filename", "format", "module", "sha256"}
            or row["module"] not in QT_MODULES
            or not isinstance(row["filename"], str)
            or not row["filename"].startswith(f"{row['module']}-")
            or not isinstance(row["sha256"], str)
            or not re.fullmatch(r"[0-9a-f]{64}", row["sha256"])
        ):
            fail("Qt SBOM evidence row is malformed")
        suffix = next((suffix for suffix in SBOM_FORMATS if row["filename"].endswith(f".{suffix}")), None)
        if suffix is None or SBOM_FORMATS[suffix] != row["format"]:
            fail(f"Qt SBOM format is inconsistent: {row['filename']}")
        actual_names.add(row["filename"])
        sbom = require_relative_file(root, f"{folder}/{row['filename']}")
        if file_sha256(sbom) != row["sha256"]:
            fail(f"Qt SBOM digest changed: {folder}/{row['filename']}")
    if actual_names != expected_names:
        fail("Qt SBOM file set is incomplete")


def verify_packaged_evidence(
    license_root: Path,
    manifest_path: Path,
    manifest: dict,
    installed_root: Path,
    qt_version: str,
    ffmpeg_version: str,
) -> None:
    packaged_manifest = require_relative_file(
        installed_root,
        "usr/share/doc/kodosi/provenance/native-license-evidence.json",
    )
    if packaged_manifest.read_bytes() != manifest_path.read_bytes():
        fail("packaged native evidence manifest differs")
    for row in manifest["committedFiles"]:
        source = license_root / row["path"]
        relative = Path(row["path"])
        if relative.parts[:2] == ("qt", qt_version):
            destination = Path("usr/share/doc/kodosi/qt").joinpath(
                *relative.parts[2:]
            )
        elif relative.parts[:2] == ("icu", "73.2"):
            destination = Path("usr/share/doc/kodosi/icu").joinpath(
                *relative.parts[2:]
            )
        elif relative.parts[:2] == ("ffmpeg", ffmpeg_version):
            destination = Path("usr/share/doc/kodosi/ffmpeg").joinpath(
                *relative.parts[2:]
            )
        else:
            fail(f"unsupported packaged evidence path: {row['path']}")
        packaged = require_relative_file(installed_root, destination.as_posix())
        if packaged.read_bytes() != source.read_bytes():
            fail(f"packaged native evidence differs: {row['path']}")


def verify_runtime(installed_root: Path, manifest: dict, qt_version: str, webengine_version: str) -> None:
    runtime = manifest.get("deployedRuntime")
    if (
        not isinstance(runtime, dict)
        or set(runtime)
        != {"qtLibraries", "icuLibraries", "ffmpegLibraries", "plugins", "qmlPlugins"}
    ):
        fail("deployed runtime evidence is malformed")
    private_root = installed_root / "usr/lib/kodosi"
    for key, pattern in (
        ("plugins", "plugins/**/*.so"),
        ("qmlPlugins", "qml/**/*.so"),
    ):
        expected = runtime[key]
        if not isinstance(expected, list) or not all(
            isinstance(path, str) for path in expected
        ):
            fail(f"deployed {key} evidence is malformed")
        actual = sorted(
            path.relative_to(private_root).as_posix()
            for path in private_root.glob(pattern)
            if path.is_file()
        )
        if actual != expected:
            fail(f"deployed {key} set differs from native evidence")
    for key, prefix, versions in (
        ("qtLibraries", "libQt6", (qt_version, webengine_version)),
        ("icuLibraries", "libicu", ("73.2",)),
    ):
        rows = runtime[key]
        if not isinstance(rows, list):
            fail(f"deployed {key} evidence is malformed")
        expected: dict[str, str] = {}
        modules: set[str] = set()
        for row in rows:
            required = {"filename", "soname"}
            if key == "qtLibraries":
                required.add("module")
            if not isinstance(row, dict) or set(row) != required:
                fail(f"deployed {key} row is malformed")
            if key == "qtLibraries":
                if row["module"] not in QT_MODULES:
                    fail("deployed Qt module evidence is malformed")
                modules.add(row["module"])
            expected[row["filename"]] = row["soname"]
        actual_paths = sorted(
            path
            for version in versions
            for path in (private_root / "lib").glob(f"{prefix}*.so.{version}")
            if path.is_file()
        )
        actual = {path.name: read_soname(path) for path in actual_paths}
        if actual != expected:
            fail(f"deployed {key} SONAME/version set differs from native evidence")
        if key == "qtLibraries" and modules != set(QT_MODULES):
            fail("deployed Qt module evidence is incomplete")
    rows = runtime["ffmpegLibraries"]
    if not isinstance(rows, list) or not all(
        isinstance(row, dict) and set(row) == {"filename", "soname"} for row in rows
    ):
        fail("deployed ffmpegLibraries evidence is malformed")
    actual = {
        path.name: read_soname(path)
        for library in FFMPEG_LIBRARIES
        for path in sorted((private_root / "lib").glob(f"{library}.so.*.*.*"))
        if path.is_file() and not path.is_symlink()
    }
    if actual != {row["filename"]: row["soname"] for row in rows}:
        fail("deployed ffmpegLibraries SONAME/version set differs from native evidence")
    icu = manifest.get("icu")
    if not isinstance(icu, dict) or icu != {"version": "73.2"}:
        fail("ICU evidence identity is malformed")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--manifest",
        type=Path,
        default=ROOT / "packaging/licenses/native-license-evidence.json",
    )
    parser.add_argument(
        "--license-root",
        type=Path,
        default=ROOT / "packaging/licenses",
    )
    parser.add_argument("--qt-root", type=Path)
    parser.add_argument("--dependencies", type=Path, default=ROOT / "dependencies.lock.json")
    parser.add_argument("--installed-root", type=Path)
    arguments = parser.parse_args()

    manifest, payload = load_json(arguments.manifest)
    if payload != canonical_json(manifest):
        fail("native evidence manifest is not canonical JSON")
    if manifest.get("schemaVersion") != 1 or set(manifest) != {
        "schemaVersion",
        "qt",
        "icu",
        "sourceArchives",
        "committedFiles",
        "deployedRuntime",
    }:
        fail("native evidence manifest schema is unsupported")
    dependencies, _ = load_json(arguments.dependencies)
    try:
        qt_version = dependencies["frameworks"]["qt"]["version"]
        webengine_version = dependencies["frameworks"]["qtwebengine"]["version"]
        ffmpeg = dependencies["frameworks"]["ffmpeg"]
        ffmpeg_version = ffmpeg["version"]
    except (KeyError, TypeError) as error:
        fail(f"Qt or FFmpeg dependency pin is malformed: {error}")
    if qt_version != manifest["qt"]["version"]:
        fail("native evidence Qt version differs from dependencies.lock.json")

    if arguments.installed_root is None:
        verify_source_archives(manifest, qt_version, ffmpeg)
        verify_committed_files(arguments.license_root.resolve(strict=True), manifest, qt_version, ffmpeg_version)
        qt_root = arguments.qt_root or ROOT / ".tools/Qt/gcc_64"
        verify_sboms(qt_root.resolve(strict=True), "sbom", manifest, qt_version, webengine_version)
        print(f"Qt {qt_version}, Qt WebEngine {webengine_version} and ICU 73.2 native license/SBOM evidence verified")
        return
    installed_root = arguments.installed_root.resolve(strict=True)
    verify_sboms(installed_root, "usr/share/doc/kodosi/qt/sbom", manifest, qt_version, webengine_version)
    verify_packaged_evidence(
        arguments.license_root.resolve(strict=True),
        arguments.manifest.resolve(strict=True),
        manifest,
        installed_root,
        qt_version,
        ffmpeg_version,
    )
    verify_runtime(installed_root, manifest, qt_version, webengine_version)
    print(f"Qt {qt_version}, Qt WebEngine {webengine_version} and ICU 73.2 native license/SBOM evidence of the package verified")


if __name__ == "__main__":
    main()
