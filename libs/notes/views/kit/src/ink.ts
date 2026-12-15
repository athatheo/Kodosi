import type { Color, Ink, SketchPath, Stroke, Tool } from "@notes/contract";

export const WIDE = 1000;
export const PAGE = "page:";

export interface Point {
  readonly x: number;
  readonly y: number;
  readonly p: number;
}

const MOST_PRESSURE = 255;

export function firstY(stroke: Stroke): number {
  return (stroke.points[1] ?? 0) / (stroke.subunits ?? 1);
}

export function unpack(stroke: Stroke): readonly Point[] {
  const points: Point[] = [];
  const subunits = stroke.subunits ?? 1;
  let x = 0;
  let y = 0;
  for (let at = 0; at + 2 < stroke.points.length; at += 3) {
    x += stroke.points[at] ?? 0;
    y += stroke.points[at + 1] ?? 0;
    points.push({
      x: x / subunits,
      y: y / subunits,
      p: (stroke.points[at + 2] ?? 0) / MOST_PRESSURE,
    });
  }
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

export function pack(id: number, nib: Nib, points: readonly Point[], subunits = 1): Stroke {
  const packed: number[] = [];
  let x = 0;
  let y = 0;
  for (const point of points) {
    const nextX = Math.round(point.x * subunits);
    const nextY = Math.round(point.y * subunits);
    const pressure = Math.round(Math.min(1, Math.max(0, point.p)) * MOST_PRESSURE);
    if (packed.length && x === nextX && y === nextY) {
      packed[packed.length - 1] = Math.max(packed[packed.length - 1]!, pressure);
      continue;
    }
    packed.push(nextX - x, nextY - y, pressure);
    [x, y] = [nextX, nextY];
  }
  return {
    id,
    width: nib.width,
    points: packed,
    ...(subunits !== 1 && { subunits }),
    ...(nib.tool ? { tool: nib.tool } : {}),
    ...(nib.color ? { color: nib.color } : {}),
  };
}

function radius(pressure: number, width: number): number {
  return width * (pressure ? 0.225 + 0.55 * pressure : 0.5);
}

function distanceSquared(point: Point, from: Point, to: Point, width: number): number {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const x = point.x - from.x;
  const y = point.y - from.y;
  const length = dx * dx + dy * dy;
  const along = length ? Math.min(1, Math.max(0, (x * dx + y * dy) / length)) : 0;
  const offX = x - along * dx;
  const offY = y - along * dy;
  const center = offX * offX + offY * offY;
  if (!width) return center;
  const start = radius(from.p, width);
  const change = radius(point.p, width) - (start + along * (radius(to.p, width) - start));
  return center + change * change;
}

export function thinned(points: readonly Point[], tolerance: number, width: number): Point[] {
  if (points.length < 3) return [...points];
  const keep = new Uint8Array(points.length);
  keep[0] = 1;
  keep[points.length - 1] = 1;
  const spans = [0, points.length - 1];
  while (spans.length) {
    const to = spans.pop()!;
    const from = spans.pop()!;
    const [first, last] = [points[from], points[to]];
    if (!first || !last) continue;
    let far = -1;
    let most = tolerance * tolerance;
    for (let at = from + 1; at < to; at++) {
      const point = points[at];
      const off = point ? distanceSquared(point, first, last, width) : 0;
      if (off > most) [far, most] = [at, off];
    }
    if (far > 0) {
      keep[far] = 1;
      spans.push(from, far, far, to);
    }
  }
  return points.filter((_, at) => keep[at]);
}

const round = (value: number) => Math.round(value * 100) / 100;

// Wind each join and tapered strip the same way so backtracking never cuts a hole in the fill.
function outline(points: readonly Point[], width: number, from = 0, until = points.length): string {
  let path = "";
  let previousRadius = 0;
  for (let at = from; at < until && at < points.length; at++) {
    const { x, y, p } = points[at]!;
    const r = round(radius(p, width));
    path += `M${round(x - r)} ${round(y)}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0Z`;
    const start = at > from ? points[at - 1] : undefined;
    if (start && (x !== start.x || y !== start.y)) {
      const dx = x - start.x;
      const dy = y - start.y;
      const length = Math.hypot(dx, dy);
      const nx = -dy / length;
      const ny = dx / length;
      path += `M${round(start.x + nx * previousRadius)} ${round(start.y + ny * previousRadius)}`;
      path += `L${round(x + nx * r)} ${round(y + ny * r)}L${round(x - nx * r)} ${round(y - ny * r)}`;
      path += `L${round(start.x - nx * previousRadius)} ${round(start.y - ny * previousRadius)}Z`;
    }
    previousRadius = r;
  }
  return path;
}

export function paintPath(
  path: SVGPathElement,
  points: readonly Point[],
  width: number,
  from = 0,
  until = points.length,
): void {
  if (!path.hasAttribute("stroke-width")) {
    path.setAttribute("d", outline(points, width, from, until));
    return;
  }
  let d = "";
  for (let i = from; i < until; i++) {
    const point = points[i]!;
    d += `${i === from ? "M" : "L"}${round(point.x)} ${round(point.y)}`;
  }
  path.setAttribute("d", until === from + 1 ? `${d}h0` : d);
}

export function touches(points: readonly Point[], x: number, y: number, reach: number): boolean {
  const at = { x, y, p: 0 };
  const squared = reach * reach;
  for (let index = 0; index < points.length; index++) {
    const point = points[index]!;
    if (distanceSquared(at, points[index - 1] ?? point, point, 0) <= squared) return true;
  }
  return false;
}

export function sameSketch(a: Ink["sketch"], b: Ink["sketch"]): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  return a.every((path, at) => {
    const other = b[at];
    return path.d === other?.d && path.rgb === other.rgb && path.tenths === other.tenths;
  });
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
      sameSketch(mine.sketch, theirs.sketch) &&
      mine.strokes.length === theirs.strokes.length &&
      mine.strokes.every((stroke, at) => {
        const other = theirs.strokes[at];
        return stroke.id === other?.id && stroke.row === other.row;
      })
    );
  });
}

