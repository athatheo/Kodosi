from __future__ import annotations

import argparse
import re
import shutil
import sys
from collections.abc import Iterable
from pathlib import Path

SVG = Path(__file__).resolve().parent / "svg"
ROOT = SVG.parents[3]
SOLID = ".fill"
PLACE = "place."
FILE = re.compile(
    r'<svg xmlns="http://www\.w3\.org/2000/svg" viewBox="0 0 24 24" width="24" height="24">'
    r'<path d="([MLHVCQZ0-9. -]+)" fill="#[0-9A-F]{6}"/></svg>\s*'
)


def names() -> list[str]:
    stems = [path.stem for path in sorted(SVG.glob("*.svg"))]
    lines = {stem for stem in stems if not stem.startswith(PLACE) and not stem.endswith(SOLID)}
    solids = {stem.removesuffix(SOLID) for stem in stems if stem.endswith(SOLID)}
    if unpaired := sorted(lines ^ solids):
        raise SystemExit(f"These icons lack their line or their solid form in clients/assets/icons/svg: {', '.join(unpaired)}")
    return stems


def outline(name: str) -> str:
    path = SVG / f"{name}.svg"
    found = FILE.fullmatch(path.read_text(encoding="utf-8"))
    if not found:
        raise SystemExit(f"{path} is not one filled path on the 24-point grid.")
    return found.group(1)


def publish(about: str, files: dict[Path, bytes], owned: Iterable[Path] = ()) -> None:
    parser = argparse.ArgumentParser(description=about)
    parser.add_argument("--check", action="store_true", help="write nothing, and fail if a file differs")
    owned = list(owned)
    if not parser.parse_args().check:
        for folder in owned:
            shutil.rmtree(folder, ignore_errors=True)
        for path, data in files.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        return
    present = {path for folder in owned for path in folder.rglob("[!.]*") if path.is_file()}
    differ = {path for path, data in files.items() if not path.is_file() or path.read_bytes() != data}
    if stale := sorted(differ | (present - files.keys())):
        generator = Path(sys.argv[0]).resolve().relative_to(ROOT)
        listed = "".join(f"\n  {path.relative_to(ROOT)}" for path in stale)
        raise SystemExit(
            f"These files differ from what {generator} writes:{listed}\nRun python3 {generator} to write them again."
        )
