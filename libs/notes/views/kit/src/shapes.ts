import type { Color, Stroke } from "@notes/contract";
import { type Point, touches, unpack } from "./ink";

export interface Box {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

const SCRIBBLE_TURNS = 4;
const SCRIBBLE_DENSITY = 1.5;
const SCRIBBLED_SHARE = 0.5;
const SCRIBBLE_CROSSINGS = 2;
const SCRIBBLE_REACH = 4;

const SHORTEST_LINE = 24;
const LINE_STRAY = 0.08;
const LEAST_STRAY = 6;

const LASSOED_SHARE = 0.5;
const PIECE = 8;

export function boxOf(points: readonly Point[]): Box | undefined {
  const first = points[0];
  if (!first) return undefined;
  let [left, top, right, bottom] = [first.x, first.y, first.x, first.y];
  for (const point of points) {
    left = Math.min(left, point.x);
    top = Math.min(top, point.y);
    right = Math.max(right, point.x);
    bottom = Math.max(bottom, point.y);
  }
  return { left, top, right, bottom };
}

const boxes = new WeakMap<Stroke, Box>();

export function strokeBox(stroke: Stroke): Box | undefined {
  const known = boxes.get(stroke);
  if (known) return known;
  const { points, subunits = 1 } = stroke;
  if (points.length < 3) return undefined;
  let x = points[0]!;
  let y = points[1]!;
  let [left, top, right, bottom] = [x, y, x, y];
  for (let at = 3; at + 2 < points.length; at += 3) {
    x += points[at]!;
    y += points[at + 1]!;
    left = Math.min(left, x);
    top = Math.min(top, y);
    right = Math.max(right, x);
    bottom = Math.max(bottom, y);
  }
  const box = {
    left: left / subunits,
    top: top / subunits,
    right: right / subunits,
    bottom: bottom / subunits,
  };
  boxes.set(stroke, box);
  return box;
}

export function lowest(strokes: readonly Stroke[]): number {
  let bottom = 0;
  for (const stroke of strokes) bottom = Math.max(bottom, strokeBox(stroke)?.bottom ?? 0);
  return bottom;
}

export function meets(box: Box, other: Box, reach: number): boolean {
  return (
    box.left - reach <= other.right &&
    box.right + reach >= other.left &&
    box.top - reach <= other.bottom &&
    box.bottom + reach >= other.top
  );
}

export function boundsOf(strokes: readonly Stroke[]): Box | undefined {
  let bounds: Box | undefined;
  for (const stroke of strokes) {
    const box = strokeBox(stroke);
    if (!box) continue;
    const half = stroke.width / 2;
    bounds = {
      left: Math.min(bounds?.left ?? Infinity, box.left - half),
      top: Math.min(bounds?.top ?? Infinity, box.top - half),
      right: Math.max(bounds?.right ?? -Infinity, box.right + half),
      bottom: Math.max(bounds?.bottom ?? -Infinity, box.bottom + half),
    };
  }
  return bounds;
}

function turns(values: readonly number[], threshold: number): number {
  let count = 0;
  let direction = 0;
  let extreme = values[0] ?? 0;
  for (const value of values) {
    if (direction === 0) {
      if (Math.abs(value - extreme) >= threshold)
        [direction, extreme] = [Math.sign(value - extreme), value];
    } else if ((value - extreme) * direction > 0) {
      extreme = value;
    } else if (Math.abs(value - extreme) >= threshold) {
      count++;
      [direction, extreme] = [-direction, value];
    }
  }
  return count;
}

function length(points: readonly Point[]): number {
  let total = 0;
  for (let at = 1; at < points.length; at++) {
    const [from, to] = [points[at - 1], points[at]];
    if (from && to) total += Math.hypot(to.x - from.x, to.y - from.y);
  }
  return total;
}

function shareWithin(points: readonly Point[], within: (x: number, y: number) => boolean): number {
  let [total, kept] = [0, 0];
  for (let at = 1; at < points.length; at++) {
    const [from, to] = [points[at - 1], points[at]];
    if (!from || !to) continue;
    const span = Math.hypot(to.x - from.x, to.y - from.y);
    const pieces = Math.max(1, Math.ceil(span / PIECE));
    for (let piece = 0; piece < pieces; piece++) {
      const along = (piece + 0.5) / pieces;
      if (within(from.x + (to.x - from.x) * along, from.y + (to.y - from.y) * along))
        kept += span / pieces;
    }
    total += span;
  }
  if (total > 0) return kept / total;
  const first = points[0];
  return first && within(first.x, first.y) ? 1 : 0;
}

export function scribbledOut(points: readonly Point[], strokes: readonly Stroke[]): Stroke[] {
  const box = boxOf(points);
  if (!box) return [];
  const [wide, tall] = [box.right - box.left, box.bottom - box.top];
  const along = wide >= tall ? points.map((point) => point.x) : points.map((point) => point.y);
  const span = Math.max(wide, tall);
  if (turns(along, Math.max(8, span * 0.2)) < SCRIBBLE_TURNS) return [];
  if (length(points) < SCRIBBLE_DENSITY * 2 * (wide + tall)) return [];
  const under = (x: number, y: number) =>
    x >= box.left - SCRIBBLE_REACH &&
    x <= box.right + SCRIBBLE_REACH &&
    y >= box.top - SCRIBBLE_REACH &&
    y <= box.bottom + SCRIBBLE_REACH;
  return strokes.filter((stroke) => {
    const area = strokeBox(stroke);
    if (!area || !meets(area, box, SCRIBBLE_REACH)) return false;
    const own = unpack(stroke);
    if (shareWithin(own, under) < SCRIBBLED_SHARE) return false;
    const reach = SCRIBBLE_REACH + stroke.width / 2;
    let crossings = 0;
    let near = false;
    for (const point of points) {
      const now = touches(own, point.x, point.y, reach);
      if (now && !near) crossings++;
      near = now;
    }
    return crossings >= SCRIBBLE_CROSSINGS;
  });
}

export function straightened(points: readonly Point[]): Point[] | undefined {
  const [first, last] = [points[0], points.at(-1)];
  if (!first || !last) return undefined;
  const chord = Math.hypot(last.x - first.x, last.y - first.y);
  if (chord < SHORTEST_LINE) return undefined;
  const stray = Math.max(LEAST_STRAY, chord * LINE_STRAY);
  const [dx, dy] = [(last.x - first.x) / chord, (last.y - first.y) / chord];
  const off = (point: Point) => Math.abs((point.x - first.x) * dy - (point.y - first.y) * dx);
  if (points.some((point) => off(point) > stray)) return undefined;
  const pressed = points.filter((point) => point.p > 0);
  const p = pressed.length ? pressed.reduce((sum, point) => sum + point.p, 0) / pressed.length : 0;
  return [
    { x: first.x, y: first.y, p },
    { x: last.x, y: last.y, p },
  ];
}

export function inside(polygon: readonly Point[], x: number, y: number): boolean {
  let within = false;
  for (let at = 0, before = polygon.length - 1; at < polygon.length; before = at++) {
    const [a, b] = [polygon[at], polygon[before]];
    if (!a || !b) continue;
    if (a.y > y !== b.y > y && x < ((b.x - a.x) * (y - a.y)) / (b.y - a.y) + a.x) within = !within;
  }
  return within;
}

export function lassoed(strokes: readonly Stroke[], polygon: readonly Point[]): Stroke[] {
  const around = boxOf(polygon);
  if (polygon.length < 3 || !around) return [];
  return strokes.filter((stroke) => {
    const area = strokeBox(stroke);
    if (!area || !meets(area, around, 0)) return false;
    return shareWithin(unpack(stroke), (x, y) => inside(polygon, x, y)) >= LASSOED_SHARE;
  });
}

export function shifted(stroke: Stroke, dx: number, dy: number, id: number): Stroke {
  const points = [...stroke.points];
  const subunits = stroke.subunits ?? 1;
  points[0] = (points[0] ?? 0) + Math.round(dx * subunits);
  points[1] = (points[1] ?? 0) + Math.round(dy * subunits);
  return { ...stroke, id, points };
}

export function recolored(stroke: Stroke, color: Color | undefined, id: number): Stroke {
  const { color: _old, ...rest } = stroke;
  return color ? { ...rest, id, color } : { ...rest, id };
}
