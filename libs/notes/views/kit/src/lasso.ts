import type { Ink, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { iconButton, make, soon, trackPointer } from "./dom";
import { inDrawing, inkSheet, type Point, scaleOf } from "./ink";
import { boundsOf, lassoed } from "./shapes";

const SVG = "http://www.w3.org/2000/svg";
const FRAME_ROOM = 10;

interface Hooks {
  moved(dx: number, dy: number): void;
  duplicate(): void;
  save(strokes: readonly Stroke[]): void;
  removed(): void;
}

export function loop(
  down: PointerEvent,
  element: HTMLElement,
  ink: Ink,
  done: (chosen: number[]) => void,
): () => void {
  const svg = inkSheet(element);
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
  private readonly actions = make("div", "lasso-actions");
  private readonly paths: SVGPathElement[];
  private readonly svg: SVGSVGElement | null;
  private readonly element: HTMLElement;

  constructor(element: HTMLElement, ink: Ink, ids: ReadonlySet<number>, hooks: Hooks) {
    this.element = element;
    this.svg = inkSheet(element);
    this.paths = [
      ...(this.svg?.querySelectorAll<SVGPathElement>("path[data-stroke]") ?? []),
    ].filter((path) => ids.has(Number(path.dataset.stroke)));
    const selected = ink.strokes.filter((stroke) => ids.has(stroke.id));
    const bounds = boundsOf(selected);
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
    this.actions.setAttribute("role", "toolbar");
    this.actions.setAttribute("aria-label", say("Selection"));
    this.actions.addEventListener("click", (event) => event.stopPropagation());
    const duplicate = iconButton("tool", "copy", say("Duplicate"));
    duplicate.addEventListener("click", hooks.duplicate);
    const save = iconButton("tool", "save", say("Save ink as PNG"));
    save.addEventListener("click", () => hooks.save(selected));
    this.actions.append(duplicate, save);
    const remove = iconButton("tool danger", "trash", say("Remove"));
    remove.addEventListener("click", hooks.removed);
    this.actions.append(remove);
    element.append(this.actions);
    const { scale, box } = scaleOf(this.svg);
    const view = element.closest(".scroll")?.getBoundingClientRect();
    const top = Math.max(0, (view?.top ?? box.top) - box.top);
    const bottom = Math.min(element.clientHeight, (view?.bottom ?? box.bottom) - box.top);
    const middle = (bounds.left + bounds.right) / (2 * scale);
    const above = (bounds.top - FRAME_ROOM) / scale - this.actions.offsetHeight;
    const below = (bounds.bottom + FRAME_ROOM) / scale;
    this.actions.style.left = `${Math.max(0, Math.min(middle - this.actions.offsetWidth / 2, box.width - this.actions.offsetWidth))}px`;
    this.actions.style.top = `${Math.max(top, Math.min(above >= top ? above : below, bottom - this.actions.offsetHeight))}px`;
    this.frame.addEventListener("pointerdown", (event) => this.drag(event, hooks));
  }

  holds(target: EventTarget | null): boolean {
    return target === this.frame || this.controls(target);
  }

  controls(target: EventTarget | null): boolean {
    return target instanceof Node && this.actions.contains(target);
  }

  cancelDrag(): void {
    this.endDrag?.();
  }

  clear(): void {
    this.cancelDrag();
    this.element.classList.remove("choosing");
    for (const path of this.paths) {
      path.classList.remove("chosen");
      path.removeAttribute("transform");
    }
    this.frame.remove();
    this.actions.remove();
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
      this.actions.hidden = true;
      waiting ??= soon(place);
    };
    const clear = () => {
      waiting?.();
      this.endDrag = undefined;
      for (const path of this.paths) path.removeAttribute("transform");
      this.frame.removeAttribute("transform");
      this.actions.hidden = false;
    };
    this.endDrag = trackPointer(this.frame, down, move, clear, (up) => {
      if (!up) return;
      dx = (up.clientX - x) * scale;
      dy = (up.clientY - y) * scale;
      if (Math.abs(dx) >= 1 || Math.abs(dy) >= 1) hooks.moved(dx, dy);
    });
  }
}
