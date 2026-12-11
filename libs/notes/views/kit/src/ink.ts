import type { Color, Ink, Stroke, Tool } from "@notes/contract";

export const WIDE = 1000;

export interface Point {
  readonly x: number;
  readonly y: number;
  readonly p: number;
}

const MOST_PRESSURE = 255;

const unpacked = new WeakMap<Stroke, readonly Point[]>();

export function unpack(stroke: Stroke): readonly Point[] {
  const known = unpacked.get(stroke);
  if (known) return known;
  const points: Point[] = [];
  let x = 0;
  let y = 0;
  for (let at = 0; at + 2 < stroke.points.length; at += 3) {
    x += stroke.points[at] ?? 0;
    y += stroke.points[at + 1] ?? 0;
    points.push({ x, y, p: (stroke.points[at + 2] ?? 0) / MOST_PRESSURE });
  }
  unpacked.set(stroke, points);
  return points;
}

export interface Nib {
  readonly width: number;
  readonly tool?: Tool | undefined;
  readonly color?: Color | undefined;
}

export function strokeId(): number {
  const [high = 0, low = 0] = crypto.getRandomValues(new Uint32Array(2));
  return (high & 0x1fffff) * 0x100000000 + low;
}

export function pack(id: number, nib: Nib, points: readonly Point[]): Stroke {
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
  return {
    id,
    width: nib.width,
    points: packed,
    ...(nib.tool ? { tool: nib.tool } : {}),
    ...(nib.color ? { color: nib.color } : {}),
  };
}

function distance(point: Point, from: Point, to: Point): number {
  const [dx, dy] = [to.x - from.x, to.y - from.y];
  const length = dx * dx + dy * dy;
  const along = length ? ((point.x - from.x) * dx + (point.y - from.y) * dy) / length : 0;
  const near = Math.min(1, Math.max(0, along));
  return Math.hypot(point.x - (from.x + near * dx), point.y - (from.y + near * dy));
}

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

// With `from` and `until`, the outline of that stretch of the stroke only, which meets the outline of the next
// stretch where they share a point.
export function outline(
  points: readonly Point[],
  width: number,
  from = 0,
  until = points.length,
): string {
  const first = points[from];
  if (!first) return "";
  const half = width / 2;
  if (points.length === 1) {
    return `M${round(first.x - half)} ${round(first.y)}a${half} ${half} 0 1 0 ${width} 0a${half} ${half} 0 1 0 ${-width} 0Z`;
  }
  const last = points.length - 1;
  const count = Math.min(until, points.length) - from;
  const left = new Float64Array(count * 2);
  const right = new Float64Array(count * 2);
  for (let at = 0; at < count; at++) {
    const index = from + at;
    const point = points[index] ?? first;
    const before = points[index > 0 ? index - 1 : 0] ?? point;
    const after = points[index < last ? index + 1 : last] ?? point;
    const length = Math.hypot(after.x - before.x, after.y - before.y) || 1;
    const [nx, ny] = [-(after.y - before.y) / length, (after.x - before.x) / length];
    const pressed = point.p ? 0.45 + 1.1 * point.p : 1;
    const end = Math.min(1, 0.55 + 0.45 * Math.min(index, last - index));
    const reach = half * pressed * end;
    const back = count - 1 - at;
    left[at * 2] = point.x + nx * reach;
    left[at * 2 + 1] = point.y + ny * reach;
    right[back * 2] = point.x - nx * reach;
    right[back * 2 + 1] = point.y - ny * reach;
  }
  const through = (side: Float64Array) => {
    let path = "";
    for (let at = 1; at < count; at++) {
      const [x, y] = [side[at * 2] ?? 0, side[at * 2 + 1] ?? 0];
      path +=
        at < count - 1
          ? `Q${round(x)} ${round(y)} ${round((x + (side[at * 2 + 2] ?? 0)) / 2)} ${round((y + (side[at * 2 + 3] ?? 0)) / 2)}`
          : `L${round(x)} ${round(y)}`;
    }
    return path;
  };
  const [startX, startY] = [round(left[0] ?? 0), round(left[1] ?? 0)];
  const cap = round(half * 0.55);
  return `M${startX} ${startY}${through(left)}A${cap} ${cap} 0 0 1 ${round(right[0] ?? 0)} ${round(right[1] ?? 0)}${through(right)}A${cap} ${cap} 0 0 1 ${startX} ${startY}Z`;
}

