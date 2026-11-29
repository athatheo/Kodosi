// Captures one pencil gesture on a drawing: a new stroke, or an erasure with the pencil's eraser end.

import type { Ink } from "@notes/contract";
import {
  lowest,
  outline,
  type Point,
  pack,
  strokePath,
  thinned,
  touches,
  unpack,
  WIDE,
} from "./ink";

export const NEW_DRAWING = 240;
const PEN_WIDTH = 5;
const ERASER_REACH = 14;
const TOLERANCE = 1.5;
/** A browser can take the pointer away without a `pointerup` or a `pointercancel`; then only the capture ends. */
const ENDS = ["pointerup", "pointercancel", "lostpointercapture"] as const;

/** The height for a drawing whose lowest stroke reaches `reach`, leaving room to keep writing below it. */
function tall(reach: number): number {
  return Math.max(1, Math.ceil((reach + NEW_DRAWING / 2) / NEW_DRAWING)) * NEW_DRAWING;
}

/**
 * A gesture that turned the drawing `from` into `drawn`, repeated on `kept`, which another device made of the same
 * drawing in the meantime. Without `kept`, the other device removed the drawing and the gesture brings it back.
 */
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
  return down.button === 5 || (down.buttons & 32) !== 0;
}

/**
 * Follows the pointer of `down` over the drawing in `element` until it lifts, then calls `done` with the changed
 * ink, or with `undefined` when the gesture was cancelled or changed nothing. The returned function abandons the
 * gesture without calling `done`.
 */
export function capture(
  down: PointerEvent,
  element: HTMLElement,
  ink: Ink,
  done: (ink: Ink | undefined) => void,
): () => void {
  const svg = element.querySelector("svg");
  if (!svg) {
    done(undefined);
    return () => {};
  }
  const erasing = erases(down);
  const box = svg.getBoundingClientRect();
  const scale = WIDE / box.width;
  const point = (event: PointerEvent): Point => ({
    x: (event.clientX - box.left) * scale,
    y: (event.clientY - box.top) * scale,
    p: event.pressure,
  });
  const points: Point[] = [point(down)];
  let { height, strokes } = ink;
  const grow = (reach: number) => {
    if (tall(reach) <= height) return;
    height = tall(reach);
    svg.setAttribute("viewBox", `0 0 ${WIDE} ${height}`);
  };
  grow(points[0]?.y ?? 0);
  const live = strokePath(pack(0, PEN_WIDTH, points));
  if (!erasing) svg.append(live);
  let ahead: Point[] = [];
  let waiting = 0;
  const draw = () => {
    waiting = 0;
    live.setAttribute("d", outline([...points, ...ahead], PEN_WIDTH));
  };
  const erase = (at: Point) => {
    const left = strokes.filter((stroke) => !touches(unpack(stroke), at.x, at.y, ERASER_REACH));
    if (left.length === strokes.length) return;
    strokes = left;
    for (const path of svg.querySelectorAll<SVGPathElement>("path[data-stroke]")) {
      if (!left.some((stroke) => String(stroke.id) === path.dataset.stroke)) path.remove();
    }
  };
  const move = (event: PointerEvent) => {
    if (event.pointerId !== down.pointerId) return;
    const fresh = (event.getCoalescedEvents?.() ?? []).map(point);
    const seen = fresh.length ? fresh : [point(event)];
    if (erasing) {
      seen.forEach(erase);
      return;
    }
    points.push(...seen);
    // Predicted points are drawn but never stored, which keeps the stroke under the pencil tip.
    ahead = (event.getPredictedEvents?.() ?? []).map(point);
    waiting ||= requestAnimationFrame(draw);
  };
  const stop = () => {
    element.removeEventListener("pointermove", move);
    for (const last of ENDS) element.removeEventListener(last, end);
    cancelAnimationFrame(waiting);
    live.remove();
  };
  const end = (event: PointerEvent) => {
    if (event.pointerId !== down.pointerId) return;
    stop();
    if (erasing) {
      erase(point(event));
    } else if (event.type === "pointerup") {
      const id = crypto.getRandomValues(new Uint32Array(1))[0] ?? 0;
      strokes = [...strokes, pack(id, PEN_WIDTH, thinned(points, TOLERANCE))];
      grow(lowest({ height, strokes }));
    }
    done(strokes === ink.strokes ? undefined : { height, strokes });
  };
  element.setPointerCapture(down.pointerId);
  element.addEventListener("pointermove", move);
  for (const last of ENDS) element.addEventListener(last, end);
  return () => {
    stop();
    if (element.hasPointerCapture(down.pointerId)) element.releasePointerCapture(down.pointerId);
  };
}
