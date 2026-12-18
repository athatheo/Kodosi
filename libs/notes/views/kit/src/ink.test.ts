import { expect, test } from "bun:test";
import { changes } from "./changes";
import { erased, finished, redrawn, shapePoints } from "./drawing";
import { PAGE, pack, unpack } from "./ink";
import { parse } from "./lines";
import { pencil, readSketch } from "./pencil";
import { lowest, shifted } from "./shapes";
import { lineRows, reanchor, rowElement } from "./writing";

const line = [
  { x: 10, y: 10, p: 0.5 },
  { x: 20, y: 10.2, p: 0.5 },
  { x: 30, y: 9.9, p: 0.5 },
  { x: 40, y: 10, p: 0.5 },
  { x: 40, y: 60, p: 0.2 },
];

test("a stroke comes back from its packed steps where the pencil went", () => {
  const back = unpack(pack(7, { width: 8 }, line));
  expect(back.map((point) => [point.x, point.y])).toEqual([
    [10, 10],
    [20, 10],
    [30, 10],
    [40, 10],
    [40, 60],
  ]);
  expect(back[4]?.p).toBeCloseTo(0.2, 2);
});

test("lifting a straight pressure stroke keeps its thick middle through thinning and packing", () => {
  const points = Array.from({ length: 9 }, (_, at) => ({
    x: 12 * at,
    y: 10,
    p: at === 4 ? 1 : 0.2,
  }));
  const ink = finished({ height: 240, strokes: [] }, points, { width: 4 }, "drawing", Infinity);
  const stored = unpack(ink.strokes[0]!);
  expect(stored).toContainEqual(points[4]!);
  expect(stored[0]?.p).toBeCloseTo(0.2);
  expect(stored.at(-1)?.p).toBeCloseTo(0.2);
});

test("connected handwriting crossing a short bar saves both strokes", () => {
  const pen = { width: 4 };
  const point = (x: number, y: number) => ({ x, y, p: 0.5 });
  const bar = pack(11, pen, [point(46, 42), point(59, 42)]);
  const loops = [
    point(47, 42),
    point(49, 62),
    point(53, 22),
    point(55, 42),
    point(57, 62),
    point(61, 22),
    point(65, 62),
  ];
  const page = { height: 240, strokes: [bar] };
  const saved = finished(page, loops, pen, "handwriting", Infinity);
  expect(saved.strokes).toHaveLength(2);
  expect(saved.strokes[0]).toEqual(bar);
  expect(unpack(saved.strokes[1]!).map(({ x, y }) => [x, y])).toEqual(
    loops.map(({ x, y }) => [x, y]),
  );
});

test("lifting a shallow stroke does not turn it into a staircase or merge nearby pressure samples", () => {
  const points = [
    { x: 189, y: 372, p: 0.5 },
    { x: 190.2, y: 372.45, p: 0.5 },
    { x: 191.4, y: 372.9, p: 0.5 },
    { x: 191.48, y: 372.93, p: 0.9 },
  ];
  const ink = finished({ height: 480, strokes: [] }, points, { width: 2 }, "handwriting", Infinity);
  const stored = shifted(ink.strokes[0]!, 0, -300, 12);
  const back = unpack(shifted(JSON.parse(JSON.stringify(stored)), 0, 300, 12));
  expect(back).toHaveLength(points.length);
  points.forEach(({ x, y, p }, at) => {
    expect(Math.abs(back[at]!.x - x)).toBeLessThan(0.01);
    expect(Math.abs(back[at]!.y - y)).toBeLessThan(0.01);
    expect(back[at]!.p).toBeCloseTo(p, 2);
  });
});

