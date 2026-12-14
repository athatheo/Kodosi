import { type Box, carried } from "./carry";
import { MOVES, spring, still } from "./motion";

export interface Cursor {
  works(on: boolean): void;
  box(): Box | null;
  destroy(): void;
}

const TYPED = ".row-input, .handle-input, .code-input";
const IDLE_MS = 600;
const SIDES = ["x", "y", "w", "h"] as const;

interface Metrics {
  type: string;
  font: string;
  spacing: string;
  left: number;
  right: number;
  top: number;
  height: number;
  cell: number;
  dot: number;
}

let ruler: CanvasRenderingContext2D | null | undefined;

function widthOf(text: string, font: string, spacing: string): number {
  ruler ??= document.createElement("canvas").getContext("2d");
  if (!ruler) return 0;
  ruler.font = font;
  if ("letterSpacing" in ruler) ruler.letterSpacing = spacing === "normal" ? "0px" : spacing;
  return ruler.measureText(text).width;
}

function dotWidth(font: string, spacing: string): number {
  const probe = document.createElement("input");
  probe.type = "password";
  probe.tabIndex = -1;
  probe.autocomplete = "off";
  probe.setAttribute("aria-hidden", "true");
  probe.value = "0000000000";
  probe.style.cssText = `position:absolute;visibility:hidden;width:1px;padding:0;border:0;font:${font};letter-spacing:${spacing}`;
  document.body.appendChild(probe);
  const wide = probe.scrollWidth;
  probe.remove();
  return wide > 10 ? wide / 10 : widthOf("•", font, spacing);
}

function measure(field: HTMLInputElement): Metrics {
  const style = getComputedStyle(field);
  const size = Number.parseFloat(style.fontSize) || 15;
  const font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  const spacing = style.letterSpacing;
  const px = (value: string) => Number.parseFloat(value) || 0;
  const above = px(style.borderTopWidth) + px(style.paddingTop);
  const below = px(style.borderBottomWidth) + px(style.paddingBottom);
  const height = Math.round(size * 1.3);
  return {
    type: field.type,
    font,
    spacing,
    left: px(style.borderLeftWidth) + px(style.paddingLeft),
    right: px(style.borderRightWidth) + px(style.paddingRight),
    top: above + (field.offsetHeight - above - below - height) / 2,
    height,
    cell: widthOf("0", font, spacing) || size * 0.6,
    dot: field.type === "password" ? dotWidth(font, spacing) : 0,
  };
}

