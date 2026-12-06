#!/usr/bin/env python3
"""Makes the unsigned Kodosi disk image: one APFS volume named Kodosi with the app's icon, compressed
with LZFSE, that holds the app and a link to Applications. Its window opens at a fixed size in icon
view, without toolbar or sidebar, on Kodosi's light ground: the app on the left, Kodosi's copper
arrow, and Applications on the right. The picture, the volume's icon and the window's layout are
written without Finder, so no window opens while the image is made."""

from __future__ import annotations

import argparse
import math
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "assets/icons"))
import icons

VOLUME_NAME = "Kodosi"
APP_NAME = "Kodosi.app"
BACKGROUND_NAME = ".background.tiff"
VOLUME_ICON_NAME = ".VolumeIcon.icns"
# Finder's window bounds include the title bar, and Finder draws the picture from the top of the
# window's content. The picture is as tall as the whole window, so the title bar hides only its
# bottom edge, which is plain ground.
WINDOW = (600, 360)
WINDOW_ORIGIN = (440, 320)
ICON_SIZE = 128
TEXT_SIZE = 13
# A place is the centre of an icon, and its name hangs below it. On this row the icons and their
# names sit in the middle of the window, with or without the path bar that a person's Finder may show.
ROW = 140
APP_CENTER = (150, ROW)
APPLICATIONS_CENTER = (450, ROW)
# On a background picture Finder writes the names in black, in the dark look too, so the ground is
# the light look's. They are ground-light and accent-light of clients/macos/DESIGN.md.
GROUND = (0xF0, 0xE9, 0xDC)
COPPER = (0xB8, 0x5A, 0x26)
# Points of the window for each unit of the arrow icon's 24-point grid.
ARROW_SCALE = 3.5
CURVE_STEPS = 16
TOKEN = re.compile(r"[MLHVQCZ]|-?\d*\.?\d+")
ARGUMENTS = {"M": 2, "L": 2, "H": 1, "V": 1, "Q": 4, "C": 6, "Z": 0}
# Finder's flag for a folder that has an icon of its own: for a volume, its .VolumeIcon.icns.
CUSTOM_ICON = "00000000000000000400" + "0" * 44

Point = tuple[float, float]


def run(*command: str | Path) -> bytes:
    return subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout


def bezier(points: list[Point], along: float) -> Point:
    while len(points) > 1:
        points = [(a[0] + (b[0] - a[0]) * along, a[1] + (b[1] - a[1]) * along) for a, b in zip(points, points[1:])]
    return points[0]


def outlines(path: str) -> list[list[Point]]:
    """The closed outlines of an icon's path, with each curve cut into short lines."""
    tokens = TOKEN.findall(path)
    shapes: list[list[Point]] = []
    command, index = "", 0
    while index < len(tokens):
        if tokens[index] in ARGUMENTS:
            command = tokens[index]
            index += 1
        if command == "Z":
            continue
        values = [float(token) for token in tokens[index : index + ARGUMENTS[command]]]
        index += ARGUMENTS[command]
        at = shapes[-1][-1] if shapes else (0.0, 0.0)
        if command == "M":
            shapes.append([(values[0], values[1])])
        elif command == "L":
            shapes[-1].append((values[0], values[1]))
        elif command == "H":
            shapes[-1].append((values[0], at[1]))
        elif command == "V":
            shapes[-1].append((at[0], values[0]))
        else:
            *controls, end = zip(values[0::2], values[1::2])
            shapes[-1] += [bezier([at, *controls, end], step / CURVE_STEPS) for step in range(1, CURVE_STEPS + 1)]
    return shapes


def arrow() -> list[list[Point]]:
    """Kodosi's arrow icon in window points, in the middle between the two icons."""
    shapes = outlines(icons.outline("arrow-right"))
    xs = [x for shape in shapes for x, _ in shape]
    ys = [y for shape in shapes for _, y in shape]
    middle = ((min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2)
    center = ((APP_CENTER[0] + APPLICATIONS_CENTER[0]) / 2, ROW)
    return [
        [(center[0] + (x - middle[0]) * ARROW_SCALE, center[1] + (y - middle[1]) * ARROW_SCALE) for x, y in shape]
        for shape in shapes
    ]


def edges(shapes: list[list[Point]]) -> list[tuple[Point, Point]]:
    return [(shape[index - 1], shape[index]) for shape in shapes for index in range(len(shape))]


def cover(x: float, y: float, sides: list[tuple[Point, Point]], scale: int) -> float:
    """How much of the pixel around a point of the window the shape covers, from the point's
    distance to the shape's edge."""
    inside = False
    nearest = math.inf
    for (ax, ay), (bx, by) in sides:
        if (ay > y) != (by > y) and x < ax + (y - ay) * (bx - ax) / (by - ay):
            inside = not inside
        dx, dy = bx - ax, by - ay
        along = max(0.0, min(1.0, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy or 1.0)))
        nearest = min(nearest, math.hypot(x - ax - along * dx, y - ay - along * dy))
    return max(0.0, min(1.0, 0.5 + (nearest if inside else -nearest) * scale))


