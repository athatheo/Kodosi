#!/usr/bin/env python3
"""Write the Apple apps' copy of the Kodosi icons and of Kodosi NF into KodosiDesign: one custom symbol
in Icons.xcassets for each file of clients/icons/svg that the Apple apps draw, the Swift names of the
icons, and the font of clients/fonts.
Run it after a change of an icon or of the font: python3 clients/apple/scripts/generate-icons.py"""

import json
import re
import shutil
from pathlib import Path

APPLE = Path(__file__).resolve().parent.parent
SOURCE = APPLE.parent / "icons/svg"
FONT = APPLE.parent / "fonts/KodosiNF-Heavy.otf"
DESIGN = APPLE / "Sources/KodosiDesign"
CATALOG = DESIGN / "Resources/Icons.xcassets"
NAMES = DESIGN / "Components/KodosiIconNames.swift"

GRID = 24
# A symbol template is drawn at 100 points. At this scale the icons are as large as the SF Symbols
# of the same font size, which the apps' layouts were made for: the grid is 1.32 times the font size.
SCALE = 5.5
SIDE_SPACE = 2 * SCALE
BASELINE = 1126
CAP_HEIGHT = 70.459
MIDDLE = 1600
SWIFT_KEYWORDS = {"return"}
# Icons of the set that no Apple app draws. Take one out of this list when an app starts to draw it.
UNUSED = {"dock", "message-agent", "pair", "remote-screen", "unshared"}

TOKEN = re.compile(r"[MLHVQCZ]|-?\d*\.?\d+")
ARGUMENTS = {"M": 2, "L": 2, "H": 1, "V": 1, "Q": 4, "C": 6, "Z": 0}

Segment = tuple[str, list[tuple[float, float]]]


def segments(path: str) -> list[Segment]:
    """The path as moves, lines and cubic curves, which is all that a symbol template may hold."""
    tokens = TOKEN.findall(path)
    result: list[Segment] = []
    command = ""
    at = start = (0.0, 0.0)
    index = 0
    while index < len(tokens):
        if tokens[index] in ARGUMENTS:
            command = tokens[index]
            index += 1
            if command == "Z":
                result.append(("Z", []))
                at = start
                continue
        count = ARGUMENTS[command]
        values = [float(token) for token in tokens[index : index + count]]
        if count == 0 or len(values) != count:
            raise ValueError(f"cannot read the path at {tokens[index]!r}")
        index += count
        if command == "H":
            points = [(values[0], at[1])]
        elif command == "V":
            points = [(at[0], values[0])]
        else:
            points = list(zip(values[0::2], values[1::2]))
        if command == "Q":
            (control, end) = points
            points = [
                (at[0] + (control[0] - at[0]) * 2 / 3, at[1] + (control[1] - at[1]) * 2 / 3),
                (end[0] + (control[0] - end[0]) * 2 / 3, end[1] + (control[1] - end[1]) * 2 / 3),
                end,
            ]
        kind = {"M": "M", "Q": "C", "C": "C"}.get(command, "L")
        result.append((kind, points))
        at = points[-1]
        if command == "M":
            start = at
            command = "L"
    return result


def curve_extremes(start: float, first: float, second: float, end: float) -> list[float]:
    """Where one coordinate of a cubic curve turns, as values of that coordinate."""
    a = -start + 3 * first - 3 * second + end
    b = 2 * (start - 2 * first + second)
    c = first - start
    if abs(a) < 1e-12:
        times = [-c / b] if abs(b) > 1e-12 else []
    else:
        root = b * b - 4 * a * c
        times = [] if root < 0 else [(-b + sign * root**0.5) / (2 * a) for sign in (1, -1)]
    return [
        (1 - t) ** 3 * start + 3 * (1 - t) ** 2 * t * first + 3 * (1 - t) * t * t * second + t**3 * end
        for t in times
        if 0 < t < 1
    ]


def width_of_ink(parts: list[Segment]) -> tuple[float, float]:
    xs: list[float] = []
    at = (0.0, 0.0)
    for kind, points in parts:
        if not points:
            continue
        if kind == "C":
            xs += curve_extremes(at[0], points[0][0], points[1][0], points[2][0])
        at = points[-1]
        xs.append(at[0])
    return min(xs), max(xs)


def number(value: float) -> str:
    text = f"{value:.2f}".rstrip("0").rstrip(".")
    return "0" if text == "-0" else text