export function liveCursor(): Cursor | null {
  let node = document.getElementById("cursor");
  if (!matchMedia("(pointer: fine)").matches) {
    node?.remove();
    return null;
  }
  const root = document.documentElement;
  const reduced = still();
  const { stiffness, damping, mass = 1 } = spring;

  const from = carried();
  let start: Box | null =
    node && from?.cw ? { x: from.cx, y: from.cy, w: from.cw, h: from.ch } : null;
  if (node?.dataset.x) {
    start = node.hasAttribute("data-hidden")
      ? null
      : {
          x: Number(node.dataset.x),
          y: Number(node.dataset.y),
          w: Number(node.dataset.w),
          h: Number(node.dataset.h),
        };
  }
  if (!node) {
    const arrived = Number.parseFloat(root.style.getPropertyValue("--arrived")) || 0;
    node = document.createElement("div");
    node.id = "cursor";
    node.setAttribute("aria-hidden", "true");
    if (root.classList.contains("arrive") && !reduced)
      node.style.animationDelay = `${0.52 - arrived - performance.now() / 1000}s`;
    document.body.appendChild(node);
  }
  const cursor = node;

  let at: Box = start ?? { x: 0, y: 0, w: 0, h: 0 };
  let shown = start !== null;
  const speed: Box = { x: 0, y: 0, w: 0, h: 0 };
  let field: HTMLInputElement | null = null;
  let metrics: Metrics | null = null;
  let composing = false;
  let working = false;
  let quiet = false;
  let frame = 0;
  let last = 0;
  let destination: Box | null = null;
  let width = 0;
  let height = 0;
  let quietTimer = 0;

  const caretBox = (): Box | null => {
    if (!field || composing || !field.isConnected) return null;
    if (destination) return destination;
    const host = field.closest("[data-cursor-host]");
    if (host) {
      const slot = host.querySelector("[data-cursor-slot]")?.getBoundingClientRect();
      return slot?.width && slot.height
        ? { x: slot.left + scrollX, y: slot.top + scrollY, w: slot.width, h: slot.height }
        : null;
    }
    if (!metrics || metrics.type !== field.type) metrics = measure(field);
    const box = field.getBoundingClientRect();
    if (box.width === 0) return null;
    const end =
      (field.selectionDirection === "backward" ? field.selectionStart : field.selectionEnd) ??
      field.value.length;
    const typed = metrics.dot
      ? metrics.dot * end
      : widthOf(field.value.slice(0, end), metrics.font, metrics.spacing);
    const x = Math.min(
      Math.max(metrics.left + typed - field.scrollLeft, metrics.left),
      box.width - metrics.right,
    );
    return {
      x: box.left + scrollX + x,
      y: box.top + scrollY + metrics.top,
      w: metrics.cell,
      h: metrics.height,
    };
  };

  const show = (on: boolean) => {
    shown = on;
    cursor.toggleAttribute("data-hidden", !on);
  };

  const draw = (cell: Box) => {
    const style = cursor.style;
    if (width !== cell.w || height !== cell.h) {
      width = cell.w;
      height = cell.h;
      style.width = `${width.toFixed(2)}px`;
      style.height = `${height.toFixed(2)}px`;
      style.borderRadius = `${Math.max(1, width * 0.1).toFixed(1)}px`;
    }
    const long = Math.min(Math.abs(speed.x) * 0.012, at.w * 2);
    const tall = Math.min(Math.abs(speed.y) * 0.012, at.h * 1.2);
    const x = speed.x > 0 ? at.x - long : at.x;
    const bottom = at.y + at.h + (speed.y < 0 ? tall : 0);
    const shift = `translate(${x.toFixed(2)}px,${(bottom - height).toFixed(2)}px)`;
    style.transform = `${shift} scale(${(at.w + long) / width},${(at.h + tall) / height})`;
  };

  const fieldMoves = () =>
    !reduced &&
    document
      .getAnimations()
      .some(
        ({ effect, playState }) =>
          playState === "running" &&
          effect instanceof KeyframeEffect &&
          effect.target?.contains(field) &&
          effect.getTiming().iterations !== Infinity &&
          effect.getKeyframes().some((key) => key.transform || key.width || key.height),
      );

  const step = (now: number) => {
    let time = reduced ? 0 : Math.min((now - last) / 1000, 0.6);
    last = now;
    const to = caretBox();
    if (!to) {
      show(false);
      frame = 0;
      return;
    }
    if (!destination && !fieldMoves()) destination = to;
    if (!shown) {
      at = { ...to };
      speed.x = speed.y = speed.w = speed.h = 0;
    }
    while (time > 0) {
      const dt = Math.min(time, 1 / 120);
      time -= dt;
      for (const side of SIDES) {
        speed[side] += ((stiffness * (to[side] - at[side]) - damping * speed[side]) / mass) * dt;
        at[side] += speed[side] * dt;
      }
    }
    const moves =
      !reduced &&
      SIDES.some((side) => Math.abs(to[side] - at[side]) > 0.05 || Math.abs(speed[side]) > 2);
    if (!moves) {
      at = { ...to };
      speed.x = speed.y = speed.w = speed.h = 0;
    }
    draw(to);
    show(true);
    frame = moves || !destination ? requestAnimationFrame(step) : 0;
  };

  const watch = () => {
    destination = null;
    if (frame || (!field && !shown) || signal.aborted) return;
    last = performance.now();
    frame = requestAnimationFrame(step);
  };
  const fieldSize = new ResizeObserver(watch);

  const mood = () => {
    field?.toggleAttribute("data-block", !composing);
    cursor.toggleAttribute("data-works", working);
    cursor.toggleAttribute("data-blinks", !working && quiet);
  };

  const typed = () => {
    quiet = false;
    clearTimeout(quietTimer);
    quietTimer = window.setTimeout(() => {
      quiet = true;
      mood();
    }, IDLE_MS);
    mood();
    watch();
  };

  const enter = (event: FocusEvent) => {
    const target = event.target;
    if (!(target instanceof HTMLInputElement) || !target.matches(TYPED)) return;
    if (getComputedStyle(target).direction === "rtl") return;
    field = target;
    fieldSize.observe(field);
    metrics = null;
    typed();
  };
  const leave = (event: FocusEvent) => {
    if (event.target !== field) return;
    field?.removeAttribute("data-block");
    fieldSize.disconnect();
    field = null;
    composing = false;
    mood();
    watch();
  };
  const changed = () => {
    if (field) typed();
  };
  const compose = (event: CompositionEvent) => {
    composing = event.type === "compositionstart";
    mood();
    watch();
  };
  const resized = () => {
    metrics = null;
    watch();
  };
  const moved = (event: Event) => {
    if (event.target instanceof Element && event.target.contains(field)) watch();
  };

  const listening = new AbortController();
  const { signal } = listening;
  document.addEventListener(MOVES, watch, { signal });
  document.addEventListener("focusin", enter, { signal });
  document.addEventListener("focusout", leave, { signal });
  document.addEventListener("input", changed, { signal });
  document.addEventListener("keydown", changed, { signal });
  document.addEventListener("pointerup", changed, { signal });
  document.addEventListener("selectionchange", changed, { signal });
  document.addEventListener("compositionstart", compose, { signal });
  document.addEventListener("compositionend", compose, { signal });
  document.addEventListener("animationstart", moved, { signal });
  document.addEventListener("transitionstart", moved, { signal });
  document.addEventListener("scroll", watch, { capture: true, signal });
  window.addEventListener("resize", resized, { signal });
  void document.fonts?.ready.then(resized);

  const first = document.activeElement;
  if (first instanceof HTMLInputElement) enter({ target: first } as unknown as FocusEvent);
  if (shown) draw(at);
  show(shown);
  mood();
  watch();

  return {
    works(on) {
      working = on;
      mood();
    },
    box: () => (shown ? { x: at.x - scrollX, y: at.y - scrollY, w: at.w, h: at.h } : null),
    destroy() {
      listening.abort();
      fieldSize.disconnect();
      clearTimeout(quietTimer);
      cancelAnimationFrame(frame);
      for (const side of SIDES) cursor.dataset[side] = String(at[side]);
      field?.removeAttribute("data-block");
    },
  };
}
