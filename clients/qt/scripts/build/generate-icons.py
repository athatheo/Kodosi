#!/usr/bin/env python3
"""Write the icon outlines that KIcon draws from the Kodosi icons in clients/icons/svg."""

from __future__ import annotations

import re
import sys
from pathlib import Path

QT = Path(__file__).resolve().parents[2]
ICONS = QT.parent / "icons" / "svg"
OUTPUT = QT / "src" / "qml" / "Controls" / "KIconPaths.qml"
OUTLINE = re.compile(r'<path d="([^"]+)"')
SOLID = ".fill"
# The phone bars' place keys, which the desktop app does not show.
PLACE = "place."


def outline(file: Path) -> str:
    found = OUTLINE.findall(file.read_text(encoding="utf-8"))
    if len(found) != 1:
        raise SystemExit(f"[!] icons: {file.name} must hold one path")
    return found[0]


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
    solids = {key: solid for key, solid in solids.items() if solid != lines[key]}
    OUTPUT.write_text(
        "// Generated from clients/icons/svg. To update it, run python3 clients/qt/scripts/build/generate-icons.py\n"
        "pragma Singleton\n\nimport QtQml\n\nQtObject {\n"
        + table("line", lines)
        + "    // Only the icons whose solid form differs from the line form.\n"
        + table("solid", solids)
        + "}\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
