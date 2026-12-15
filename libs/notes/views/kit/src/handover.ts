import { make } from "./dom";
import type { Editor } from "./editor";
import { WIDE } from "./ink";

export interface InkHost {
  readonly penFirst: boolean;
  update(state: string): void;
}

interface Parts {
  readonly editor: Editor;
  readonly scroll: HTMLElement;
  readonly said: HTMLElement;
  covered(): boolean;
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

function argb(style: CSSStyleDeclaration): number {
  const [red = 0, green = 0, blue = 0] = (style.color.match(/[\d.]+/g) ?? []).map(Number);
  const alpha = Math.round(Number(style.opacity) * 255);
  return (alpha << 24) | (red << 16) | (green << 8) | blue;
}

export class Handover {
  private readonly host: InkHost;
  private readonly parts: Parts;
  private readonly probe = make("span", "probe");
  private sent = "";
  private waiting = false;

  constructor(host: InkHost, parts: Parts) {
    this.host = host;
    this.parts = parts;
    document.body.append(this.probe);
    parts.scroll.addEventListener("scroll", () => this.update(), { passive: true });
    const resize = new ResizeObserver(() => this.update());
    resize.observe(document.documentElement);
    resize.observe(parts.scroll);
    resize.observe(parts.editor.root);
    resize.observe(parts.editor.writing.layer);
  }

  resume(): void {
    // Native ink regions are discarded on backgrounding.
    this.sent = "";
    this.update();
  }

  update(): void {
    if (this.waiting) return;
    this.waiting = true;
    queueMicrotask(() => {
      this.waiting = false;
      this.publish();
    });
  }

  private publish(): void {
    const state = JSON.stringify(this.state());
    if (state === this.sent) return;
    this.sent = state;
    this.host.update(state);
  }

  down(x: number, y: number): void {
    this.parts.editor.penDown(x, y);
  }

  up(flat: readonly number[], straight: boolean, erasing: boolean): true | Rect | undefined {
    const result = this.parts.editor.penUp(flat, straight, erasing);
    return result === true || !result ? result : rectOf(result);
  }

  private state(): object {
    const { editor, scroll, said } = this.parts;
    if (
      document.documentElement.dataset.shown === undefined ||
      !editor.writable ||
      editor.input === "keyboard" ||
      this.parts.covered() ||
      editor.root.closest("[inert]")
    ) {
      return { areas: [] };
    }
    const view = scroll.getBoundingClientRect();
    const page = editor.writing.layer.getBoundingClientRect();
    const area = within(page, view);
    if (!area) return { areas: [] };
    const action = said.querySelector(".act");
    const holes = action ? [rectOf(said.getBoundingClientRect())] : [];
    for (const control of editor.root.querySelectorAll(
      ".file-card, .file-img-bar, .code-block, .table-wrap, .hr-block",
    )) {
      const seen = within(control.getBoundingClientRect(), area);
      if (seen) holes.push(rectOf(seen));
    }
    const { nib } = editor;
    this.probe.dataset.tool = nib.tool ?? "pen";
    if (nib.color) this.probe.dataset.color = nib.color;
    else delete this.probe.dataset.color;
    return {
      areas: [rectOf(area)],
      holes,
      scale: devicePixelRatio,
      unit: page.width / WIDE,
      width: editor.mode === "eraser" ? 2 * editor.eraserRadius : nib.width,
      tool: editor.mode === "shape" ? editor.shapeKind : editor.mode,
      color: editor.mode === "eraser" ? 0xff000000 : argb(getComputedStyle(this.probe)),
    };
  }
}