def template(parts: list[Segment]) -> str:
    """A static symbol template with the Regular-M drawing alone: the system derives the other scales
    from it and uses it for every weight. The grid's middle sits at half the height of a capital, as
    SF Symbols do, and the symbol is as wide as its ink with two grid units of space on each side."""
    left, right = width_of_ink(parts)
    width = (right - left) * SCALE + 2 * SIDE_SPACE
    origin = MIDDLE - width / 2
    drawing = "".join(
        kind + " ".join(
            f"{number((x - left) * SCALE + SIDE_SPACE)} {number((y - GRID / 2) * SCALE - CAP_HEIGHT / 2)}" for x, y in points
        )
        for kind, points in parts
    )
    guides = "\n".join(
        f'  <line id="{name}-{scale}" style="fill:none;stroke:#27AAE1;stroke-width:0.5;" x1="263" x2="3036" y1="{number(y)}" y2="{number(y)}"/>'
        for scale, line in (("S", BASELINE - 430), ("M", BASELINE), ("L", BASELINE + 430))
        for name, y in (("Baseline", line), ("Capline", line - CAP_HEIGHT))
    )
    margins = "\n".join(
        f'  <line id="{side}-margin-Regular-M" style="fill:none;stroke:#00AEEF;stroke-width:0.5;" x1="{number(x)}" x2="{number(x)}" y1="1030.79" y2="1150.12"/>'
        for side, x in (("left", origin), ("right", origin + width))
    )
    return f"""<?xml version="1.0" encoding="UTF-8"?>
<svg version="1.1" xmlns="http://www.w3.org/2000/svg" width="3300" height="2200">
 <g id="Notes">
  <text id="template-version" style="stroke:none;fill:black;font-family:sans-serif;font-size:13;text-anchor:end;" transform="matrix(1 0 0 1 3036 1933)">Template v.2.0</text>
 </g>
 <g id="Guides">
{guides}
{margins}
 </g>
 <g id="Symbols">
  <g id="Regular-M" transform="matrix(1 0 0 1 {number(origin)} {BASELINE})">
   <path d="{drawing}"/>
  </g>
 </g>
</svg>
"""


def swift_name(file_name: str) -> str:
    place = file_name.startswith("place.")
    words = file_name.removeprefix("place.").split("-")
    name = "".join([words[0], *(word.capitalize() for word in words[1:])])
    if place:
        return "place" + name[0].upper() + name[1:]
    return f"`{name}`" if name in SWIFT_KEYWORDS else name


def write_json(path: Path, value: dict) -> None:
    path.write_text(json.dumps(value, indent=2) + "\n")


def main() -> None:
    files = sorted(file for file in SOURCE.glob("*.svg") if file.stem.removesuffix(".fill") not in UNUSED)
    info = {"author": "xcode", "version": 1}
    shutil.rmtree(CATALOG, ignore_errors=True)
    CATALOG.mkdir(parents=True)
    write_json(CATALOG / "Contents.json", {"info": info})
    names: list[str] = []
    for file in files:
        text = file.read_text()
        paths = re.findall(r'<path d="([^"]+)"', text)
        if f'viewBox="0 0 {GRID} {GRID}"' not in text or len(paths) != 1 or text.count("<path") != 1:
            raise SystemExit(f"{file.name}: expected one path on a {GRID} grid")
        symbol = f"kodosi.{file.stem}"
        folder = CATALOG / f"{symbol}.symbolset"
        folder.mkdir()
        try:
            (folder / f"{symbol}.svg").write_text(template(segments(paths[0])))
        except ValueError as error:
            raise SystemExit(f"{file.name}: {error}") from error
        write_json(folder / "Contents.json", {"info": info, "symbols": [{"filename": f"{symbol}.svg", "idiom": "universal"}]})
        if file.stem.startswith("place."):
            names.append(f'    static let {swift_name(file.stem)} = KodosiIcon(place: "{file.stem.removeprefix("place.")}")')
        elif not file.stem.endswith(".fill"):
            if not (SOURCE / f"{file.stem}.fill.svg").exists():
                raise SystemExit(f"{file.name}: the solid form {file.stem}.fill.svg is missing")
            names.append(f'    static let {swift_name(file.stem)} = KodosiIcon(key: "{file.stem}")')
    NAMES.write_text(
        "// Generated by clients/apple/scripts/generate-icons.py from clients/icons/svg. Do not edit.\n\n"
        "public extension KodosiIcon {\n" + "\n".join(names) + "\n}\n"
    )
    shutil.copyfile(FONT, DESIGN / "Resources" / FONT.name)
    print(f"{len(files)} symbols in {CATALOG.relative_to(APPLE.parent.parent)}")


if __name__ == "__main__":
    main()
