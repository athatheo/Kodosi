import { expect, test } from "bun:test";
import { pack, unpack } from "./ink";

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
