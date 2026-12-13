import { expect, test } from "bun:test";
import { redrawn } from "./drawing";
import { pack, unpack } from "./ink";
import { lowest } from "./shapes";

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

test("lifting after a remote deletion only restores newly drawn marks", () => {
  const old = pack(1, { width: 4 }, line);
  const added = pack(2, { width: 2 }, line);
  const from = { height: 240, strokes: [old] };
  expect(redrawn(undefined, from, { ...from, strokes: [old, added] }).strokes).toEqual([added]);
  expect(redrawn(undefined, from, { ...from, strokes: [] }).strokes).toEqual([]);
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

test("large drawings can be measured without spreading every point onto the stack", () => {
  const stroke = pack(1, { width: 2 }, line);
  expect(lowest(Array(32_000).fill(stroke))).toBe(60);
  expect(lowest([])).toBe(0);
});
