import { expect, test } from "bun:test";
import { type Point, pack, unpack } from "./ink";
import { lassoed, scribbledOut, shifted, straightened } from "./shapes";

/** Points every few units along a path through `corners`. */
function along(...corners: [number, number][]): Point[] {
  const points: Point[] = [];
  corners.forEach(([x, y], at) => {
    const [fromX, fromY] = corners[at - 1] ?? [x, y];
    const steps = Math.max(1, Math.ceil(Math.hypot(x - fromX, y - fromY) / 4));
    for (let step = at ? 1 : 0; step <= steps; step++) {
      points.push({
        x: fromX + ((x - fromX) * step) / steps,
        y: fromY + ((y - fromY) * step) / steps,
        p: 0.5,
      });
    }
  });
  return points;
}

const word = pack(1, { width: 5 }, along([100, 100], [200, 100]));
const elsewhere = pack(2, { width: 5 }, along([100, 400], [200, 400]));

test("a scribble over a word erases it and leaves the strokes beside it", () => {
  const scribble = along([90, 85], [210, 115], [90, 85], [210, 115], [90, 85], [210, 115]);
  expect(scribbledOut(scribble, [word, elsewhere])).toEqual([word]);
});

test("a loop around a word and handwriting over it erase nothing", () => {
  const loop = Array.from({ length: 64 }, (_, at) => ({
    x: 150 + 70 * Math.cos((at / 63) * 2 * Math.PI),
    y: 100 + 25 * Math.sin((at / 63) * 2 * Math.PI),
    p: 0.5,
  }));
  const written = along(
    [100, 110],
    [110, 80],
    [120, 110],
    [130, 80],
    [140, 110],
    [150, 80],
    [160, 110],
  );
  expect(scribbledOut(loop, [word])).toEqual([]);
  expect(scribbledOut(written, [word])).toEqual([]);
});

test("a nearly straight line straightens, and a curve or a short line does not", () => {
  const shaky = along([0, 0], [50, 3], [100, -2], [200, 1]);
  expect(straightened(shaky)?.map((point) => [point.x, point.y])).toEqual([
    [0, 0],
    [200, 1],
  ]);
  expect(straightened(along([0, 0], [100, 60], [200, 0]))).toBeUndefined();
  expect(straightened(along([0, 0], [20, 0]))).toBeUndefined();
});

test("the lasso chooses the strokes that it surrounds", () => {
  const around = along([80, 60], [220, 60], [220, 140], [80, 140], [80, 60]);
  expect(lassoed([word, elsewhere], around)).toEqual([word]);
});

test("a lasso or a scribble over one end of a straightened line leaves the line", () => {
  const line = pack(3, { width: 5 }, [
    { x: 100, y: 200, p: 0.5 },
    { x: 400, y: 200, p: 0.5 },
  ]);
  const end = along([340, 180], [420, 180], [420, 220], [340, 220], [340, 180]);
  const most = along([150, 180], [420, 180], [420, 220], [150, 220], [150, 180]);
  const scribble = along([360, 190], [410, 210], [360, 190], [410, 210], [360, 190], [410, 210]);
  expect(lassoed([line], end)).toEqual([]);
  expect(lassoed([line], most)).toEqual([line]);
  expect(scribbledOut(scribble, [line])).toEqual([]);
});

test("a moved stroke keeps its shape, as only its first point is absolute", () => {
  const moved = shifted(word, 30, -20, 9);
  expect(moved.id).toBe(9);
  expect(unpack(moved).map((point) => [point.x, point.y])).toEqual(
    unpack(word).map((point) => [point.x + 30, point.y - 20]),
  );
});