const SVG = "http://www.w3.org/2000/svg";

function illustration(paths: readonly SketchPath[], height: number): SVGSVGElement {
  const drawing = document.createElementNS(SVG, "svg");
  drawing.classList.add("sketch");
  drawing.setAttribute("aria-hidden", "true");
  drawing.setAttribute("viewBox", `0 0 ${WIDE} ${height}`);
  drawing.setAttribute("fill", "none");
  drawing.setAttribute("stroke-linecap", "round");
  drawing.setAttribute("stroke-linejoin", "round");
  for (const { d, rgb, tenths } of paths) {
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    path.setAttribute(tenths ? "stroke" : "fill", `#${rgb.toString(16).padStart(6, "0")}`);
    if (tenths) path.setAttribute("stroke-width", String(tenths / 10));
    drawing.append(path);
  }
  return drawing;
}

const drawnAt = new WeakMap<SVGPathElement, number>();

export function preview(stroke: Stroke): SVGPathElement {
  const path = document.createElementNS(SVG, "path");
  const points = unpack(stroke);
  if (stroke.tool === "marker" && points.every((point) => !point.p))
    path.setAttribute("stroke-width", String(stroke.width));
  paintPath(path, points, stroke.width);
  if (stroke.color) path.dataset.color = stroke.color;
  return path;
}

function strokePath(stroke: Stroke): SVGPathElement {
  const path = preview(stroke);
  path.dataset.stroke = String(stroke.id);
  drawnAt.set(path, stroke.points[1] ?? 0);
  return path;
}

export function sheet(ink: Ink): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.classList.add("ink-sheet");
  svg.setAttribute("aria-hidden", "true");
  const marks = document.createElementNS(SVG, "g");
  marks.classList.add("marks");
  const pens = document.createElementNS(SVG, "g");
  pens.classList.add("pens");
  svg.append(marks, pens);
  resize(svg, ink);
  return svg;
}

export function inkSheet(element: HTMLElement): SVGSVGElement | null {
  return element.querySelector<SVGSVGElement>(":scope > .ink-sheet");
}

export function resize(svg: SVGSVGElement, ink: Ink): void {
  const box = `0 0 ${WIDE} ${ink.height}`;
  if (svg.getAttribute("viewBox") !== box) svg.setAttribute("viewBox", box);
}

const shown = new WeakMap<SVGSVGElement, Ink>();

export function redraw(svg: SVGSVGElement, ink: Ink): void {
  resize(svg, ink);
  const previousInk = shown.get(svg);
  if (previousInk === ink) return;
  if (!sameSketch(previousInk?.sketch, ink.sketch)) {
    if (svg.previousElementSibling?.classList.contains("sketch"))
      svg.previousElementSibling.remove();
    if (ink.sketch) svg.before(illustration(ink.sketch, ink.height));
  }
  shown.set(svg, ink);
  if (previousInk?.strokes === ink.strokes) return;
  const added = ink.strokes.at(-1);
  if (
    previousInk &&
    added &&
    previousInk.strokes.length + 1 === ink.strokes.length &&
    previousInk.strokes.every((stroke, i) => stroke === ink.strokes[i])
  ) {
    layer(svg, added.tool).append(strokePath(added));
    return;
  }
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
    if (path?.parentNode !== group || drawnAt.get(path) !== stroke.points[1]) {
      path?.remove();
      path = strokePath(stroke);
    }
    const before = previous.get(group);
    const next = before ? before.nextSibling : group.firstChild;
    if (path !== next) group.insertBefore(path, next);
    previous.set(group, path);
  }
}

export function layer(svg: SVGSVGElement, tool: Tool | undefined): SVGGElement {
  return svg.querySelector(tool === "marker" ? ":scope > .marks" : ":scope > .pens") as SVGGElement;
}

export function scaleOf(svg: SVGSVGElement) {
  const box = svg.getBoundingClientRect();
  const limit = svg.parentElement?.dataset.kind === "file" ? svg.viewBox.baseVal.height : Infinity;
  return { box, scale: box.width ? WIDE / box.width : 0, limit };
}

export function inDrawing(
  { box, scale, limit }: ReturnType<typeof scaleOf>,
  x: number,
  y: number,
  p: number,
): Point {
  const clampedX = Math.min(WIDE, Math.max(0, (x - box.left) * scale));
  const clampedY = Math.min(limit, Math.max(0, (y - box.top) * scale));
  return { x: clampedX, y: clampedY, p };
}
