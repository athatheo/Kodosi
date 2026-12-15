import type { Ink } from "@notes/contract";
import { soon, trackPointer } from "./dom";
import {
  inDrawing,
  inkSheet,
  layer,
  type Nib,
  PAGE,
  type Point,
  pack,
  paintPath,
  preview,
  resize,
  scaleOf,
  strokeId,
  thinned,
  touches,
  unpack,
  WIDE,
} from "./ink";
import { ERASERS, type ShapeKind } from "./pens";
import { boxOf, meets, scribbledOut, straightened, strokeBox } from "./shapes";

export const NEW_DRAWING = 240;
const SUBUNITS = 64;
const HOLD_MILLIS = 550;
const HOLD_STRAY = 3;
/** A stroke under the pencil is drawn in pieces of this many points, so that each frame draws only its last piece. */
const PIECE = 32;

export function tall(reach: number, limit = Infinity): number {
  const rows = Math.max(1, Math.ceil((reach + NEW_DRAWING / 2) / NEW_DRAWING));
  return Math.min(limit, rows * NEW_DRAWING);
}

export function redrawn(kept: Ink | undefined, from: Ink, drawn: Ink): Ink {
  const had = new Set(from.strokes.map((stroke) => stroke.id));
  const added = drawn.strokes.filter((stroke) => !had.has(stroke.id));
  // If another device removed this drawing during the gesture, only the new
  // local marks belong on the page. Existing stroke IDs are immutable.
  if (!kept) {
    const { sketch: _sketch, ...paper } = drawn;
    return { ...paper, strokes: added };
  }
  const left = new Set(drawn.strokes.map((stroke) => stroke.id));
  return {
    ...kept,
    height: Math.max(kept.height, drawn.height),
    strokes: [
      ...kept.strokes.filter((stroke) => !had.has(stroke.id) || left.has(stroke.id)),
      ...added,
    ],
  };
}

export function erases(down: PointerEvent): boolean {
  return down.button === 5 || (down.buttons & 32) !== 0 || (down.buttons & 2) !== 0;
}

function samples(event: PointerEvent, point: (event: PointerEvent) => Point): Point[] {
  const fresh = (event.getCoalescedEvents?.() ?? [])
    .filter((e) => validSample(e, event))
    .map(point);
  return fresh.length ? fresh : [point(event)];
}

function validSample(sample: PointerEvent, source: PointerEvent): boolean {
  return (
    Number.isFinite(sample.clientX) &&
    Number.isFinite(sample.clientY) &&
    (sample.clientX !== 0 || sample.clientY !== 0 || (source.clientX === 0 && source.clientY === 0))
  );
}

function straddles(a: Point, b: Point, p: Point, q: Point): boolean {
  const side = (at: Point) => (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x);
  return side(p) * side(q) < 0;
}

function swept(line: readonly Point[], trail: readonly Point[], reach: number): boolean {
  if (trail.some((at) => touches(line, at.x, at.y, reach))) return true;
  if (trail.length < 2) return false;
  if (line.some((at) => touches(trail, at.x, at.y, reach))) return true;
  for (let i = 1; i < trail.length; i++) {
    const a = trail[i - 1]!;
    const b = trail[i]!;
    for (let j = 1; j < line.length; j++) {
      const p = line[j - 1]!;
      const q = line[j]!;
      if (straddles(a, b, p, q) && straddles(p, q, a, b)) return true;
    }
  }
  return false;
}

function eraseBatch(
  ink: Ink,
  batch: readonly Point[],
  radius: number,
  removed: Set<number>,
  hide?: (id: number) => void,
): void {
  const area = boxOf(batch);
  if (!area) return;
  for (const stroke of ink.strokes) {
    if (removed.has(stroke.id)) continue;
    const bounds = strokeBox(stroke);
    const reach = radius + stroke.width / 2;
    if (!bounds || !meets(bounds, area, reach)) continue;
    if (!swept(unpack(stroke), batch, reach)) continue;
    removed.add(stroke.id);
    hide?.(stroke.id);
  }
}

export function erased(
  ink: Ink,
  batch: readonly Point[],
  radius: number = ERASERS[1],
  removed = new Set<number>(),
): Ink | undefined {
  eraseBatch(ink, batch, radius, removed);
  return removed.size
    ? { ...ink, strokes: ink.strokes.filter((stroke) => !removed.has(stroke.id)) }
    : undefined;
}