test("a small hook and a stationary dot survive pen lift", () => {
  const page = { height: 240, strokes: [] };
  const pen = { width: 2 };
  const hook = [
    { x: 0, y: 2, p: 1 },
    { x: 1, y: 1, p: 1 },
    { x: 2, y: 2, p: 1 },
  ];
  const saved = finished(page, hook, pen, "handwriting", Infinity);
  expect(unpack(saved.strokes[0]!)).toEqual(hook);
  const dot = { x: 11, y: 11, p: 1 };
  const dotted = finished(saved, [dot, dot, dot], pen, "handwriting", Infinity);
  expect(unpack(dotted.strokes[1]!)).toEqual([dot]);
});

test("a shallow ruler line reopens as the same straight segment, including fractional endpoints", () => {
  const start = { x: 200.125, y: 278.25, p: 0 };
  const end = { x: 205.125, y: 279.25, p: 0 };
  const preview = shapePoints("line", start, end);
  const saved = finished({ height: 480, strokes: [] }, preview, { width: 2 }, "shape", Infinity);
  expect(unpack(saved.strokes[0]!)).toEqual([start, end]);
});

test("lifting after a remote deletion only restores newly drawn marks", () => {
  const old = pack(1, { width: 4 }, line);
  const added = pack(2, { width: 2 }, line);
  const from = { height: 240, paper: "ruled" as const, strokes: [old] };
  const withAdded = redrawn(undefined, from, { ...from, strokes: [old, added] });
  expect(withAdded.strokes).toEqual([added]);
  expect(withAdded.paper).toBeUndefined();
  const erasedAll = redrawn(undefined, from, { ...from, strokes: [] });
  expect(erasedAll.strokes).toEqual([]);
  expect(erasedAll.paper).toBeUndefined();
});

test("local strokes and erasures keep remote additions, paper and height", () => {
  const erasedHere = pack(1, { width: 4 }, line);
  const erasedThere = pack(2, { width: 6 }, line);
  const here = pack(3, { width: 2 }, line);
  const there = pack(4, { width: 3 }, line);
  const from = { height: 240, paper: "dots" as const, strokes: [erasedHere, erasedThere] };
  const drawn = { ...from, strokes: [erasedThere, here] };
  const kept = { height: 480, paper: "grid" as const, strokes: [erasedHere, there] };
  expect(redrawn(kept, from, drawn)).toEqual({ ...kept, strokes: [there, here] });
  expect(redrawn({ height: 240, strokes: [] }, from, drawn).paper).toBeUndefined();
});

test("a native eraser batch only removes marks it crossed, even inside its bounds", () => {
  const hit = pack(1, { width: 4 }, line);
  const missed = pack(2, { width: 4 }, [{ x: 85, y: 40, p: 1 }]);
  const sheet = { height: 240, paper: "ruled" as const, strokes: [hit, missed] };
  const sweep = [
    { x: 0, y: 30, p: 0 },
    { x: 35, y: 30, p: 0 },
    { x: 100, y: 100, p: 0 },
  ];
  const left = erased(sheet, sweep);
  expect(left).toEqual({ ...sheet, strokes: [missed] });
  expect(erased(left!, sweep)).toBeUndefined();
  expect(sheet.strokes).toEqual([hit, missed]);
});

test("a quick erase reaches between samples without removing writing outside the chosen tip", () => {
  const dot = (x: number, y: number) => ({ x, y, p: 0 });
  const thin = { width: 2 };
  const crossing = pack(1, thin, [dot(50, 24), dot(50, 80)]);
  const close = pack(2, thin, [dot(25, 60), dot(70, 60)]);
  const far = pack(3, thin, [dot(55, 74)]);
  const ink = { height: 1000, strokes: [crossing, close, far] };
  const flick = [dot(10, 50), dot(90, 50)];
  expect(erased(ink, flick, 6)?.strokes).toEqual([close, far]);
  expect(erased(ink, flick, 14)?.strokes).toEqual([far]);
  expect(erased(ink, flick, 26)?.strokes).toEqual([]);
});

