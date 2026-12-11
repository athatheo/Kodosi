import type { Ink, Stroke } from "@notes/contract";
import { ENDS, soon } from "./dom";
import {
  forget,
  inDrawing,
  layer,
  lowest,
  type Nib,
  outline,
  type Point,
  pack,
  scaleOf,
  strokeId,
  strokePath,
  thinned,
  touches,
  unpack,
  WIDE,
} from "./ink";
import type { ShapeKind } from "./pens";
import { meets, scribbledOut, straightened, strokeBox } from "./shapes";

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
  if (!kept) return drawn;
  const had = new Set(from.strokes.map((stroke) => stroke.id));
  const left = new Set(drawn.strokes.map((stroke) => stroke.id));
  return {
    height: Math.max(kept.height, drawn.height),
    ...((drawn.paper ?? kept.paper) ? { paper: drawn.paper ?? kept.paper } : {}),
    strokes: [
      ...kept.strokes.filter((stroke) => !had.has(stroke.id) || left.has(stroke.id)),
      ...drawn.strokes.filter((stroke) => !had.has(stroke.id)),
    ],
  };
}

export function erases(down: PointerEvent): boolean {
  return down.button === 5 || (down.buttons & 32) !== 0 || (down.buttons & 2) !== 0;
}

export function erased(strokes: readonly Stroke[], at: Point): readonly Stroke[] {
  const spot = { left: at.x, top: at.y, right: at.x, bottom: at.y };
  const left = strokes.filter((stroke) => {
    const reach = ERASER_REACH + stroke.width / 2;
    const box = strokeBox(stroke);
    return !(box && meets(box, spot, reach) && touches(unpack(stroke), at.x, at.y, reach));
  });
  return left.length === strokes.length ? strokes : left;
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
  const reach = lowest({ height: ink.height, strokes: [stroke] });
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
    if (event.pointerId !== down.pointerId) return;
    current = point(event);
    grow(current.y);
    waiting ??= soon(draw);
  };
  const stop = () => {
    window.removeEventListener("pointermove", move);
    for (const last of ENDS) window.removeEventListener(last, end);
    waiting?.();
    live.remove();
  };
  const end = (event: PointerEvent) => {
    if (event.pointerId !== down.pointerId) return;
    stop();
    if (event.type !== "pointerup") {
      done(undefined);
      return;
    }
    current = point(event);
    const pts = shapePoints(kind, start, current);
    if (Math.hypot(current.x - start.x, current.y - start.y) < 4) {
      done(undefined);
      return;
    }
    done(finished({ ...ink, height }, pts, nib, true));
  };
  try {
    element.setPointerCapture(down.pointerId);
  } catch {}
  window.addEventListener("pointermove", move);
  for (const last of ENDS) window.addEventListener(last, end);
  return () => {
    stop();
    try {
      if (element.hasPointerCapture(down.pointerId)) element.releasePointerCapture(down.pointerId);
    } catch {}
  };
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
  const points: Point[] = [point(down)];
  let { height, strokes } = ink;
  const grow = (reach: number) => {
    if (tall(reach) <= height) return;
    height = tall(reach);
    svg.setAttribute("viewBox", `0 0 ${WIDE} ${height}`);
  };
  grow(points[0]?.y ?? 0);
  const live = nib ? strokePath(pack(0, nib, points)) : undefined;
  if (live && nib) layer(svg, nib.tool).append(live);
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
    if (!live || !nib) return;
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
    if (
      straight ||
      !nib ||
      (resting && Math.hypot(at.x - resting.x, at.y - resting.y) <= HOLD_STRAY)
    )
      return;
    resting = at;
    clearTimeout(hold);
    hold = setTimeout(straighten, HOLD_MILLIS);
  };
  const erase = (at: Point) => {
    const left = erased(strokes, at);
    if (left === strokes) return;
    forget(svg);
    strokes = [...left];
    const kept = new Set(left.map((stroke) => String(stroke.id)));
    for (const path of svg.querySelectorAll<SVGPathElement>("path[data-stroke]")) {
      if (!kept.has(path.dataset.stroke ?? "")) path.remove();
    }
  };
  const validEvent = (e: PointerEvent): boolean =>
    Number.isFinite(e.clientX) &&
    Number.isFinite(e.clientY) &&
    !(e.clientX === 0 && e.clientY === 0 && (eventRef.clientX !== 0 || eventRef.clientY !== 0));
  let eventRef = down;
  const move = (event: PointerEvent) => {
    if (event.pointerId !== down.pointerId) return;
    eventRef = event;
    const raw = event.getCoalescedEvents?.() ?? [];
    const fresh = raw.filter(validEvent).map(point);
    const seen = fresh.length ? fresh : [point(event)];
    if (!nib) {
      seen.forEach(erase);
      return;
    }
    const last = seen.at(-1);
    if (straight && last) {
      points[1] = { ...last, p: points[1]?.p ?? last.p };
    } else {
      points.push(...seen);
      const predicted = (event.getPredictedEvents?.() ?? []).filter(validEvent).map(point);
      ahead = predicted;
    }
    if (last) {
      grow(last.y);
      rest(last);
    }
    waiting ??= soon(draw);
  };
  const stop = () => {
    window.removeEventListener("pointermove", move);
    for (const last of ENDS) window.removeEventListener(last, end);
    waiting?.();
    clearTimeout(hold);
    live?.remove();
    for (const piece of pieces) piece.remove();
  };
  const end = (event: PointerEvent) => {
    if (event.pointerId !== down.pointerId) return;
    stop();
    if (!nib) {
      erase(point(event));
      done(
        strokes === ink.strokes
          ? undefined
          : { height, ...(ink.paper ? { paper: ink.paper } : {}), strokes },
      );
    } else {
      done(
        event.type === "pointerup"
          ? finished(
              { height, ...(ink.paper ? { paper: ink.paper } : {}), strokes },
              points,
              nib,
              straight,
            )
          : undefined,
      );
    }
  };
  try {
    element.setPointerCapture(down.pointerId);
  } catch {}
  window.addEventListener("pointermove", move);
  for (const last of ENDS) window.addEventListener(last, end);
  return () => {
    stop();
    try {
      if (element.hasPointerCapture(down.pointerId)) element.releasePointerCapture(down.pointerId);
    } catch {}
  };
}
