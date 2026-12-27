#!/usr/bin/env python3
"""Write the Kodosi icons that the Android app shows, from clients/assets/icons/svg: the AppSymbol enum
with each icon's outlines, and the icons that the system shows as vector drawables.

Run it when an icon or a name below changes.
    python3 clients/android/scripts/generate-icons.py"""

from __future__ import annotations

import sys
from pathlib import Path

ANDROID = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ANDROID.parent / "assets/icons"))
import icons

MAIN = ANDROID / "app" / "src" / "main"
SYMBOLS_FILE = MAIN / "java" / "com" / "kodosi" / "mobile" / "ui" / "AppSymbol.kt"
NOTIFICATION_FILE = MAIN / "res" / "drawable" / "ic_notification.xml"
DOSI_FILE = MAIN / "res" / "drawable" / "ic_dosi.xml"
HOW = "Generated from clients/assets/icons/svg. To write it again: python3 clients/android/scripts/generate-icons.py"

SYMBOLS = {
    "TERMINAL": "terminal",
    "SESSIONS": "sessions",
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
    "OPEN": "open",
    "CLOSE": "close",
    "FOLDER": "folder",
    "KEYBOARD": "keyboard",
    "HIDE_KEYBOARD": "hide-keyboard",
    "COMPOSE": "compose",
    "REFRESH": "refresh",
    "STOP": "stop",
    "CHECK": "check",
    "TASKS": "tasks",
    "REPOSITORY": "repository",
    "CHAT": "chat",
    "INFO": "info",
    "FILE": "doc",
    "BROWSER": "browser-a",
    "WEB": "web",
    "DISPLAY": "display",
    "WINDOW": "window",
    "SHRINK": "shrink",
    "LOCK": "lock",
    "COMPUTER": "machines",
    "COMPUTER_MAC": "computer-mac",
    "COMPUTER_WINDOWS": "computer-windows",
    "COMPUTER_LINUX": "computer-linux",
    "SERVER": "server",
    "CONTAINER": "container",
    "PHONE": "phone",
    "PERSON": "person",
    "KEY": "key",
    "APPEARANCE": "appearance",
    "MOON": "moon",
    "BOLT": "bolt",
    "UNRESTRICTED": "unrestricted",
    "WAND": "wand",
    "LANGUAGE": "language",
    "NOTIFICATIONS": "bell",
    "TEXT_SIZE": "text-size",
    "TEXT_FORMAT": "text-format",
    "SHEET": "sheet",
    "PRESENTATION": "presentation",
    "CHEVRONS": "chevrons",
    "CHEVRON_DOWN": "chevron-down",
    "STACK": "stack",
    "GRID": "grid",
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
    "OFFLINE": "offline",
    "RECORDING": "recording",
    "WARNING": "warning",
    "CAUTION": "shield-warning",
    "WAVE": "wave",
    "ASK": "ask",
    "MIC": "mic",
    "SPEAKER": "speaker",
    "COPY": "copy",
    "SHARE": "share",
    "BOX": "checkbox",
    "CHECKED_BOX": "checked",
    "SHARED": "shared",
    "EYE_OFF": "eye-off",
    "ASLEEP": "asleep",
    "AWAKE": "awake",
    "ALARM": "alarm",
    "AGENTS": "agents",
    "DONE": "done",
    "CIRCLE": "circle",
    "DISCLOSURE": "disclosure",
    "COST": "cost",
    "SYNC": "sync",
    "TEXT_APPEND": "text-append",
    "PROMPT": "prompt",
    "TOOLS": "tools",
    "PERSON_ADD": "person-add",
    "SCAN": "scan",
    "VERIFIED": "verified",
    "CHATS": "chats",
    "GAUGE": "gauge",
    "CHIP": "chip",
    "MENU": "menu",
    "EMPTY": "empty",
    "PAIR": "pair",
    "ALIGN": "align",
    "TITLE": "title",
    "LIVE_DOC": "live-doc",
    "PAGES": "pages",
    "ABOUT": "about",
    "SHIELD": "shield",
    "SHIELD_OFF": "shield-off",
    "SHIELD_LOCK": "shield-lock",
    "SUPPORT": "support",
    "TRASH": "trash",
    "OUTLINE": "outline",
    "PLACE_SESSIONS": "place.sessions",
    "PLACE_NOTES": "place.notes",
    "PLACE_DOSI": "place.dosi",
    "PLACE_PROJECTS": "place.projects",
    "PLACE_MACHINES": "place.machines",
    "PLACE_SETTINGS": "place.settings",
    "PLACE_MORE": "place.more",
}
NOTIFICATION = "terminal.fill"
DOSI = "dosi.fill"
LINE_LENGTH = 120


def literal(data: str, indent: int) -> str:
    first = LINE_LENGTH - indent - len('"" +')
    rest = first - 4
    pieces = [data[:first]] + [data[at : at + rest] for at in range(first, len(data), rest)]
    return (' +\n' + " " * (indent + 4)).join(f'"{piece}"' for piece in pieces)


def entry(name: str, icon: str) -> str:
    forms = [icons.outline(icon)]
    if not icon.startswith(icons.PLACE) and icons.outline(f"{icon}{icons.SOLID}") != forms[0]:
        forms.append(icons.outline(f"{icon}{icons.SOLID}"))
    short = f'    {name}("{forms[0]}")'
    if len(forms) == 1 and len(short) < LINE_LENGTH:
        return short
    return f"    {name}(\n" + ",\n".join(" " * 8 + literal(form, 8) for form in forms) + "\n    )"


def symbols() -> str:
    if missing := sorted(set(SYMBOLS.values()) - set(icons.names())):
        raise SystemExit(f"These icons of AppSymbol are not in clients/assets/icons/svg: {', '.join(missing)}")
    entries = ",\n".join(entry(name, icon) for name, icon in SYMBOLS.items())
    # The lint of the system takes the pieces of a path for words that miss a space.
    return f"""// {HOW}
package com.kodosi.mobile.ui

/**
 * The Kodosi icons that the app shows, each as filled outlines on a 24-point grid: [line] at rest, and [solid] for a
 * selected state or a filled mark. A `PLACE_` icon is a place's key in the bar.
 */
@Suppress("TextConcatSpace")
enum class AppSymbol(internal val line: String, internal val solid: String = line) {{
{entries}
}}
"""


def drawable(icon: str) -> str:
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- {HOW} -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp"
    android:height="24dp"
    android:viewportWidth="24"
    android:viewportHeight="24">
    <path
        android:fillColor="#FFFFFFFF"
        android:pathData="{icons.outline(icon)}" />
</vector>
"""


if __name__ == "__main__":
    icons.publish(
        __doc__,
        {
            SYMBOLS_FILE: symbols().encode(),
            NOTIFICATION_FILE: drawable(NOTIFICATION).encode(),
            DOSI_FILE: drawable(DOSI).encode(),
        },
    )
