import { expect, test } from "bun:test";
import { redrawn } from "./drawing";
import { outline, pack, thinned, touches, unpack } from "./ink";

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

test("thinning keeps the corner and the ends and drops what a straight line already shows", () => {
  expect(thinned(line, 1).map((point) => point.x + point.y)).toEqual([20, 50, 100]);
});

test("the eraser finds a stroke where it passes, between its points too", () => {
  expect(touches(line, 40, 35, 3)).toBe(true);
  expect(touches(line, 60, 35, 3)).toBe(false);
});

test("a stroke is a closed shape, and a dot is a circle", () => {
  expect(outline(line, 8)).toMatch(/^M[\d. -]+Q.*Z$/);
  expect(outline([{ x: 5, y: 5, p: 0 }], 8)).toBe("M1 5a4 4 0 1 0 8 0a4 4 0 1 0 -8 0Z");
});

test("a stroke drawn in pieces has no seam where two pieces meet", () => {
  const end = /L([\d.-]+) ([\d.-]+)A/.exec(outline(line, 8, 0, 3))?.slice(1);
  const start = /^M([\d.-]+) ([\d.-]+)/.exec(outline(line, 8, 2))?.slice(1);
  expect(end).toHaveLength(2);
  expect(end).toEqual(start);
});

test("a gesture made while another device changed the drawing keeps both", () => {
  const stroke = (id: number) => pack(id, { width: 5 }, line);
  const from = { height: 240, strokes: [stroke(1), stroke(2)] };
  const drawn = { height: 480, strokes: [stroke(2), stroke(4)] };
  const kept = { height: 240, strokes: [stroke(1), stroke(2), stroke(3)] };
  const both = redrawn(kept, from, drawn);
  expect(both.strokes.map((one) => one.id)).toEqual([2, 3, 4]);
  expect(both.height).toBe(480);
  expect(redrawn(undefined, from, drawn)).toBe(drawn);
});