function captureEraser(
  down: PointerEvent,
  element: HTMLElement,
  svg: SVGSVGElement,
  ink: Ink,
  radius: number,
  point: (event: PointerEvent) => Point,
  done: (ink: Ink | undefined) => void,
): () => void {
  const removed = new Set<number>();
  let paths: Map<number, SVGPathElement> | undefined;
  const hide = (id: number) => {
    if (!paths) {
      paths = new Map();
      for (const path of svg.querySelectorAll<SVGPathElement>("path[data-stroke]")) {
        paths.set(Number(path.dataset.stroke), path);
      }
    }
    paths.get(id)?.setAttribute("visibility", "hidden");
  };
  const clear = () => {
    for (const id of removed) paths?.get(id)?.removeAttribute("visibility");
  };
  let last = point(down);
  eraseBatch(ink, [last], radius, removed, hide);
  return trackPointer(
    element,
    down,
    (event) => {
      const batch = [last, ...samples(event, point)];
      eraseBatch(ink, batch, radius, removed, hide);
      last = batch.at(-1)!;
    },
    clear,
    (up) => done(up ? erased(ink, [last, point(up)], radius, removed) : undefined),
  );
}

export function tooShort(start: Point, end: Point): boolean {
  return Math.hypot(end.x - start.x, end.y - start.y) < 4;
}

export function shapePoints(kind: ShapeKind, start: Point, end: Point): Point[] {
  const p = 0;
  if (kind === "line") {
    return [
      { ...start, p },
      { ...end, p },
    ];
  }
  if (kind === "arrow") {
    const dx = end.x - start.x;
    const dy = end.y - start.y;
    const len = Math.hypot(dx, dy);
    if (len < 6) {
      return [
        { x: start.x, y: start.y, p },
        { x: end.x, y: end.y, p },
      ];
    }
    const angle = Math.atan2(dy, dx);
    const head = Math.min(28, Math.max(12, len * 0.24));
    const wing = Math.PI / 6;
    const tip = { x: end.x, y: end.y, p };
    const left = {
      x: end.x - head * Math.cos(angle - wing),
      y: end.y - head * Math.sin(angle - wing),
      p,
    };
    const right = {
      x: end.x - head * Math.cos(angle + wing),
      y: end.y - head * Math.sin(angle + wing),
      p,
    };
    return [{ x: start.x, y: start.y, p }, tip, left, tip, right];
  }
  if (kind === "rect") {
    return [
      { x: start.x, y: start.y, p },
      { x: end.x, y: start.y, p },
      { x: end.x, y: end.y, p },
      { x: start.x, y: end.y, p },
      { x: start.x, y: start.y, p },
    ];
  }
  const cx = (start.x + end.x) / 2;
  const cy = (start.y + end.y) / 2;
  const rx = Math.abs(end.x - start.x) / 2;
  const ry = Math.abs(end.y - start.y) / 2;
  if (kind === "triangle" || kind === "diamond") {
    const top = { x: cx, y: cy - ry, p };
    if (kind === "triangle")
      return [top, { x: cx + rx, y: cy + ry, p }, { x: cx - rx, y: cy + ry, p }, top];
    return [top, { x: cx + rx, y: cy, p }, { x: cx, y: cy + ry, p }, { x: cx - rx, y: cy, p }, top];
  }
  const steps = 36;
  const pts: Point[] = [];
  for (let i = 0; i <= steps; i += 1) {
    const a = (i / steps) * Math.PI * 2;
    pts.push({ x: cx + Math.cos(a) * rx, y: cy + Math.sin(a) * ry, p });
  }
  return pts;
}

export function finished(
  ink: Ink,
  points: readonly Point[],
  nib: Nib,
  kind: "handwriting" | "drawing" | "shape",
  limit: number,
): Ink {
  if (kind === "drawing" && !nib.tool) {
    const out = new Set(scribbledOut(points, ink.strokes));
    if (out.size) {
      return { ...ink, strokes: ink.strokes.filter((stroke) => !out.has(stroke)) };
    }
  }
  const samples = kind === "drawing" ? thinned(points, 1.5, nib.width) : points;
  const stroke = pack(strokeId(), nib, samples, kind === "drawing" ? 1 : SUBUNITS);
  const reach = strokeBox(stroke)?.bottom ?? 0;
  return {
    ...ink,
    height: Math.max(ink.height, tall(reach, limit)),
    strokes: [...ink.strokes, stroke],
  };
}

