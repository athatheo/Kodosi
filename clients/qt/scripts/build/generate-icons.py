#!/usr/bin/env python3
"""Write the icon outlines that KIcon draws from the Kodosi icons in clients/icons/svg."""

from __future__ import annotations

import sys
from pathlib import Path

QT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(QT.parent / "icons"))
import icons

OUTPUT = QT / "src" / "qml" / "Controls" / "KIconPaths.qml"


def table(name: str, outlines: dict[str, str]) -> str:
    rows = ",\n".join(f'        "{key}": "{outlines[key]}"' for key in sorted(outlines))
    return f"    readonly property var {name}: ({{\n{rows}\n    }})\n"


def paths() -> str:
    # The phone bars' place keys are not in the desktop app.
    names = [name for name in icons.names() if not name.startswith(icons.PLACE)]
    lines = {name: icons.outline(name) for name in names if not name.endswith(icons.SOLID)}
    solids = {key: solid for key in lines if (solid := icons.outline(f"{key}{icons.SOLID}")) != lines[key]}
    return (
        "// Generated from clients/icons/svg. To update it, run python3 clients/qt/scripts/build/generate-icons.py\n"
        "pragma Singleton\n\nimport QtQml\n\nQtObject {\n"
        + table("line", lines)
        + "    // Only the icons whose solid form differs from the line form.\n"
        + table("solid", solids)
        + "}\n"
    )


if __name__ == "__main__":
    icons.publish(__doc__, {OUTPUT: paths().encode()})
