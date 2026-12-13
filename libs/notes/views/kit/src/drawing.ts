import type { Ink } from "@notes/contract";
import { soon, trackPointer } from "./dom";
import {
  inDrawing,
  layer,
  type Nib,
  outline,
  type Point,
  pack,
  resize,
  scaleOf,
  strokeId,
  strokePath,
  thinned,
  touches,
  unpack,
  WIDE,
} from "./ink";
import type { ShapeKind } from "./pens";
import { boxOf, meets, scribbledOut, straightened, strokeBox } from "./shapes";

export const NEW_DRAWING = 240;
const ERASER_REACH = 14;
const TOLERANCE = 1.5;
const HOLD_MILLIS = 550;
const HOLD_STRAY = 3;
/** A stroke under the pencil is drawn in pieces of this many points, so that each frame draws only its last piece. */
const PIECE = 32;

export function tall(reach: number): number {
  return Math.max(1, Math.ceil((reach + NEW_DRAWING / 2) / NEW_DRAWING)) * NEW_DRAWING;
}

export function redrawn(kept: Ink | undefined, from: Ink, drawn: Ink): Ink {
  const had = new Set(from.strokes.map((stroke) => stroke.id));
  const added = drawn.strokes.filter((stroke) => !had.has(stroke.id));
  // If another device removed this drawing during the gesture, only the new
  // local marks belong on the page. Existing stroke IDs are immutable.
  if (!kept) return { ...drawn, strokes: added };
  const left = new Set(drawn.strokes.map((stroke) => stroke.id));
  return {
    height: Math.max(kept.height, drawn.height),
    ...(kept.paper ? { paper: kept.paper } : {}),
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

function captureEraser(
  down: PointerEvent,
  element: HTMLElement,
  svg: SVGSVGElement,
  ink: Ink,
  point: (event: PointerEvent) => Point,
  done: (ink: Ink | undefined) => void,
): () => void {
  const removed = new Set<number>();
  let paths: Map<number, SVGPathElement> | undefined;
  const erase = (batch: readonly Point[], preview: boolean) => {
    const area = boxOf(batch);
    if (!area) return;
    for (const stroke of ink.strokes) {
      if (removed.has(stroke.id)) continue;
      const bounds = strokeBox(stroke);
      const reach = ERASER_REACH + stroke.width / 2;
      if (!bounds || !meets(bounds, area, reach)) continue;
      const line = unpack(stroke);
      if (!batch.some((at) => touches(line, at.x, at.y, reach))) continue;
      removed.add(stroke.id);
      if (!preview) continue;
      if (!paths) {
        paths = new Map();
        for (const path of svg.querySelectorAll<SVGPathElement>("path[data-stroke]")) {
          paths.set(Number(path.dataset.stroke), path);
        }
      }
      paths.get(stroke.id)?.setAttribute("visibility", "hidden");
    }
  };
  const clear = () => {
    for (const id of removed) paths?.get(id)?.removeAttribute("visibility");
  };
  erase([point(down)], true);
  return trackPointer(
    element,
    down,
    (event) => erase(samples(event, point), true),
    clear,
    (up) => {
      if (up) erase([point(up)], false);
      done(
        up && removed.size
          ? { ...ink, strokes: ink.strokes.filter((stroke) => !removed.has(stroke.id)) }
          : undefined,
      );
    },
  );
}

function segmentPoints(from: Point, to: Point): Point[] {
  const len = Math.hypot(to.x - from.x, to.y - from.y);
  const steps = Math.max(2, Math.min(12, Math.ceil(len / 32)));
  const pts: Point[] = [];
  for (let i = 0; i <= steps; i += 1) {
    const t = i / steps;
    pts.push({ x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t, p: 0 });
  }
  return pts;
}

function polylinePoints(corners: readonly Point[]): Point[] {
  const pts: Point[] = [];
  for (let i = 1; i < corners.length; i += 1) {
    const a = corners[i - 1];
    const b = corners[i];
    if (!a || !b) continue;
    const seg = segmentPoints(a, b);
    if (pts.length) pts.push(...seg.slice(1));
    else pts.push(...seg);
    // Double the corner vertex slightly to keep crisp 90-degree joints through Bézier smoothing.
    if (i < corners.length - 1) pts.push(b);
  }
  return pts;
}

export function shapePoints(kind: ShapeKind, start: Point, end: Point): Point[] {
  const p = 0;
  if (kind === "line") {
    return segmentPoints({ x: start.x, y: start.y, p }, { x: end.x, y: end.y, p });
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
    return polylinePoints([{ x: start.x, y: start.y, p }, tip, left, tip, right]);
  }
  if (kind === "rect") {
    return polylinePoints([
      { x: start.x, y: start.y, p },
      { x: end.x, y: start.y, p },
      { x: end.x, y: end.y, p },
      { x: start.x, y: end.y, p },
      { x: start.x, y: start.y, p },
    ]);
  }
  const cx = (start.x + end.x) / 2;
  const cy = (start.y + end.y) / 2;
  const rx = Math.abs(end.x - start.x) / 2;
  const ry = Math.abs(end.y - start.y) / 2;
  const steps = 36;
  const pts: Point[] = [];
  for (let i = 0; i <= steps; i += 1) {
    const a = (i / steps) * Math.PI * 2;
    pts.push({ x: cx + Math.cos(a) * rx, y: cy + Math.sin(a) * ry, p });
  }
  return pts;
}

export function finished(ink: Ink, points: readonly Point[], nib: Nib, straight: boolean): Ink {
  if (!straight && !nib.tool) {
    const out = new Set(scribbledOut(points, ink.strokes));
    if (out.size) {
      return {
        height: ink.height,
        ...(ink.paper ? { paper: ink.paper } : {}),
        strokes: ink.strokes.filter((stroke) => !out.has(stroke)),
      };
    }
  }
  const stroke = pack(strokeId(), nib, straight ? points : thinned(points, TOLERANCE));
  const reach = strokeBox(stroke)?.bottom ?? 0;
  return {
    height: Math.max(ink.height, tall(reach)),
    ...(ink.paper ? { paper: ink.paper } : {}),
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
  const svg = element.querySelector("svg");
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
    if (tall(reach) <= height) return;
    height = tall(reach);
    svg.setAttribute("viewBox", `0 0 ${WIDE} ${height}`);
  };
  grow(start.y);
  const live = strokePath(pack(0, nib, [start, current]));
  layer(svg, nib.tool).append(live);
  let waiting: (() => void) | undefined;
  const draw = () => {
    waiting = undefined;
    const pts = shapePoints(kind, start, current);
    live.setAttribute("d", outline(pts, nib.width));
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
    if (Math.hypot(current.x - start.x, current.y - start.y) < 4) return done(undefined);
    done(finished({ ...ink, height }, shapePoints(kind, start, current), nib, true));
  });
}

export function capture(
  down: PointerEvent,
  element: HTMLElement,
  ink: Ink,
  nib: Nib | undefined,
  done: (ink: Ink | undefined) => void,
  monoline = false,
): () => void {
  const svg = element.querySelector("svg");
  if (!svg) {
    done(undefined);
    return () => {};
  }
  const view = scaleOf(svg);
  const point = (event: PointerEvent): Point =>
    inDrawing(view, event.clientX, event.clientY, monoline ? 0 : event.pressure);
  if (!nib) return captureEraser(down, element, svg, ink, point, done);
  const points: Point[] = [point(down)];
  let { height } = ink;
  const grow = (reach: number) => {
    if (tall(reach) <= height) return;
    height = tall(reach);
    svg.setAttribute("viewBox", `0 0 ${WIDE} ${height}`);
  };
  grow(points[0]?.y ?? 0);
  const live = strokePath(pack(0, nib, points));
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
      live.setAttribute("d", outline(points, nib.width));
      return;
    }
    const known = points.length;
    // A piece's last point bends with the point after it, so a piece is finished once that point is known.
    while (known - drawn > PIECE + 1) {
      const piece = live.cloneNode() as SVGPathElement;
      piece.setAttribute("d", outline(points, nib.width, drawn, drawn + PIECE + 1));
      live.before(piece);
      pieces.push(piece);
      drawn += PIECE;
    }
    points.push(...ahead);
    live.setAttribute("d", outline(points, nib.width, drawn));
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
      ahead = (event.getPredictedEvents?.() ?? []).filter((e) => validSample(e, event)).map(point);
    }
    if (last) {
      grow(last.y);
      rest(last);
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
    done(finished({ ...ink, height }, points, nib, straight));
  });
}
