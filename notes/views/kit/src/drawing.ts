// Captures one pencil gesture on a drawing: a stroke, or an erasure with the eraser or the pencil's eraser end. A
// line held still at its end straightens, and a scribble over strokes erases them.

import type { Ink, Stroke } from "@notes/contract";
import { soon } from "./dom";
import {
  forget,
  layer,
  lowest,
  type Nib,
  outline,
  type Point,
  pack,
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
/** How long the pencil rests at the end of a line before the line straightens, and how far it may wander meanwhile. */
const HOLD_MILLIS = 550;
const HOLD_STRAY = 3;
/** A browser can take the pointer away without a `pointerup` or a `pointercancel`; then only the capture ends. */
const ENDS = ["pointerup", "pointercancel", "lostpointercapture"] as const;

/** The height for a drawing whose lowest stroke reaches `reach`, leaving room to keep writing below it. */
export function tall(reach: number): number {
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

/** The pencil's eraser end, or its barrel button held down, which erases as the eraser end does. */
export function erases(down: PointerEvent): boolean {
  return down.button === 5 || (down.buttons & 32) !== 0 || (down.buttons & 2) !== 0;
}

/** The strokes that are left when the eraser passes over `at`. */
export function erased(strokes: readonly Stroke[], at: Point): readonly Stroke[] {
  const spot = { left: at.x, top: at.y, right: at.x, bottom: at.y };
  const left = strokes.filter((stroke) => {
    const reach = ERASER_REACH + stroke.width / 2;
    const box = strokeBox(stroke);
    return !(box && meets(box, spot, reach) && touches(unpack(stroke), at.x, at.y, reach));
  });
  return left.length === strokes.length ? strokes : left;
}

/**
 * The drawing once the pencil lifts after drawing `points`: with the new stroke, which it grows to fit, or, when
 * the pen scribbled over strokes, without those strokes. A straightened line keeps its two points as they are.
 */
export function finished(ink: Ink, points: readonly Point[], nib: Nib, straight: boolean): Ink {
  if (!straight && !nib.tool) {
    const out = new Set(scribbledOut(points, ink.strokes));
    if (out.size) {
      return { height: ink.height, strokes: ink.strokes.filter((stroke) => !out.has(stroke)) };
    }
  }
  const stroke = pack(strokeId(), nib, straight ? points : thinned(points, TOLERANCE));
  const strokes = [...ink.strokes, stroke];
  return { height: Math.max(ink.height, tall(lowest({ height: ink.height, strokes }))), strokes };
}

/**
 * Follows the pointer of `down` over the drawing in `element` until it lifts, then calls `done` with the changed
 * ink, or with `undefined` when the gesture was cancelled or changed nothing. Without `nib`, the pointer erases.
 * The returned function abandons the gesture without calling `done`.
 */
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
  const live = nib ? strokePath(pack(0, nib, points)) : undefined;
  if (live && nib) layer(svg, nib.tool).append(live);
  let ahead: Point[] = [];
  let waiting: (() => void) | undefined;
  let straight = false;
  let resting = points[0];
  let hold: ReturnType<typeof setTimeout> | undefined;
  const draw = () => {
    waiting = undefined;
    live?.setAttribute("d", outline(straight ? points : [...points, ...ahead], nib?.width ?? 0));
  };
  const straighten = () => {
    const line = straightened(points);
    if (!line) return;
    straight = true;
    points.splice(0, points.length, ...line);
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
    for (const path of svg.querySelectorAll<SVGPathElement>("path[data-stroke]")) {
      if (!left.some((stroke) => String(stroke.id) === path.dataset.stroke)) path.remove();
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
      // A straightened line follows the pencil with its far end, until the pencil lifts.
      points[1] = { ...last, p: points[1]?.p ?? last.p };
    } else {
      points.push(...seen);
      // Predicted points are drawn but never stored, which keeps the stroke under the pencil tip.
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
