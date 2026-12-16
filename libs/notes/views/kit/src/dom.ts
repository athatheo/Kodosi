import { say } from "@notes/words";
import { icons } from "./generated/icons";

const SVG = "http://www.w3.org/2000/svg";

const ICONS = {
  ...icons,
  redo: icons.undo,
  toolsBottom: icons.toolsTop,
  tag: "M3 3H13L22 12L12 22L3 13ZM5 5V12.17L12 19.17L19.17 12L12.17 5ZM7 7V10H10V7Z",
  numbered: "M3 4H6V10H4V6H3ZM3 13H8V17H5V18H8V20H3V15.5H6V15H3ZM10 6H21V8H10ZM10 15H21V17H10Z",
  marker:
    "M5 14L16 3Q17 2 18 3L21 6Q22 7 21 8L10 19ZM7.83 14L10 16.17L19.17 7L17 4.83ZM5.5 16L8 18.5L6.5 20H1.5ZM12 19H21V21H12Z",
  fineliner: "M12 2L18 13L15 22H9L6 13ZM9 12H15L12 6.5ZM8.5 14L10.5 20H13.5L15.5 14Z",
  lasso:
    "M12 3C6 3 2 5.6 2 10C2 13.3 4.4 15.6 8 16.5Q7.4 20.6 12.5 22L13 20Q9.8 19.2 10 16.9L12 17C18 17 22 14.4 22 10C22 5.6 18 3 12 3ZM12 5C17 5 20 7 20 10C20 13 17 15 12 15C7 15 4 13 4 10C4 7 7 5 12 5Z",
  returnOnce:
    "M4 6L8 3H10V13H13V15H4V13H8V5.5L5.2 7.6ZM18 6H20V15Q20 21 14 21H8V19H14Q18 19 18 15Z",
  shapeLine: "M4 18.6L18.6 4L20 5.4L5.4 20Z",
  shapeArrow: "M4 18.6L16.6 6H10V4H20V14H18V7.4L5.4 20Z",
  shapeRect: "M3 4H21V20H3ZM5 6V18H19V6Z",
  shapeCircle: "M12 3A9 9 0 1 1 12 21A9 9 0 1 1 12 3ZM12 5A7 7 0 1 0 12 19A7 7 0 1 0 12 5Z",
  shapeTriangle: "M12 3L22 21H2ZM12 7.1L5.4 19H18.6Z",
  shapeDiamond: "M12 2L22 12L12 22L2 12ZM12 4.8L4.8 12L12 19.2L19.2 12Z",
};

export type IconName = keyof typeof ICONS;

// A gesture owns one pointer. Dropping a preview never commits an edit, even
// when the window disappears without a final pointer event.
export function trackPointer(
  element: Element,
  down: PointerEvent,
  move: (event: PointerEvent) => void,
  clear: () => void,
  finish: (up: PointerEvent | undefined) => void,
): () => void {
  const id = down.pointerId;
  const listener = new AbortController();
  const options = { signal: listener.signal };
  const stop = () => {
    if (listener.signal.aborted) return;
    listener.abort();
    try {
      if (element.hasPointerCapture(id)) element.releasePointerCapture(id);
    } catch {
      // The page may already be detached.
    }
    clear();
  };
  const end = (event?: PointerEvent) => {
    if (event && event.pointerId !== id) return;
    stop();
    finish(event?.type === "pointerup" ? event : undefined);
  };
  try {
    element.setPointerCapture(id);
  } catch {
    // The window still receives events if capture is unavailable.
  }
  window.addEventListener(
    "pointermove",
    (event) => {
      if (event.pointerId === id) move(event);
    },
    options,
  );
  window.addEventListener("pointerup", end, options);
  window.addEventListener("pointercancel", end, options);
  window.addEventListener("lostpointercapture", end, options);
  window.addEventListener("pagehide", () => end(), options);
  window.addEventListener("blur", () => end(), options);
  document.addEventListener(
    "visibilitychange",
    () => {
      if (document.hidden) end();
    },
    options,
  );
  return stop;
}

export function soon(draw: () => void): () => void {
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
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.dataset.icon = name;
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", ICONS[name]);
  svg.append(path);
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

export function pickerHeading(menu: HTMLElement): HTMLElement {
  const row = make("div", "picker-heading");
  const close = iconButton("tool", "close", say("Close"));
  close.popoverTargetElement = menu;
  close.popoverTargetAction = "hide";
  row.append(make("div", "pop-heading", menu.getAttribute("aria-label")!), close);
  return row;
}

// An element that moves loses the focus, so the children that are in place stay there.
export function arrange(parent: Element, children: readonly Node[]): void {
  const kept = new Set<Node>(children);
  let at = parent.firstChild;
  const drop = () => {
    const gone = at;
    at = at?.nextSibling ?? null;
    gone?.remove();
  };
  for (const child of children) {
    while (at && !kept.has(at)) drop();
    if (child === at) at = at.nextSibling;
    else parent.insertBefore(child, at);
  }
  while (at) drop();
}

// The first and last candidate keys can fall just outside the composition events.
export function composingKey(event: KeyboardEvent): boolean {
  return event.isComposing || event.keyCode === 229;
}

/** Follow the order on screen without activating a button as focus moves. */
export function moveFocus(
  event: KeyboardEvent,
  root: HTMLElement,
  selector: string,
  from = document.activeElement,
): void {
  if (event.metaKey || event.ctrlKey || event.altKey || composingKey(event)) return;
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
  const items = [...root.querySelectorAll<HTMLElement>(selector)];
  const at = items.findIndex((item) => item === from);
  if (at < 0) return;
  event.preventDefault();
  event.stopPropagation();
  switch (event.key) {
    case "Home":
      items[0]?.focus();
      break;
    case "End":
      items.at(-1)?.focus();
      break;
    case "ArrowUp":
      items.at(at - 1)?.focus();
      break;
    default:
      items[(at + 1) % items.length]?.focus();
  }
}

export function label(element: HTMLElement, text: string): void {
  if (element.title !== text) element.title = text;
  if (element.getAttribute("aria-label") !== text) element.setAttribute("aria-label", text);
}
