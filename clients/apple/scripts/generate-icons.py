#!/usr/bin/env python3
"""Write the Apple apps' copy of the Kodosi icons and of Kodosi NF into KodosiDesign: one custom symbol
in Icons.xcassets for each file of clients/assets/icons/svg that the Apple apps draw, the Swift names of the
icons, and the weights of Kodosi NF of clients/assets/fonts. The iPhone's lock screen draws a talk with Dosi
outside the app, so it gets its own copy of the symbols that it shows.
Run it after a change of an icon or of the fonts: python3 clients/apple/scripts/generate-icons.py"""

import json
import re
import sys
from pathlib import Path

APPLE = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(APPLE.parent / "assets/icons"))
import icons

FONTS = sorted((APPLE.parent / "assets/fonts").glob("KodosiNF-*.otf"))
DESIGN = APPLE / "Sources/KodosiDesign"
CATALOG = DESIGN / "Resources/Icons.xcassets"
NAMES = DESIGN / "Components/KodosiIconNames.swift"
TALK_CATALOG = APPLE.parent / "ios/Talk/Assets.xcassets"
TALK_ICONS = ("dosi.fill",)

GRID = 24
SCALE = 5.5
SIDE_SPACE = 2 * SCALE
BASELINE = 1126
CAP_HEIGHT = 70.459
MARGIN_ABOVE = 95.21
MARGIN_BELOW = 24.12
MIDDLE = 1600
# iOS and macOS draw nothing for a size form that the file lacks. `.imageScale(.small)` asks for the
# small form, and a bar asks for the large one. A view sets the size of its icon with the font, in
# a bar too, so the large form repeats the medium one.
FORMS = (("S", 0.79, BASELINE - 430), ("M", 1, BASELINE), ("L", 1, BASELINE + 430))
SWIFT_KEYWORDS = {"return"}
INFO = {"author": "xcode", "version": 1}
UNUSED = {"maximize", "paste", "restore"}

TOKEN = re.compile(r"[MLHVQCZ]|-?\d*\.?\d+")
ARGUMENTS = {"M": 2, "L": 2, "H": 1, "V": 1, "Q": 4, "C": 6, "Z": 0}

Segment = tuple[str, list[tuple[float, float]]]


def segments(path: str) -> list[Segment]:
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
    left, right = width_of_ink(parts)
    guides = "\n".join(
        f'  <line id="{name}-{form}" style="fill:none;stroke:#27AAE1;stroke-width:0.5;" x1="263" x2="3036" y1="{number(y)}" y2="{number(y)}"/>'
        for form, _, line in FORMS
        for name, y in (("Baseline", line), ("Capline", line - CAP_HEIGHT))
    )
    margins: list[str] = []
    symbols: list[str] = []
    for form, size, line in FORMS:
        width = ((right - left) * SCALE + 2 * SIDE_SPACE) * size
        origin = MIDDLE - width / 2
        margins += [
            f'  <line id="{side}-margin-Regular-{form}" style="fill:none;stroke:#00AEEF;stroke-width:0.5;" x1="{number(x)}" x2="{number(x)}" y1="{number(line - MARGIN_ABOVE)}" y2="{number(line + MARGIN_BELOW)}"/>'
            for side, x in (("left", origin), ("right", origin + width))
        ]
        drawing = "".join(
            kind + " ".join(
                f"{number(((x - left) * SCALE + SIDE_SPACE) * size)} {number((y - GRID / 2) * SCALE * size - CAP_HEIGHT / 2)}"
                for x, y in points
            )
            for kind, points in parts
        )
        symbols.append(
            f'  <g id="Regular-{form}" transform="matrix(1 0 0 1 {number(origin)} {number(line)})">\n   <path d="{drawing}"/>\n  </g>'
        )
    margin_lines = "\n".join(margins)
    symbol_groups = "\n".join(symbols)
    return f"""<?xml version="1.0" encoding="UTF-8"?>
<svg version="1.1" xmlns="http://www.w3.org/2000/svg" width="3300" height="2200">
 <g id="Notes">
  <text id="template-version" style="stroke:none;fill:black;font-family:sans-serif;font-size:13;text-anchor:end;" transform="matrix(1 0 0 1 3036 1933)">Template v.2.0</text>
 </g>
 <g id="Guides">
{guides}
{margin_lines}
 </g>
 <g id="Symbols">
{symbol_groups}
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


def json_file(value: dict) -> bytes:
    return (json.dumps(value, indent=2) + "\n").encode()


def symbol_files(catalog: Path, name: str) -> dict[Path, bytes]:
    symbol = f"kodosi.{name}"
    folder = catalog / f"{symbol}.symbolset"
    try:
        drawing = template(segments(icons.outline(name))).encode()
    except ValueError as error:
        raise SystemExit(f"{name}.svg: {error}") from error
    contents = {"info": INFO, "symbols": [{"filename": f"{symbol}.svg", "idiom": "universal"}]}
    return {folder / f"{symbol}.svg": drawing, folder / "Contents.json": json_file(contents)}


def generated() -> dict[Path, bytes]:
    files = {CATALOG / "Contents.json": json_file({"info": INFO})}
    files[TALK_CATALOG / "Contents.json"] = json_file({"info": INFO})
    for name in TALK_ICONS:
        files |= symbol_files(TALK_CATALOG, name)
    names: list[str] = []
    for name in icons.names():
        if name.removesuffix(icons.SOLID) in UNUSED:
            continue
        files |= symbol_files(CATALOG, name)
        if name.startswith(icons.PLACE):
            names.append(f'    static let {swift_name(name)} = KodosiIcon(place: "{name.removeprefix(icons.PLACE)}")')
        elif not name.endswith(icons.SOLID):
            names.append(f'    static let {swift_name(name)} = KodosiIcon(key: "{name}")')
    files[NAMES] = (
        "// Generated by clients/apple/scripts/generate-icons.py from clients/assets/icons/svg. Do not edit.\n\n"
        "public extension KodosiIcon {\n" + "\n".join(names) + "\n}\n"
    ).encode()
    for font in FONTS:
        files[DESIGN / "Resources" / font.name] = font.read_bytes()
    return files


if __name__ == "__main__":
    icons.publish(__doc__, generated(), owned=[CATALOG])
