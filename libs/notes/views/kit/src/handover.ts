import { make } from "./dom";
import type { Editor } from "./editor";
import { type Point, WIDE } from "./ink";

export interface InkHost {
  ink(state: string): void;
  drawn(stroke: number): void;
}

interface Parts {
  readonly editor: Editor;
  readonly scroll: HTMLElement;
  readonly said: HTMLElement;
  readonly popovers: readonly HTMLElement[];
}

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
  private readonly probe = make("span", "probe");
  private sent = "";
  private waiting = 0;

  constructor(host: InkHost, parts: Parts) {
    this.host = host;
    this.parts = parts;
    this.probe.dataset.tool = "pen";
    document.body.append(this.probe);
    parts.scroll.addEventListener("scroll", () => this.update(), { passive: true });
    for (const popover of parts.popovers) popover.addEventListener("toggle", () => this.update());
    const resize = new ResizeObserver(() => this.update());
    resize.observe(document.documentElement);
    resize.observe(parts.scroll);
    resize.observe(parts.editor.root);
  }

  resume(): void {
    // Native ink regions are discarded on backgrounding. The hidden
    // page may have been suspended before its animation frame ran.
    this.sent = "";
    this.update();
  }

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

  up(stroke: number, flat: readonly number[], straight: boolean): void {
    const points: Point[] = [];
    for (let at = 0; at + 2 < flat.length; at += 3) {
      points.push({ x: flat[at] ?? 0, y: flat[at + 1] ?? 0, p: flat[at + 2] ?? 0 });
    }
    this.parts.editor.penUp(points, straight);
    this.update();
    requestAnimationFrame(() => requestAnimationFrame(() => this.host.drawn(stroke)));
  }

  cancel(): void {
    this.parts.editor.penCancel();
    this.update();
  }

  private state(): object {
    const { editor, scroll, said, popovers } = this.parts;
    const coveringOverlay =
      document.querySelector(".ctx-menu:not([hidden]), .lightbox") !== null ||
      document.querySelector('.shell[data-narrow="true"][data-sidebar="open"]') !== null;
    if (
      document.documentElement.dataset.shown === undefined ||
      !editor.writable ||
      coveringOverlay ||
      (editor.mode !== "pen" && editor.mode !== "fineliner") ||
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
    if (nib.color) this.probe.dataset.color = nib.color;
    else delete this.probe.dataset.color;
    return {
      areas,
      holes: action ? [rectOf(said.getBoundingClientRect())] : [],
      scale: devicePixelRatio,
      unit: editor.drawingWidth / WIDE,
      width: nib.width,
      color: hex(getComputedStyle(this.probe).color),
    };
  }
}