def background_rows(scale: int) -> list[bytes]:
    """The picture at a scale, as rows of RGB pixels: the ground, and the arrow."""
    width, height = WINDOW[0] * scale, WINDOW[1] * scale
    shapes = arrow()
    sides = edges(shapes)
    xs = [x for shape in shapes for x, _ in shape]
    ys = [y for shape in shapes for _, y in shape]
    left, right = math.floor(min(xs) * scale) - 1, math.ceil(max(xs) * scale) + 1
    top, bottom = math.floor(min(ys) * scale) - 1, math.ceil(max(ys) * scale) + 1
    plain = bytes(GROUND) * width
    rows = []
    for row in range(height):
        if not top <= row < bottom:
            rows.append(plain)
            continue
        pixels = bytearray(plain)
        for column in range(left, right):
            covered = cover((column + 0.5) / scale, (row + 0.5) / scale, sides, scale)
            if covered:
                pixels[column * 3 : column * 3 + 3] = bytes(
                    round(ground + (copper - ground) * covered) for ground, copper in zip(GROUND, COPPER)
                )
        rows.append(bytes(pixels))
    return rows


def write_png(path: Path, scale: int) -> None:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    width, height = WINDOW[0] * scale, WINDOW[1] * scale
    pixels_per_metre = round(72 * scale / 0.0254)
    data = b"".join(b"\0" + row for row in background_rows(scale))
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"sRGB", b"\0")
        + chunk(b"pHYs", struct.pack(">IIB", pixels_per_metre, pixels_per_metre, 1))
        + chunk(b"IDAT", zlib.compress(data, 9))
        + chunk(b"IEND", b"")
    )


def draw_background(path: Path) -> None:
    """Writes the picture at the window's size for normal and Retina displays into one TIFF."""
    with tempfile.TemporaryDirectory() as folder:
        normal, retina = Path(folder) / "background.png", Path(folder) / "background@2x.png"
        write_png(normal, 1)
        write_png(retina, 2)
        run("/usr/bin/tiffutil", "-cathidpicheck", normal, retina, "-out", path)


def write_layout(volume: Path) -> None:
    from ds_store import DSStore
    from mac_alias import Alias

    background = Alias.for_file(str(volume / BACKGROUND_NAME))
    red, green, blue = (channel / 255 for channel in GROUND)
    (x, y), (width, height) = WINDOW_ORIGIN, WINDOW
    with DSStore.open(str(volume / ".DS_Store"), "w+") as store:
        store["."]["vSrn"] = ("long", 1)
        store["."]["icvl"] = ("type", b"icnv")
        store["."]["bwsp"] = {
            "WindowBounds": f"{{{{{x}, {y}}}, {{{width}, {height}}}}}",
            "ShowToolbar": False,
            "ShowSidebar": False,
            "ContainerShowSidebar": False,
            "SidebarWidth": 180,
            "ShowStatusBar": False,
            "ShowPathbar": False,
            "ShowTabView": False,
            "PreviewPaneVisibility": False,
        }
        store["."]["icvp"] = {
            "viewOptionsVersion": 1,
            "backgroundType": 2,
            "backgroundImageAlias": background.to_bytes(),
            "backgroundColorRed": red,
            "backgroundColorGreen": green,
            "backgroundColorBlue": blue,
            "arrangeBy": "none",
            "gridOffsetX": 0.0,
            "gridOffsetY": 0.0,
            "gridSpacing": 100.0,
            "iconSize": float(ICON_SIZE),
            "textSize": float(TEXT_SIZE),
            "labelOnBottom": True,
            "showIconPreview": False,
            "showItemInfo": False,
            "scrollPositionX": 0.0,
            "scrollPositionY": 0.0,
        }
        store[APP_NAME]["Iloc"] = APP_CENTER
        store["Applications"]["Iloc"] = APPLICATIONS_CENTER


def make_image(app: Path, dmg: Path) -> None:
    """Fills a writable image from a staged folder, writes the layout and the volume's icon flag on
    its volume, which is mounted hidden from Finder, and compresses it into the disk image. The
    layout points at the background on that volume, which the compressed image keeps as it is."""
    icon = plistlib.loads((app / "Contents/Info.plist").read_bytes())["CFBundleIconFile"]
    with tempfile.TemporaryDirectory(prefix="kodosi-dmg.") as folder:
        staging = Path(folder) / VOLUME_NAME
        staging.mkdir()
        run("/usr/bin/ditto", app, staging / APP_NAME)
        (staging / "Applications").symlink_to("/Applications")
        draw_background(staging / BACKGROUND_NAME)
        shutil.copyfile((app / "Contents/Resources" / icon).with_suffix(".icns"), staging / VOLUME_ICON_NAME)
        writable = Path(folder) / "writable.dmg"
        run("diskutil", "image", "create", "from", "--format", "RAW", "--volumeName", VOLUME_NAME, staging, writable)
        entities = plistlib.loads(run("diskutil", "image", "attach", "--plist", "--nobrowse", writable))["system-entities"]
        try:
            volume = next(Path(entity["mount-point"]) for entity in entities if "mount-point" in entity)
            write_layout(volume)
            run("/usr/bin/xattr", "-wx", "com.apple.FinderInfo", CUSTOM_ICON, volume)
        finally:
            run("diskutil", "eject", entities[0]["dev-entry"])
        dmg.parent.mkdir(parents=True, exist_ok=True)
        run("diskutil", "image", "create", "from", "--format", "ULFO", writable, dmg)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("dmg", type=Path)
    arguments = parser.parse_args()
    make_image(arguments.app, arguments.dmg)


if __name__ == "__main__":
    sys.exit(main())