export function touches(points: readonly Point[], x: number, y: number, reach: number): boolean {
  const at = { x, y, p: 0 };
  return points.some((point, index) => distance(at, points[index - 1] ?? point, point) <= reach);
}

export function lowest(ink: Ink): number {
  return Math.max(0, ...ink.strokes.flatMap((stroke) => unpack(stroke).map((point) => point.y)));
}

/** Whether two sets of drawings are the same. A stroke never changes once it is drawn, so its ID stands for it. */
export function sameInks(
  one: Readonly<Record<string, Ink>>,
  other: Readonly<Record<string, Ink>>,
): boolean {
  if (one === other) return true;
  const ids = Object.keys(one);
  if (ids.length !== Object.keys(other).length) return false;
  return ids.every((id) => {
    const [mine, theirs] = [one[id], other[id]];
    return (
      mine !== undefined &&
      theirs !== undefined &&
      mine.height === theirs.height &&
      mine.paper === theirs.paper &&
      mine.strokes.length === theirs.strokes.length &&
      mine.strokes.every((stroke, at) => stroke.id === theirs.strokes[at]?.id)
    );
  });
}

const SVG = "http://www.w3.org/2000/svg";

export function strokePath(stroke: Stroke): SVGPathElement {
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", outline(unpack(stroke), stroke.width));
  path.dataset.stroke = String(stroke.id);
  if (stroke.color) path.dataset.color = stroke.color;
  return path;
}

export function sheet(ink: Ink): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("aria-hidden", "true");
  const marks = document.createElementNS(SVG, "g");
  marks.classList.add("marks");
  const pens = document.createElementNS(SVG, "g");
  pens.classList.add("pens");
  svg.append(marks, pens);
  resize(svg, ink);
  return svg;
}

export function resize(svg: SVGSVGElement, ink: Ink): void {
  const box = `0 0 ${WIDE} ${ink.height}`;
  if (svg.getAttribute("viewBox") !== box) svg.setAttribute("viewBox", box);
}

const shown = new WeakMap<SVGSVGElement, Ink>();

export function redraw(svg: SVGSVGElement, ink: Ink): void {
  resize(svg, ink);
  if (shown.get(svg) === ink) return;
  shown.set(svg, ink);
  const wanted = new Set(ink.strokes.map((stroke) => String(stroke.id)));
  const paths = new Map<string, SVGPathElement>();
  for (const path of svg.querySelectorAll<SVGPathElement>("path[data-stroke]")) {
    const id = path.dataset.stroke ?? "";
    if (wanted.has(id)) paths.set(id, path);
    else path.remove();
  }
  const previous = new Map<SVGGElement, Element>();
  const groups = new Map<Tool | undefined, SVGGElement>();
  for (const stroke of ink.strokes) {
    const group = groups.get(stroke.tool) ?? layer(svg, stroke.tool);
    groups.set(stroke.tool, group);
    let path = paths.get(String(stroke.id));
    paths.delete(String(stroke.id));
    if (path?.parentNode !== group) {
      path?.remove();
      path = strokePath(stroke);
    }
    const before = previous.get(group);
    const next = before ? before.nextSibling : group.firstChild;
    if (path !== next) group.insertBefore(path, next);
    previous.set(group, path);
  }
}

export function forget(svg: SVGSVGElement): void {
  shown.delete(svg);
}

export function layer(svg: SVGSVGElement, tool: Tool | undefined): SVGGElement {
  return svg.querySelector(tool === "marker" ? ":scope > .marks" : ":scope > .pens") as SVGGElement;
}

export function scaleOf(svg: SVGSVGElement): { box: DOMRect; scale: number } {
  const box = svg.getBoundingClientRect();
  return { box, scale: box.width ? WIDE / box.width : 0 };
}

export function inDrawing(
  { box, scale }: { box: DOMRect; scale: number },
  x: number,
  y: number,
  p: number,
): Point {
  const clampedX = Math.min(WIDE, Math.max(0, (x - box.left) * scale));
  const clampedY = Math.max(0, (y - box.top) * scale);
  return { x: clampedX, y: clampedY, p };
}
