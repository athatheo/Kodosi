#!/usr/bin/env python3
"""Add the texts of the last Mac and iPhone builds to the string catalogs.
--remove-gone also removes texts that the builds no longer have; run it after building both apps.
--check changes nothing and fails when a catalog lacks texts of the last builds."""

import json
import plistlib
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

CLIENTS = Path(__file__).resolve().parent.parent.parent
APPS = {
    "macos": ("KodosiDesktop.xcodeproj", "KodosiDesktop"),
    "ios": ("KodosiMobile.xcodeproj", "KodosiMobile"),
}
CORE_PACKAGES = {
    "macos": ("KodosiDesktopCore", "KodosiDesktopCore"),
    "ios": ("KodosiMobileCore", "KodosiMobileCore"),
}
MORE_CATALOGS = {
    "ios": (
        ("Resources/AppShortcuts.xcstrings", "KodosiMobile", "KodosiMobile"),
        ("Resources/AppShortcuts.xcstrings", "KodosiMobileCore", "KodosiMobileCore"),
        ("Talk/Localizable.xcstrings", "KodosiMobile", "KodosiTalk"),
        ("Resources/Share.xcstrings", "KodosiMobile", "KodosiShare"),
        ("Resources/Share.xcstrings", "KodosiMobileCore", "KodosiMobileCore"),
    ),
}


def intermediates(folder: str, project: str, scheme: str) -> list[Path]:
    if not (CLIENTS / folder / project / "project.pbxproj").exists():
        return []
    roots: list[Path] = []
    local_intermediates = CLIENTS / folder / "build/DerivedData/Build/Intermediates.noindex"
    if local_intermediates.is_dir():
        roots.append(local_intermediates)
        return roots
    default_dd = Path.home() / "Library/Developer/Xcode/DerivedData"
    if default_dd.is_dir():
        expected_workspace = (CLIENTS / folder / project).resolve()
        prefix = f"{project.removesuffix('.xcodeproj')}-"
        for dd_dir in sorted(default_dd.glob(f"{prefix}*"), key=lambda p: p.stat().st_mtime, reverse=True):
            info_plist = dd_dir / "info.plist"
            candidate = dd_dir / "Build/Intermediates.noindex"
            if not (info_plist.is_file() and candidate.is_dir()):
                continue
            try:
                workspace = plistlib.loads(info_plist.read_bytes()).get("WorkspacePath")
            except Exception:
                continue
            if workspace and Path(workspace).resolve() == expected_workspace:
                roots.append(candidate)
                return roots
    command = ["xcodebuild", "-project", project, "-scheme", scheme, "-showBuildSettings", "-json"]
    output = subprocess.run(command, cwd=CLIENTS / folder, capture_output=True, text=True, check=True)
    root = Path(json.loads(output.stdout)[0]["buildSettings"]["OBJROOT"])
    if root.is_dir() and root not in roots:
        roots.append(root)
    return roots


def newest_texts(roots: list[Path], project: str, target: str) -> list[Path]:
    builds = [
        build
        for root in roots
        for build in root.glob(f"{project}.build/*/{target}*.build")
        if build.name in (f"{target}.build", f"{target}-t.build")
    ]
    builds = [(max(path.stat().st_mtime for path in files), files) for build in builds if (files := list(build.rglob("*.stringsdata")))]
    return max(builds)[1] if builds else []


def main() -> int:
    args = sys.argv[1:]
    remove_gone = "--remove-gone" in args
    check = "--check" in args
    selected = APPS
    if "--app" in args:
        app_name = args[args.index("--app") + 1]
        selected = {app_name: APPS[app_name]}
    roots = {folder: intermediates(folder, *app) for folder, app in selected.items()}
    if remove_gone and not all(roots.values()):
        print("Build both apps before --remove-gone.", file=sys.stderr)
        return 1
    catalogs: dict[Path, list[Path]] = {}
    for folder, folder_roots in roots.items():
        if not folder_roots:
            continue
        catalog = CLIENTS / folder / "Resources/Localizable.xcstrings"
        catalogs.setdefault(catalog, []).extend(newest_texts(folder_roots, selected[folder][1], selected[folder][1]))
        if folder in CORE_PACKAGES:
            catalogs.setdefault(catalog, []).extend(newest_texts(folder_roots, *CORE_PACKAGES[folder]))
        for name, project, target in MORE_CATALOGS.get(folder, ()):
            catalogs.setdefault(CLIENTS / folder / name, []).extend(newest_texts(folder_roots, project, target))
        for module in (CLIENTS / "apple/Sources").glob("*/Resources/Localizable.xcstrings"):
            texts = newest_texts(folder_roots, "KodosiApple", module.parent.parent.name)
            catalogs.setdefault(module, []).extend(texts)
    if not catalogs:
        print("Build the Mac or the iPhone app first.", file=sys.stderr)
        return 1
    behind = []
    for catalog, texts in sorted(catalogs.items()):
        if not texts:
            continue
        with tempfile.TemporaryDirectory() as folder:
            target = Path(folder) / catalog.name if check else catalog
            if check:
                shutil.copyfile(catalog, target)
            command = ["xcrun", "xcstringstool", "sync", str(target), "--stringsdata", *map(str, texts)]
            subprocess.run(command if remove_gone else [*command, "--skip-marking-strings-stale"], check=True)
            if check and json.loads(target.read_text()) != json.loads(catalog.read_text()):
                behind.append(catalog)
        if not check:
            print(f"{catalog.relative_to(CLIENTS.parent)}: {len(texts)} files of texts")
    for catalog in behind:
        print(f"{catalog.relative_to(CLIENTS.parent)} misses texts of the last build: run python3 clients/apple/scripts/sync-string-catalogs.py.", file=sys.stderr)
    return 1 if behind else 0


if __name__ == "__main__":
    sys.exit(main())
