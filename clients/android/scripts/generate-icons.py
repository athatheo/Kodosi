#!/usr/bin/env python3
"""Write the Kodosi icons that the Android app shows, from clients/icons/svg: the AppSymbol enum
with each icon's outlines, and the notification icon as a vector drawable.

Run it after an icon changes, and after a change of the names below:
    python3 clients/android/scripts/generate-icons.py"""

from __future__ import annotations

import re
from pathlib import Path

ANDROID = Path(__file__).resolve().parent.parent
ICONS = ANDROID.parent / "icons" / "svg"
MAIN = ANDROID / "app" / "src" / "main"
SYMBOLS_FILE = MAIN / "java" / "com" / "kodosi" / "mobile" / "ui" / "AppSymbol.kt"
NOTIFICATION_FILE = MAIN / "res" / "drawable" / "ic_notification.xml"
HOW = "Generated from clients/icons/svg. To write it again: python3 clients/android/scripts/generate-icons.py"

# Each name in AppSymbol, and the icon that it shows.
SYMBOLS = {
    "TERMINAL": "terminal",
    "PROJECTS": "projects",
    "FRIENDS": "friends",
    "SETTINGS": "settings",
    "DOSI": "dosi",
    "NOTES": "notes",
    "ADD": "add",
    "BACK": "chevron-left",
    "FORWARD": "chevron-right",
    "MORE": "more",
    "SEND": "send",
    "CANVAS": "canvas",
    "CLOSE": "close",
    "FOLDER": "folder",
    "KEYBOARD": "keyboard",
    "HIDE_KEYBOARD": "hide-keyboard",
    "COMPOSE": "compose",
    "REFRESH": "refresh",
    "STOP": "stop-circle",
    "CHECK": "check",
    "TASKS": "tasks",
    "REPOSITORY": "repository",
    "CHAT": "chat",
    "INFO": "info",
    "FILE": "doc",
    "BROWSER": "browser-a",
    "DISPLAY": "display",
    "WINDOW": "window",
    "SHRINK": "shrink",
    "LOCK": "lock",
    "COMPUTER": "machines",
    "LAPTOP": "laptop",
    "PHONE": "phone",
    "PERSON": "person",
    "KEY": "key",
    "APPEARANCE": "appearance",
    "SUN": "sun",
    "MOON": "moon",
    "BOLT": "bolt",
    "UNRESTRICTED": "unrestricted",
    "WAND": "wand",
    "LANGUAGE": "language",
    "NOTIFICATIONS": "bell",
    "TEXT_SIZE": "text-size",
    "SHEET": "sheet",
    "PRESENTATION": "presentation",
    "CHEVRONS": "chevrons",
    "CHEVRON_DOWN": "chevron-down",
    "STACK": "stack",
    "SEARCH": "search",
    "TEXT": "doc-plain",
    "HASH": "hash",
    "BRACES": "braces",
    "LIST": "lines",
    "CODE": "code",
    "DIFF": "diff",
    "PICTURE": "picture",
    "QR_CODE": "qr",
    "ARROW_LEFT": "arrow-left",
    "ARROW_UP": "arrow-up",
    "ARROW_DOWN": "arrow-down",
    "ARROW_RIGHT": "arrow-right",
    "PENCIL": "edit",
    "SPARKLE": "agent",
    "CLOCK": "clock",
    "UNSHARED": "unshared",
    "OFFLINE": "offline",
    "RECORDING": "recording",
    "WARNING": "warning",
    "CAUTION": "shield-warning",
    "WAVE": "wave",
    "ASK": "ask",
    "MIC": "mic",
    "SPEAKER": "speaker",
    "COPY": "copy",
    "BOX": "checkbox",
    "CHECKED_BOX": "checked",
    "PLACE_SESSIONS": "place.sessions",
    "PLACE_NOTES": "place.notes",
    "PLACE_DOSI": "place.dosi",
    "PLACE_PROJECTS": "place.projects",
    "PLACE_MACHINES": "place.machines",
    "PLACE_SETTINGS": "place.settings",
    "PLACE_MORE": "place.more",
}
NOTIFICATION = "terminal.fill"

OUTLINE = re.compile(
    r'<svg xmlns="http://www\.w3\.org/2000/svg" viewBox="0 0 24 24" width="24" height="24">'
    r'<path d="([MLHVCQZ0-9. -]+)" fill="#[0-9A-F]{6}"/></svg>\s*'
)
LINE_LENGTH = 120


def outline(icon: str) -> str:
    """The one outline of an icon. An icon with another shape of file needs a change here first."""
    path = ICONS / f"{icon}.svg"
    found = OUTLINE.fullmatch(path.read_text(encoding="utf-8"))
    if not found:
        raise SystemExit(f"{path} is not one filled path on the 24-point grid.")
    return found.group(1)


def literal(data: str, indent: int) -> str:
    """Path data as a Kotlin string, in pieces that fit the lines."""
    first = LINE_LENGTH - indent - len('"" +')
    rest = first - 4
    pieces = [data[:first]] + [data[at : at + rest] for at in range(first, len(data), rest)]
    return (' +\n' + " " * (indent + 4)).join(f'"{piece}"' for piece in pieces)


def entry(name: str, icon: str) -> str:
    forms = [outline(icon)]
    solid = ICONS / f"{icon}.fill.svg"
    if solid.exists() and outline(f"{icon}.fill") != forms[0]:
        forms.append(outline(f"{icon}.fill"))
    short = f'    {name}("{forms[0]}")'
    if len(forms) == 1 and len(short) < LINE_LENGTH:
        return short
    return f"    {name}(\n" + ",\n".join(" " * 8 + literal(form, 8) for form in forms) + "\n    )"


def symbols() -> str:
    entries = ",\n".join(entry(name, icon) for name, icon in SYMBOLS.items())
    return f"""// {HOW}
package com.kodosi.mobile.ui

/**
 * The Kodosi icons that the app shows, each as filled outlines on a 24-point grid: [line] at rest, and [solid] for a
 * selected state or a filled mark. A `PLACE_` icon is a place's key in the bar.
 */
enum class AppSymbol(internal val line: String, internal val solid: String = line) {{
{entries}
}}
"""


def notification() -> str:
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- {HOW} -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp"
    android:height="24dp"
    android:viewportWidth="24"
    android:viewportHeight="24">
    <path
        android:fillColor="#FFFFFFFF"
        android:pathData="{outline(NOTIFICATION)}" />
</vector>
"""


def main() -> None:
    SYMBOLS_FILE.write_text(symbols(), encoding="utf-8")
    NOTIFICATION_FILE.write_text(notification(), encoding="utf-8")


if __name__ == "__main__":
    main()
