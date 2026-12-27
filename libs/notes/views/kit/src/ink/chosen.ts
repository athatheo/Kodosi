import type { Color, Ink, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { colorName, paint, swatches } from "../choices";
import { button, label, make, painter, toolButton, trackPointer } from "../dom";
import type { GlyphName } from "../signs";
import { inkSheet, scaleOf } from "./ink";
import { type Box, boundsOf } from "./shapes";

const SVG = "http://www.w3.org/2000/svg";
const FRAME_ROOM = 10;
/** Between the frame and the keys, in pixels. */
const KEYS_OFF = 6;

interface Hooks {
  moved(dx: number, dy: number): void;
  duplicate(): void;
  paint(color: Color | undefined): void;
  save(strokes: readonly Stroke[]): void;
  remove(): void;
  ask(): void;
}

/** What the lasso holds: its frame, which moves it, and the keys for it. */
export class Chosen {
  private endDrag: (() => void) | undefined;
  private readonly frame = document.createElementNS(SVG, "rect");
  private readonly keys = make("div", "lasso-keys float");
  private readonly paths: SVGPathElement[];
  private readonly svg: SVGSVGElement | null;
  private readonly element: HTMLElement;
  private readonly hooks: Hooks;

  constructor(element: HTMLElement, ink: Ink, ids: ReadonlySet<number>, hooks: Hooks) {
    this.element = element;
    this.hooks = hooks;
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
    this.keys.setAttribute("role", "toolbar");
    this.keys.setAttribute("aria-label", say("Selection"));
    this.keys.addEventListener("click", (event) => event.stopPropagation());
    element.append(this.keys);
    this.offer(selected, bounds);
    this.frame.addEventListener("pointerdown", (event) => this.drag(event));
  }

  private offer(selected: readonly Stroke[], bounds: Box): void {
    const { hooks } = this;
    const act = (sign: GlyphName, words: string, run: () => void) => {
      const key = toolButton("tool", sign, words);
      key.addEventListener("click", run);
      return key;
    };
    const tip = selected.every(({ tool }) => tool === "marker") ? "marker" : "pen";
    const colors = new Set(selected.map(({ color }) => color));
    const [color] = colors;
    const alike = colors.size === 1;
    const drop = make("span", "drop");
    if (alike) paint(drop, tip, color);
    const recolor = button("tool");
    recolor.append(drop);
    label(recolor, alike ? `${say("Color")} · ${colorName(color)}` : say("Color"));
    recolor.addEventListener("click", () => {
      this.keys.replaceChildren(swatches(tip, (one) => alike && one === color, hooks.paint));
      this.place(bounds);
    });
    const ask = button("ask-key", say("Ask"));
    label(ask, say("Ask about this part"));
    ask.addEventListener("click", hooks.ask);
    this.keys.replaceChildren(
      act("copy", say("Duplicate"), hooks.duplicate),
      recolor,
      act("save", say("Save ink as PNG"), () => hooks.save(selected)),
      act("trash", say("Remove"), hooks.remove),
      ask,
    );
    this.place(bounds);
  }

  /** The keys float over the selection, or below it where the page has no room above. */
  private place({ left, top, right, bottom }: Box): void {
    const { element, keys } = this;
    const { scale, box } = scaleOf(this.svg!);
    const view = element.closest(".scroll")?.getBoundingClientRect() ?? box;
    const first = Math.max(0, view.top - box.top);
    const last = Math.min(element.clientHeight, view.bottom - box.top) - keys.offsetHeight;
    const above = (top - FRAME_ROOM) / scale - keys.offsetHeight - KEYS_OFF;
    const at = above >= first ? above : (bottom + FRAME_ROOM) / scale + KEYS_OFF;
    const start = ((left + right) / scale - keys.offsetWidth) / 2;
    keys.style.left = `${Math.max(0, Math.min(start, box.width - keys.offsetWidth))}px`;
    keys.style.top = `${Math.max(first, Math.min(at, last))}px`;
  }

  holds(target: EventTarget | null): boolean {
    return target === this.frame || this.controls(target);
  }

  controls(target: EventTarget | null): boolean {
    return target instanceof Node && this.keys.contains(target);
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
    this.keys.remove();
  }

  private drag(down: PointerEvent): void {
    if (!this.svg) return;
    down.preventDefault();
    down.stopPropagation();
    if (this.endDrag) return;
    const { scale } = scaleOf(this.svg);
    const [x, y] = [down.clientX, down.clientY];
    let [dx, dy] = [0, 0];
    const frame = painter(() => {
      const shift = `translate(${Math.round(dx)} ${Math.round(dy)})`;
      for (const path of this.paths) path.setAttribute("transform", shift);
      this.frame.setAttribute("transform", shift);
    });
    const move = (event: PointerEvent) => {
      [dx, dy] = [(event.clientX - x) * scale, (event.clientY - y) * scale];
      this.keys.hidden = true;
      frame.ask();
    };
    const clear = () => {
      frame.stop();
      this.endDrag = undefined;
      for (const path of this.paths) path.removeAttribute("transform");
      this.frame.removeAttribute("transform");
      this.keys.hidden = false;
    };
    this.endDrag = trackPointer(this.frame, down, move, clear, (up) => {
      if (!up) return;
      dx = (up.clientX - x) * scale;
      dy = (up.clientY - y) * scale;
      if (Math.abs(dx) >= 1 || Math.abs(dy) >= 1) this.hooks.moved(dx, dy);
    });
  }
}
