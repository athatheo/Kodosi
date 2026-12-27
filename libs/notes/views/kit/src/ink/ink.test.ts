import { expect, test } from "bun:test";
import { changes } from "../book/changes";
import { parse } from "../page/lines";
import { lineRows, reanchor, rowElement } from "../page/writing";
import { erased, finished, shapePoints } from "./drawing";
import { PAGE, type Point, pack, unpack } from "./ink";
import { pencil, readSketch } from "./pencil";
import { shifted } from "./shapes";

const BLANK = { height: 240, strokes: [] };
const pen = { width: 4 };
const point = (x: number, y: number, p = 0.5): Point => ({ x, y, p });
const line = [point(10, 10), point(20, 10.2), point(30, 9.9), point(40, 10), point(40, 60, 0.2)];

test("what the pen drew is what the page keeps", () => {
  const lifted = (points: Point[], kind: "handwriting" | "drawing" | "shape") =>
    unpack(finished(BLANK, points, pen, kind, Infinity).strokes[0]!);
  const hook = [point(0, 2, 1), point(1, 1, 1), point(2, 2, 1)];
  expect(lifted(hook, "handwriting")).toEqual(hook);
  expect(lifted([point(11, 11, 1), point(11, 11, 1)], "handwriting")).toEqual([point(11, 11, 1)]);
  const ruler = shapePoints("line", point(200.125, 278.25, 0), point(205.125, 279.25, 0));
  expect(lifted(ruler, "shape")).toEqual(ruler);
  // A straight stroke keeps the place where the hand pressed.
  const pressed = Array.from({ length: 9 }, (_, at) => point(12 * at, 10, at === 4 ? 1 : 0.2));
  expect(lifted(pressed, "drawing")).toContainEqual(pressed[4]!);
  // A shallow one makes no stairs, also after it moved with its line.
  const shallow = [
    point(189, 372),
    point(190.2, 372.45),
    point(191.4, 372.9),
    point(191.48, 372.93, 0.9),
  ];
  const { strokes } = finished(BLANK, shallow, { width: 2 }, "handwriting", Infinity);
  const moved = JSON.parse(JSON.stringify(shifted(strokes[0]!, 0, -300, 12)));
  const back = unpack(shifted(moved, 0, 300, 12));
  expect(back).toHaveLength(shallow.length);
  for (const [at, { x, y, p }] of shallow.entries()) {
    expect(Math.hypot(back[at]!.x - x, back[at]!.y - y)).toBeLessThan(0.015);
    expect(back[at]!.p).toBeCloseTo(p, 2);
  }
});

test("only what the eraser touched goes, and handwriting crosses nothing out", () => {
  const thin = { width: 2 };
  const crossing = pack(1, thin, [point(50, 24), point(50, 80)]);
  const close = pack(2, thin, [point(25, 60), point(70, 60)]);
  const far = pack(3, thin, [point(55, 74)]);
  const ink = { height: 1000, paper: "ruled" as const, strokes: [crossing, close, far] };
  const flick = [point(10, 50), point(90, 50)];
  expect(erased(ink, flick, 6)).toEqual({ ...ink, strokes: [close, far] });
  expect(erased(ink, flick, 14)?.strokes).toEqual([far]);
  expect(erased(ink, [point(10, 10), point(15, 10)], 6)).toBeUndefined();

  const bar = pack(11, pen, [point(46, 42), point(59, 42)]);
  const loops = [
    [47, 42],
    [49, 62],
    [53, 22],
    [55, 42],
    [57, 62],
    [61, 22],
    [65, 62],
  ] as const;
  const written = loops.map(([x, y]) => point(x, y));
  const page = finished({ height: 240, strokes: [bar] }, written, pen, "handwriting", Infinity);
  expect(page.strokes[0]).toEqual(bar);
  expect(unpack(page.strokes[1]!).map(({ x, y }) => [x, y])).toEqual(loops.map(([x, y]) => [x, y]));
});

test("handwriting goes with the line that it stands beside", () => {
  const text = "Plan\n```\nx\n```\nRoof";
  const earlier = `Studio\n${text}`;
  const strokes = [{ ...pack(1, pen, line), row: 4 }, pack(2, pen, line)];
  const ink = { height: 1000, strokes };
  const moved = reanchor(ink, parse(text), parse(earlier));
  const before = { text, ink: { [PAGE]: ink }, files: {} };
  const after = { ...before, text: earlier, ink: { [PAGE]: moved } };
  expect(changes(before, after).ink?.[PAGE]).toEqual({ height: 1000, rows: [[1, 5]] });
  expect(reanchor(moved, parse(earlier), parse(text))).toEqual(ink);
  // Without its line it stays with the block above, on any line of it.
  const cut = parse(text.slice(0, -5));
  const { row } = reanchor(ink, parse(text), cut).strokes[0]!;
  expect(rowElement(lineRows(cut), ["plan", "code"], row!)).toBe("code");
  for (const [row, element] of ["plan", "code", "code", "code", "roof", "roof"].entries())
    expect(rowElement(lineRows(parse(text)), ["plan", "code", "roof"], row)).toBe(element);
});

test("a sketch from code and the pen above it change on their own", () => {
  const drawing = pencil(480);
  const roof = [point(8, 90), point(33, 20), point(70, 90)];
  drawing.polygon(
    roof.map(({ x, y }) => [x, y]),
    "#d9e3df",
    0,
  );
  drawing.line([8, 90], [33, 20], 1.7, "#302c26");
  const { paths: sketch, height } = readSketch(drawing.svg())!;
  expect(sketch.map(({ rgb, tenths }) => [rgb, tenths])).toEqual([
    [0xd9e3df, 0],
    [0x302c26, 17],
  ]);
  const before = { height, strokes: [], sketch };
  const drawn = finished(before, line, pen, "drawing", Infinity);
  const body = (s: typeof drawn) => ({ text: "![](ink:s)", files: {}, ink: { s } });
  const insert = [[0, drawn.strokes[0]!]];
  expect(changes(body(before), body(drawn))).toEqual({ ink: { s: { height, insert } } } as object);
  const { sketch: _, ...bare } = drawn;
  expect(changes(body(drawn), body(bare)).ink?.s?.sketch).toEqual([]);
});

test("reject sketches containing code or external paint", () => {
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