test("moving text above ink only sends new paragraph anchors, not the pen geometry", () => {
  const text = "Plan\n```\nx\n```\nRoof";
  const earlier = `Studio\n${text}`;
  const ink = {
    height: 1000,
    strokes: [{ ...pack(1, { width: 3 }, line), row: 4 }, pack(2, { width: 4 }, line)],
  };
  const moved = reanchor(ink, parse(text), parse(earlier));
  const before = { text, ink: { [PAGE]: ink }, files: {} };
  const after = { ...before, text: earlier, ink: { [PAGE]: moved } };
  expect(changes(before, after).ink?.[PAGE]).toEqual({ height: 1000, rows: [[1, 5]] });
  expect(changes(after, before).ink?.[PAGE]).toEqual({ height: 1000, rows: [[1, 4]] });
  expect(moved.strokes[1]).toBe(ink.strokes[1]);
  expect(reanchor(moved, parse(earlier), parse(text))).toEqual(ink);
});

test("a code sketch and the pen above it travel as independent edits", () => {
  const drawing = pencil(480);
  drawing.polygon(
    [
      [8, 90],
      [33, 20],
      [70, 90],
    ],
    "#d9e3df",
    0,
  );
  drawing.line([8, 90], [33, 20], 1.7, "#302c26");
  const sketch = readSketch(drawing.svg())!;
  expect(sketch.paths.map(({ rgb, tenths }) => [rgb, tenths])).toEqual([
    [0xd9e3df, 0],
    [0x302c26, 17],
  ]);
  const empty = { height: sketch.height, strokes: [] };
  const before = { ...empty, sketch: sketch.paths };
  const drawn = finished(before, line, { width: 4 }, "drawing", Infinity);
  expect(drawn.sketch).toBe(before.sketch);
  const body = (s: typeof drawn) => ({ text: "![](ink:s)", files: {}, ink: { s } });
  expect(changes(body(before), body(drawn))).toEqual({
    ink: { s: { height: sketch.height, insert: [[0, drawn.strokes[0]!]] } },
  });
  const removed = { ...empty, strokes: drawn.strokes };
  expect(changes(body(drawn), body(removed)).ink?.s?.sketch).toEqual([]);
  expect(redrawn(empty, before, drawn)).toEqual(removed);
  expect(redrawn(undefined, before, drawn)).toEqual(removed);
});

test("a sketch preview carrying active markup or external paint is never imported", () => {
  const drawing = pencil();
  drawing.path("M10 10L30 30");
  const source = drawing.svg();
  for (const changed of [
    source.replace("<path", '<path onclick="alert(0)"'),
    source.replace("#282523", "url(https://example.org)"),
    source.replace("</svg>", "<script>bad()</script></svg>"),
    source.replace("M10", 'M10" style="'),
  ]) {
    expect(readSketch(changed)).toBeUndefined();
  }
});

test("large drawings can be measured without spreading every point onto the stack", () => {
  const stroke = pack(1, { width: 2 }, line);
  expect(lowest(Array(32_000).fill(stroke))).toBe(60);
  expect(lowest([])).toBe(0);
});

test("strokes remapped onto non-opening lines of a fenced code block stay anchored to that block", () => {
  const before = parse("Line 0\nLine 1\n```\nconst a = 1;\n```\nBelow code");
  const after = parse("Line 0\nLine 1\n```\nconst a = 1;\n```");
  const anchored = {
    height: 1000,
    strokes: [{ ...pack(1, { width: 3 }, line), row: 5 }],
  };
  const remapped = reanchor(anchored, before, after);
  expect(remapped.strokes[0]?.row).toBe(4);

  const elements = ["el-0", "el-1", "el-code", "below"];
  const rows = lineRows(before);
  for (const row of [2, 3, 4]) expect(rowElement(rows, elements, row)).toBe("el-code");
  expect(rowElement(rows, elements, 5)).toBe("below");
  expect(rowElement(rows, elements, 99)).toBe("below");
  expect(rowElement(lineRows(after), elements.slice(0, -1), remapped.strokes[0]!.row!)).toBe(
    "el-code",
  );
});
