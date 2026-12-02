const SVG = "http://www.w3.org/2000/svg";

const ICONS = {
  copy: [
    "M7.6 5.8h3.6a1.8 1.8 0 0 1 1.8 1.8v3.6a1.8 1.8 0 0 1-1.8 1.8H7.6a1.8 1.8 0 0 1-1.8-1.8V7.6a1.8 1.8 0 0 1 1.8-1.8Z",
    "M3 10.2V4.6C3 3.7 3.7 3 4.6 3h5.6",
  ],
  check: ["M3.4 8.6 6.6 11.6 12.6 4.8"],
  plus: ["M8 3.4v9.2M3.4 8h9.2"],
  before: ["M9.6 4 5.6 8l4 4"],
  after: ["M6.4 4l4 4-4 4"],
  trash: [
    "M3.4 4.6h9.2",
    "M6.3 4.6V3.5c0-.5.4-.9.9-.9h1.6c.5 0 .9.4.9.9v1.1",
    "M4.5 4.6l.5 7.5c.1.8.7 1.3 1.5 1.3h3c.8 0 1.4-.5 1.5-1.3l.5-7.5",
  ],
  pen: ["M3 13l.7-3.1 7.1-7.1a1.6 1.6 0 0 1 2.3 2.3L6 12.2 3 13Z", "M9.7 3.9l2.4 2.4"],
  marker: [
    "M5.1 11.1 3.2 13h2.6l1-1",
    "M4.6 9.1l6-6a1.5 1.5 0 0 1 2.1 0l.2.2a1.5 1.5 0 0 1 0 2.1l-6 6Z",
    "M9.2 13.4h4.2",
  ],
  eraser: [
    "M6.5 13.2 3.3 10a1.3 1.3 0 0 1 0-1.8l5-5a1.3 1.3 0 0 1 1.8 0l2.9 2.9a1.3 1.3 0 0 1 0 1.8l-5.4 5.3",
    "M6.5 13.2H13",
    "M5.6 5.9l4.5 4.5",
  ],
  lasso: [
    "M8 3c2.9 0 5.2 1.5 5.2 3.4S10.9 9.8 8 9.8 2.8 8.3 2.8 6.4 5.1 3 8 3Z",
    "M5.3 9.3c-.7 1.3-.3 2.9 1.4 3.6",
  ],
  undo: ["M5.6 4.2 3 6.8l2.6 2.6", "M3.3 6.8h6.4a3.3 3.3 0 0 1 0 6.6H7.6"],
  redo: ["M10.4 4.2 13 6.8l-2.6 2.6", "M12.7 6.8H6.3a3.3 3.3 0 0 0 0 6.6h2.1"],
} as const;

type IconName = keyof typeof ICONS;

/** How often an e-paper screen takes an update of what moves under the pencil. */
const PAPER_FRAME_MILLIS = 100;

/** A browser can take the pointer away without a `pointerup` or a `pointercancel`; then only the capture ends. */
export const ENDS = ["pointerup", "pointercancel", "lostpointercapture"] as const;

/**
 * Calls `draw` before the next frame, and returns how to call it off. An e-paper screen shows a few updates a second
 * at most, so there what moves under the pencil is drawn that often instead of at every frame, where the updates
 * would pile up.
 */
export function soon(draw: () => void): () => void {
  if (document.documentElement.dataset.paper === "on") {
    const timer = setTimeout(draw, PAPER_FRAME_MILLIS);
    return () => clearTimeout(timer);
  }
  const frame = requestAnimationFrame(draw);
  return () => cancelAnimationFrame(frame);
}

export function make<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

export function icon(name: IconName): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  svg.dataset.icon = name;
  for (const d of ICONS[name]) {
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    // Normalizes the path length so CSS can animate the stroke drawing in.
    path.setAttribute("pathLength", "1");
    svg.append(path);
  }
  return svg;
}

export function button(className: string, text?: string): HTMLButtonElement {
  const element = make("button", className, text);
  element.type = "button";
  return element;
}

export function iconButton(className: string, name: IconName, text: string): HTMLButtonElement {
  const element = button(className);
  element.append(icon(name));
  label(element, text);
  return element;
}

/** Names an icon-only control for both the hover tooltip and screen readers. */
export function label(element: HTMLElement, text: string): void {
  if (element.title !== text) element.title = text;
  if (element.getAttribute("aria-label") !== text) element.setAttribute("aria-label", text);
}
