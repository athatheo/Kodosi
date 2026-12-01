// Hands the pencil to a host that draws strokes itself, with less delay than a web view can. The page tells the host
// where the pencil draws and with what, the host draws each stroke while the pencil moves, and the page takes the
// finished stroke back and tells the host once it shows it, so the host can stop drawing it.

import { make } from "./dom";
import type { Editor } from "./editor";
import { type Point, WIDE } from "./ink";

export interface InkHost {
  /** Where the host draws and with what, as JSON, each time that changes. */
  ink(state: string): void;
  /** The page shows the host's stroke `stroke` now. */
  drawn(stroke: number): void;
}

interface Parts {
  readonly editor: Editor;
  readonly scroll: HTMLElement;
  /** The status message, whose action the pencil can press. */
  readonly said: HTMLElement;
  /** Popovers, such as the toolbox's colors and widths, which take the pencil while one is open. */
  readonly popovers: readonly HTMLElement[];
}

/** `[left, top, width, height]` in CSS pixels of the viewport. */
type Rect = readonly [number, number, number, number];

function rectOf(box: DOMRect): Rect {
  const round = (value: number) => Math.round(value * 10) / 10;
  return [round(box.left), round(box.top), round(box.width), round(box.height)];
}

function within(box: DOMRect, view: DOMRect): DOMRect | undefined {
  const left = Math.max(box.left, view.left);
  const top = Math.max(box.top, view.top);
  const right = Math.min(box.right, view.right);
  const bottom = Math.min(box.bottom, view.bottom);
  return right > left && bottom > top
    ? new DOMRect(left, top, right - left, bottom - top)
    : undefined;
}

function hex(color: string): string {
  const [red = 0, green = 0, blue = 0] = (color.match(/[\d.]+/g) ?? []).map(Number);
  return `#${[red, green, blue].map((value) => Math.round(value).toString(16).padStart(2, "0")).join("")}`;
}

export class Handover {
  private readonly host: InkHost;
  private readonly parts: Parts;
  /** An element in the nib's color, from which the page reads that color as the screen shows it. */
  private readonly probe = make("span", "probe");
  private sent = "";
  private waiting = 0;

  constructor(host: InkHost, parts: Parts) {
    this.host = host;
    this.parts = parts;
    document.body.append(this.probe);
    parts.scroll.addEventListener("scroll", () => this.update(), { passive: true });
    for (const popover of parts.popovers) popover.addEventListener("toggle", () => this.update());
    new ResizeObserver(() => this.update()).observe(document.documentElement);
  }

  /** Tells the host again where the pencil draws, once the page has settled for the next frame. */
  update(): void {
    this.waiting ||= requestAnimationFrame(() => {
      this.waiting = 0;
      const state = JSON.stringify(this.state());
      if (state === this.sent) return;
      this.sent = state;
      this.host.ink(state);
    });
  }

  down(x: number, y: number): void {
    this.parts.editor.penDown(x, y);
    this.update();
  }

  /** The host's stroke `stroke` ended with `flat` points: `x`, `y` and pressure after another. */
  up(stroke: number, flat: readonly number[], straight: boolean): void {
    const points: Point[] = [];
    for (let at = 0; at + 2 < flat.length; at += 3) {
      points.push({ x: flat[at] ?? 0, y: flat[at + 1] ?? 0, p: flat[at + 2] ?? 0 });
    }
    this.parts.editor.penUp(points, straight);
    this.update();
    // The second frame comes once the first one, which shows the stroke, has gone to the screen.
    requestAnimationFrame(() => requestAnimationFrame(() => this.host.drawn(stroke)));
  }

  cancel(): void {
    this.parts.editor.penCancel();
    this.update();
  }

  private state(): object {
    const { editor, scroll, said, popovers } = this.parts;
    const drawing = editor.mode === "pen" || editor.mode === "marker";
    if (
      document.documentElement.dataset.shown === undefined ||
      !editor.writable ||
      !drawing ||
      popovers.some((popover) => popover.matches(":popover-open"))
    ) {
      return { areas: [] };
    }
    const view = scroll.getBoundingClientRect();
    const surfaces = [
      ...editor.root.querySelectorAll<HTMLElement>(":scope > .ln[data-kind='ink']"),
      editor.rest,
    ];
    const areas = surfaces.flatMap((surface) => {
      const seen = within(surface.getBoundingClientRect(), view);
      return seen ? [rectOf(seen)] : [];
    });
    const action = said.querySelector(".act");
    const { nib } = editor;
    this.probe.dataset.tool = nib.tool ?? "pen";
    if (nib.color) this.probe.dataset.color = nib.color;
    else delete this.probe.dataset.color;
    const marks = Number.parseFloat(
      getComputedStyle(document.documentElement).getPropertyValue("--marks"),
    );
    return {
      areas,
      holes: action ? [rectOf(said.getBoundingClientRect())] : [],
      scale: devicePixelRatio,
      unit: editor.drawingWidth / WIDE,
      width: nib.width,
      color: hex(getComputedStyle(this.probe).color),
      alpha: nib.tool === "marker" && Number.isFinite(marks) ? marks : 1,
    };
  }
}