export function captureShape(
  down: PointerEvent,
  element: HTMLElement,
  ink: Ink,
  nib: Nib,
  kind: ShapeKind,
  done: (ink: Ink | undefined) => void,
): () => void {
  const svg = inkSheet(element);
  if (!svg) {
    done(undefined);
    return () => {};
  }
  const view = scaleOf(svg);
  const point = (event: PointerEvent): Point => inDrawing(view, event.clientX, event.clientY, 0);
  const start = point(down);
  let current = start;
  let { height } = ink;
  const grow = (reach: number) => {
    if (element.dataset.ink === PAGE) return;
    const next = tall(reach, view.limit);
    if (next <= height) return;
    height = next;
    svg.setAttribute("viewBox", `0 0 ${WIDE} ${height}`);
  };
  grow(start.y);
  const live = preview(pack(0, nib, [start], SUBUNITS));
  layer(svg, nib.tool).append(live);
  let waiting: (() => void) | undefined;
  const draw = () => {
    waiting = undefined;
    const pts = shapePoints(kind, start, current);
    paintPath(live, pts, nib.width);
  };
  const move = (event: PointerEvent) => {
    current = point(event);
    grow(current.y);
    waiting ??= soon(draw);
  };
  const clear = () => {
    waiting?.();
    live.remove();
    if (height !== ink.height) resize(svg, ink);
  };
  return trackPointer(element, down, move, clear, (up) => {
    if (!up) return done(undefined);
    current = point(up);
    if (tooShort(start, current)) return done(undefined);
    done(finished({ ...ink, height }, shapePoints(kind, start, current), nib, "shape", view.limit));
  });
}

export function capture(
  down: PointerEvent,
  element: HTMLElement,
  ink: Ink,
  nib: Nib | undefined,
  eraserRadius: number,
  done: (ink: Ink | undefined) => void,
  monoline: boolean,
  kind: "handwriting" | "drawing",
): () => void {
  const svg = inkSheet(element);
  if (!svg) {
    done(undefined);
    return () => {};
  }
  const view = scaleOf(svg);
  const point = (event: PointerEvent): Point =>
    inDrawing(view, event.clientX, event.clientY, monoline ? 0 : event.pressure);
  if (!nib) return captureEraser(down, element, svg, ink, eraserRadius, point, done);
  const points: Point[] = [point(down)];
  let { height } = ink;
  const grow = (reach: number) => {
    if (element.dataset.ink === PAGE) return;
    const next = tall(reach, view.limit);
    if (next <= height) return;
    height = next;
    svg.setAttribute("viewBox", `0 0 ${WIDE} ${height}`);
  };
  grow(points[0]?.y ?? 0);
  const live = preview(pack(0, nib, points, kind === "handwriting" ? SUBUNITS : 1));
  layer(svg, nib.tool).append(live);
  const pieces: SVGPathElement[] = [];
  /** The point where the live path starts, and where the finished pieces before it end. */
  let drawn = 0;
  let ahead: Point[] = [];
  let waiting: (() => void) | undefined;
  let straight = false;
  let resting = points[0];
  let hold: ReturnType<typeof setTimeout> | undefined;
  const draw = () => {
    waiting = undefined;
    if (straight) {
      paintPath(live, points, nib.width);
      return;
    }
    const known = points.length;
    while (known - drawn > PIECE + 1) {
      const piece = live.cloneNode() as SVGPathElement;
      paintPath(piece, points, nib.width, drawn, drawn + PIECE + 1);
      live.before(piece);
      pieces.push(piece);
      drawn += PIECE;
    }
    points.push(...ahead);
    paintPath(live, points, nib.width, drawn);
    points.length = known;
  };
  const straighten = () => {
    const line = straightened(points);
    if (!line) return;
    straight = true;
    points.splice(0, points.length, ...line);
    for (const piece of pieces.splice(0)) piece.remove();
    drawn = 0;
    draw();
  };
  const rest = (at: Point) => {
    if (straight || (resting && Math.hypot(at.x - resting.x, at.y - resting.y) <= HOLD_STRAY))
      return;
    resting = at;
    clearTimeout(hold);
    hold = setTimeout(straighten, HOLD_MILLIS);
  };
  const move = (event: PointerEvent) => {
    const seen = samples(event, point);
    const last = seen.at(-1);
    if (straight && last) {
      points[1] = { ...last, p: points[1]?.p ?? last.p };
    } else {
      points.push(...seen);
      if (kind === "drawing")
        ahead = (event.getPredictedEvents?.() ?? [])
          .filter((e) => validSample(e, event))
          .map(point);
    }
    if (last) {
      grow(last.y);
      if (kind === "drawing") rest(last);
    }
    waiting ??= soon(draw);
  };
  const clear = () => {
    waiting?.();
    clearTimeout(hold);
    live.remove();
    for (const piece of pieces) piece.remove();
    if (height !== ink.height) resize(svg, ink);
  };
  return trackPointer(element, down, move, clear, (up) => {
    if (!up) return done(undefined);
    const last = points.at(-1);
    const lift = point(up);
    if (last && (lift.x !== last.x || lift.y !== last.y)) {
      // Pressure drops to zero on lift. Preserve the width at the tip.
      const tip = { ...lift, p: last.p };
      if (straight) points[1] = tip;
      else points.push(tip);
    }
    done(finished({ ...ink, height }, points, nib, straight ? "shape" : kind, view.limit));
  });
}
