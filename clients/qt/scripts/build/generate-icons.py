#!/usr/bin/env python3
"""Write the icon outlines that KIcon draws from the Kodosi icons in clients/icons/svg.

Only the icons whose whole name the app's code holds in quotes ship, so run it again after the code
names another icon.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

QT = Path(__file__).resolve().parents[2]
ICONS = QT.parent / "icons" / "svg"
SOURCES = QT / "src"
OUTPUT = SOURCES / "qml" / "Controls" / "KIconPaths.qml"
OUTLINE = re.compile(r'<path d="([^"]+)"')
QUOTED = re.compile(r"[\"'`]([a-z0-9][a-z0-9.-]*)[\"'`]")
SOLID = ".fill"
# The phone bars' place keys, which the desktop app does not show.
PLACE = "place."


def outline(file: Path) -> str:
    found = OUTLINE.findall(file.read_text(encoding="utf-8"))
    if len(found) != 1:
        raise SystemExit(f"[!] icons: {file.name} must hold one path")
    return found[0]


def named() -> set[str]:
    names: set[str] = set()
    for file in SOURCES.rglob("*"):
        if file.suffix in {".qml", ".cpp", ".hpp", ".js"} and file != OUTPUT:
            names.update(QUOTED.findall(file.read_text(encoding="utf-8")))
    return names


def table(name: str, outlines: dict[str, str]) -> str:
    rows = ",\n".join(f'        "{key}": "{outlines[key]}"' for key in sorted(outlines))
    return f"    readonly property var {name}: ({{\n{rows}\n    }})\n"


def main() -> None:
    if len(sys.argv) != 1:
        raise SystemExit("[!] icons: this generator accepts no arguments")
    lines: dict[str, str] = {}
    solids: dict[str, str] = {}
    for file in ICONS.glob("*.svg"):
        key = file.stem
        if key.startswith(PLACE):
            continue
        if key.endswith(SOLID):
            solids[key.removesuffix(SOLID)] = outline(file)
        else:
            lines[key] = outline(file)
    if unknown := sorted(solids.keys() - lines.keys()):
        raise SystemExit(f"[!] icons: a solid form without its line form: {', '.join(unknown)}")
    used = named()
    lines = {key: line for key, line in lines.items() if key in used}
    solids = {key: solid for key, solid in solids.items() if key in lines and solid != lines[key]}
    OUTPUT.write_text(
        "// Generated from clients/icons/svg for the icons that the app's code names. To update it, run\n"
        "// python3 clients/qt/scripts/build/generate-icons.py\n"
        "pragma Singleton\n\nimport QtQml\n\nQtObject {\n"
        + table("line", lines)
        + "    // Only the icons whose solid form differs from the line form.\n"
        + table("solid", solids)
        + "}\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
