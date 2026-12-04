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

export function finished(ink: Ink, points: readonly Point[], nib: Nib, straight: boolean): Ink {
  if (!straight && !nib.tool) {
    const out = new Set(scribbledOut(points, ink.strokes));
    if (out.size) {
      return { height: ink.height, strokes: ink.strokes.filter((stroke) => !out.has(stroke)) };
    }
  }
  const stroke = pack(strokeId(), nib, straight ? points : thinned(points, TOLERANCE));
  const reach = lowest({ height: ink.height, strokes: [stroke] });
  return { height: Math.max(ink.height, tall(reach)), strokes: [...ink.strokes, stroke] };
}

export function capture(
  down: PointerEvent,
  element: HTMLElement,
  ink: Ink,
  nib: Nib | undefined,
  done: (ink: Ink | undefined) => void,
): () => void {
  const svg = element.querySelector("svg");
  if (!svg) {
    done(undefined);
    return () => {};
  }
  const view = scaleOf(svg);
  const point = (event: PointerEvent): Point =>
    inDrawing(view, event.clientX, event.clientY, event.pressure);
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
  const move = (event: PointerEvent) => {
    if (event.pointerId !== down.pointerId) return;
    const fresh = (event.getCoalescedEvents?.() ?? []).map(point);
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
      ahead = (event.getPredictedEvents?.() ?? []).map(point);
    }
    if (last) rest(last);
    waiting ??= soon(draw);
  };
  const stop = () => {
    element.removeEventListener("pointermove", move);
    for (const last of ENDS) element.removeEventListener(last, end);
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
      done(strokes === ink.strokes ? undefined : { height, strokes });
    } else {
      done(
        event.type === "pointerup"
          ? finished({ height, strokes }, points, nib, straight)
          : undefined,
      );
    }
  };
  element.setPointerCapture(down.pointerId);
  element.addEventListener("pointermove", move);
  for (const last of ENDS) element.addEventListener(last, end);
  return () => {
    stop();
    if (element.hasPointerCapture(down.pointerId)) element.releasePointerCapture(down.pointerId);
  };
}
