// Pencil strokes: how they are stored, simplified, and drawn. A drawing is 1000 units wide on every screen.

import type { Ink, Stroke } from "@notes/contract";

export const WIDE = 1000;

/** `p` is the pressure from 0 to 1, or 0 when the device reported none. */
export interface Point {
  readonly x: number;
  readonly y: number;
  readonly p: number;
}

const MOST_PRESSURE = 255;

export function unpack(stroke: Stroke): Point[] {
  const points: Point[] = [];
  let x = 0;
  let y = 0;
  for (let at = 0; at + 2 < stroke.points.length; at += 3) {
    x += stroke.points[at] ?? 0;
    y += stroke.points[at + 1] ?? 0;
    points.push({ x, y, p: (stroke.points[at + 2] ?? 0) / MOST_PRESSURE });
  }
  return points;
}

export function pack(id: number, width: number, points: readonly Point[]): Stroke {
  const packed: number[] = [];
  let x = 0;
  let y = 0;
  for (const point of points) {
    const [nextX, nextY] = [Math.round(point.x), Math.round(point.y)];
    packed.push(
      nextX - x,
      nextY - y,
      Math.round(Math.min(1, Math.max(0, point.p)) * MOST_PRESSURE),
    );
    [x, y] = [nextX, nextY];
  }
  return { id, width, points: packed };
}

function distance(point: Point, from: Point, to: Point): number {
  const [dx, dy] = [to.x - from.x, to.y - from.y];
  const length = dx * dx + dy * dy;
  const along = length ? ((point.x - from.x) * dx + (point.y - from.y) * dy) / length : 0;
  const near = Math.min(1, Math.max(0, along));
  return Math.hypot(point.x - (from.x + near * dx), point.y - (from.y + near * dy));
}

/** Drops points that lie within `tolerance` of the line between their neighbors (Ramer-Douglas-Peucker). */
export function thinned(points: readonly Point[], tolerance: number): Point[] {
  if (points.length < 3) return [...points];
  const keep = new Uint8Array(points.length);
  keep[0] = 1;
  keep[points.length - 1] = 1;
  const spans: [number, number][] = [[0, points.length - 1]];
  for (let span = spans.pop(); span; span = spans.pop()) {
    const [from, to] = span;
    const [first, last] = [points[from], points[to]];
    if (!first || !last) continue;
    let far = -1;
    let most = tolerance;
    for (let at = from + 1; at < to; at++) {
      const point = points[at];
      const off = point ? distance(point, first, last) : 0;
      if (off > most) [far, most] = [at, off];
    }
    if (far > 0) {
      keep[far] = 1;
      spans.push([from, far], [far, to]);
    }
  }
  return points.filter((_, at) => keep[at]);
}

const round = (value: number) => Math.round(value * 10) / 10;

/** A stroke's outline as a filled path: wider under pressure and tapered at both ends. */
export function outline(points: readonly Point[], width: number): string {
  const first = points[0];
  if (!first) return "";
  const half = width / 2;
  if (points.length === 1) {
    return `M${round(first.x - half)} ${round(first.y)}a${half} ${half} 0 1 0 ${width} 0a${half} ${half} 0 1 0 ${-width} 0Z`;
  }
  const last = points.length - 1;
  const left: [number, number][] = [];
  const right: [number, number][] = [];
  points.forEach((point, at) => {
    const before = points[Math.max(0, at - 1)] ?? point;
    const after = points[Math.min(last, at + 1)] ?? point;
    const length = Math.hypot(after.x - before.x, after.y - before.y) || 1;
    const [nx, ny] = [-(after.y - before.y) / length, (after.x - before.x) / length];
    const pressed = point.p ? 0.45 + 1.1 * point.p : 1;
    const end = Math.min(1, 0.55 + 0.45 * Math.min(at, last - at));
    const reach = half * pressed * end;
    left.push([point.x + nx * reach, point.y + ny * reach]);
    right.push([point.x - nx * reach, point.y - ny * reach]);
  });
  const through = (side: [number, number][]) =>
    side
      .slice(1)
      .map(([x, y], at) => {
        const next = side[at + 2];
        return next
          ? `Q${round(x)} ${round(y)} ${round((x + next[0]) / 2)} ${round((y + next[1]) / 2)}`
          : `L${round(x)} ${round(y)}`;
      })
      .join("");
  const back = [...right].reverse();
  const [start, turn] = [left[0], back[0]];
  if (!start || !turn) return "";
  const cap = round(half * 0.55);
  return `M${round(start[0])} ${round(start[1])}${through(left)}A${cap} ${cap} 0 0 1 ${round(turn[0])} ${round(turn[1])}${through(back)}A${cap} ${cap} 0 0 1 ${round(start[0])} ${round(start[1])}Z`;
}

/** Whether a stroke passes within `reach` of a point. */
export function touches(points: readonly Point[], x: number, y: number, reach: number): boolean {
  const at = { x, y, p: 0 };
  return points.some((point, index) => distance(at, points[index - 1] ?? point, point) <= reach);
}

export function lowest(ink: Ink): number {
  return Math.max(0, ...ink.strokes.flatMap((stroke) => unpack(stroke).map((point) => point.y)));
}

const SVG = "http://www.w3.org/2000/svg";

export function strokePath(stroke: Stroke): SVGPathElement {
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", outline(unpack(stroke), stroke.width));
  path.dataset.stroke = String(stroke.id);
  return path;
}

export function picture(ink: Ink): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", `0 0 ${WIDE} ${ink.height}`);
  svg.setAttribute("aria-hidden", "true");
  svg.append(...ink.strokes.map(strokePath));
  return svg;
}
