import type { Ink } from "@notes/contract";
import { say } from "@notes/words";
import { iconButton, soon, trackPointer } from "./dom";
import { inDrawing, type Point, scaleOf } from "./ink";
import { boundsOf, lassoed } from "./shapes";

const SVG = "http://www.w3.org/2000/svg";
const FRAME_ROOM = 10;

interface Hooks {
  moved(dx: number, dy: number): void;
  removed(): void;
}

export function loop(
  down: PointerEvent,
  element: HTMLElement,
  ink: Ink,
  done: (chosen: number[]) => void,
): () => void {
  const svg = element.querySelector("svg");
  if (!svg) {
    done([]);
    return () => {};
  }
  const view = scaleOf(svg);
  const point = (event: PointerEvent): Point => inDrawing(view, event.clientX, event.clientY, 0);
  const points: Point[] = [point(down)];
  const line = document.createElementNS(SVG, "g");
  line.classList.add("loop");
  svg.append(line);
  let waiting: (() => void) | undefined;
  let drawn = 0;
  const draw = () => {
    waiting = undefined;
    const piece = points.slice(Math.max(0, drawn - 1));
    drawn = points.length;
    if (piece.length < 2) return;
    const part = document.createElementNS(SVG, "polyline");
    part.setAttribute(
      "points",
      piece.map((at) => `${Math.round(at.x)},${Math.round(at.y)}`).join(" "),
    );
    line.append(part);
  };
  const move = (event: PointerEvent) => {
    const fresh = (event.getCoalescedEvents?.() ?? []).map(point);
    points.push(...(fresh.length ? fresh : [point(event)]));
    waiting ??= soon(draw);
  };
  const clear = () => {
    waiting?.();
    line.remove();
  };
  return trackPointer(element, down, move, clear, (up) => {
    if (!up) return done([]);
    points.push(point(up));
    done(lassoed(ink.strokes, points).map((stroke) => stroke.id));
  });
}

export class Chosen {
  private endDrag: (() => void) | undefined;
  private readonly frame = document.createElementNS(SVG, "rect");
  private readonly remove = iconButton("unchoose", "trash", say("Remove"));
  private readonly paths: SVGPathElement[];
  private readonly svg: SVGSVGElement | null;
  private readonly element: HTMLElement;

  constructor(element: HTMLElement, ink: Ink, ids: ReadonlySet<number>, hooks: Hooks) {
    this.element = element;
    this.svg = element.querySelector("svg");
    this.paths = [...element.querySelectorAll<SVGPathElement>("path[data-stroke]")].filter((path) =>
      ids.has(Number(path.dataset.stroke)),
    );
    const bounds = boundsOf(ink.strokes.filter((stroke) => ids.has(stroke.id)));
    if (!this.svg || !bounds || !this.paths.length) return;
    element.classList.add("choosing");
    for (const path of this.paths) path.classList.add("chosen");
    this.frame.classList.add("frame");
    this.frame.setAttribute("x", String(Math.round(bounds.left - FRAME_ROOM)));
    this.frame.setAttribute("y", String(Math.round(bounds.top - FRAME_ROOM)));
    this.frame.setAttribute(
      "width",
      String(Math.round(bounds.right - bounds.left + 2 * FRAME_ROOM)),
    );
    this.frame.setAttribute(
      "height",
      String(Math.round(bounds.bottom - bounds.top + 2 * FRAME_ROOM)),
    );
    this.svg.append(this.frame);
    const { scale } = scaleOf(this.svg);
    this.remove.style.left = `${(bounds.right + FRAME_ROOM) / scale}px`;
    this.remove.style.top = `${(bounds.top - FRAME_ROOM) / scale}px`;
    this.remove.addEventListener("click", () => hooks.removed());
    element.append(this.remove);
    this.frame.addEventListener("pointerdown", (event) => this.drag(event, hooks));
  }

  holds(target: EventTarget | null): boolean {
    return target === this.frame || this.removes(target);
  }

  removes(target: EventTarget | null): boolean {
    return target instanceof Node && this.remove.contains(target);
  }

  clear(): void {
    this.endDrag?.();
    this.element.classList.remove("choosing");
    for (const path of this.paths) {
      path.classList.remove("chosen");
      path.removeAttribute("transform");
    }
    this.frame.remove();
    this.remove.remove();
  }

  private drag(down: PointerEvent, hooks: Hooks): void {
    if (!this.svg) return;
    down.preventDefault();
    down.stopPropagation();
    if (this.endDrag) return;
    const { scale } = scaleOf(this.svg);
    const [x, y] = [down.clientX, down.clientY];
    let [dx, dy] = [0, 0];
    let waiting: (() => void) | undefined;
    const place = () => {
      waiting = undefined;
      const shift = `translate(${Math.round(dx)} ${Math.round(dy)})`;
      for (const path of this.paths) path.setAttribute("transform", shift);
      this.frame.setAttribute("transform", shift);
    };
    const move = (event: PointerEvent) => {
      [dx, dy] = [(event.clientX - x) * scale, (event.clientY - y) * scale];
      this.remove.hidden = true;
      waiting ??= soon(place);
    };
    const clear = () => {
      waiting?.();
      this.endDrag = undefined;
      for (const path of this.paths) path.removeAttribute("transform");
      this.frame.removeAttribute("transform");
      this.remove.hidden = false;
    };
    this.endDrag = trackPointer(this.frame, down, move, clear, (up) => {
      if (!up) return;
      dx = (up.clientX - x) * scale;
      dy = (up.clientY - y) * scale;
      if (Math.abs(dx) >= 1 || Math.abs(dy) >= 1) hooks.moved(dx, dy);
    });
  }
}
