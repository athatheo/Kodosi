#!/usr/bin/env python3
"""Write the icon outlines that KIcon draws from the Kodosi icons in clients/icons/svg."""

from __future__ import annotations

import re
import sys
from pathlib import Path

QT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(QT.parent / "icons"))
import icons

SOURCES = QT / "src"
OUTPUT = SOURCES / "qml" / "Controls" / "KIconPaths.qml"
QUOTED = re.compile(r"[\"'`]([a-z0-9][a-z0-9.-]*)[\"'`]")


def named() -> set[str]:
    names: set[str] = set()
    for file in SOURCES.rglob("*"):
        if file.suffix in {".qml", ".cpp", ".hpp", ".js"} and file != OUTPUT:
            names.update(QUOTED.findall(file.read_text(encoding="utf-8")))
    return names


def table(name: str, outlines: dict[str, str]) -> str:
    rows = ",\n".join(f'        "{key}": "{outlines[key]}"' for key in sorted(outlines))
    return f"    readonly property var {name}: ({{\n{rows}\n    }})\n"


def paths() -> str:
    used = named()
    # The phone bars' place keys are not in the desktop app.
    names = [name for name in icons.names() if not name.startswith(icons.PLACE)]
    # Code that names an icon in data, such as a step's icon, names the solid form by its file name.
    lines = {name: icons.outline(name) for name in names if name in used}
    solids = {
        key: solid
        for key in lines
        if not key.endswith(icons.SOLID) and (solid := icons.outline(f"{key}{icons.SOLID}")) != lines[key]
    }
    return (
        "// Generated from clients/icons/svg for the icons that the app's code names. To update it, run\n"
        "// python3 clients/qt/scripts/build/generate-icons.py\n"
        "pragma Singleton\n\nimport QtQml\n\nQtObject {\n"
        + table("line", lines)
        + "    // Only the icons whose solid form differs from the line form.\n"
        + table("solid", solids)
        + "}\n"
    )


if __name__ == "__main__":
    icons.publish(__doc__, {OUTPUT: paths().encode()})
