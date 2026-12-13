const SVG = "http://www.w3.org/2000/svg";

const ICONS = {
  copy: [
    "M7.6 5.8h3.6a1.8 1.8 0 0 1 1.8 1.8v3.6a1.8 1.8 0 0 1-1.8 1.8H7.6a1.8 1.8 0 0 1-1.8-1.8V7.6a1.8 1.8 0 0 1 1.8-1.8Z",
    "M3 10.2V4.6C3 3.7 3.7 3 4.6 3h5.6",
  ],
  check: ["M3.4 8.6 6.6 11.6 12.6 4.8"],
  plus: ["M8 3.2v9.6M3.2 8h9.6"],
  before: ["M9.8 3.8 5.4 8l4.4 4.2"],
  after: ["M6.2 3.8 10.6 8l-4.4 4.2"],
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
  sidebar: [
    "M2.6 4.2a1.4 1.4 0 0 1 1.4-1.4h8a1.4 1.4 0 0 1 1.4 1.4v7.6a1.4 1.4 0 0 1-1.4 1.4H4a1.4 1.4 0 0 1-1.4-1.4V4.2Z",
    "M6.2 2.8v10.4",
  ],
  search: ["M7.3 11.8a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9Z", "M10.7 10.7 13.4 13.4"],
  filter: ["M2.8 4.4h10.4", "M4.8 8h6.4", "M6.8 11.6h2.4"],
  close: ["M4.2 4.2 11.8 11.8", "M11.8 4.2 4.2 11.8"],
  pin: [
    "M9.8 2.8 13.2 6.2l-1.5 1.5-1.1-.3-2.6 2.6.2 1.6-1 1-2.5-2.5-2.1 2.1",
    "M4.7 10.1 2.8 8.2l1-1 1.6.2 2.6-2.6-.3-1.1 1.5-1.5",
  ],
  share: [
    "M8 2.8v7.4",
    "M5.3 5.5 8 2.8l2.7 2.7",
    "M3.4 8.6v3.2c0 .8.6 1.4 1.4 1.4h6.4c.8 0 1.4-.6 1.4-1.4V8.6",
  ],
  send: ["M2.8 7.6 13.2 3 9.4 13.2 7.5 8.8 2.8 7.6Z", "M7.5 8.8 13.2 3"],
  spark: [
    "M8 2.4c.5 2.8 2.8 5.1 5.6 5.6-2.8.5-5.1 2.8-5.6 5.6-.5-2.8-2.8-5.1-5.6-5.6 2.8-.5 5.1-2.8 5.6-5.6Z",
  ],
  terminal: [
    "M2.6 4a1.4 1.4 0 0 1 1.4-1.4h8A1.4 1.4 0 0 1 13.4 4v8a1.4 1.4 0 0 1-1.4 1.4H4A1.4 1.4 0 0 1 2.6 12V4Z",
    "M5 6.4 6.8 8 5 9.6",
    "M8.4 9.8h2.6",
  ],
  format: [
    "M3 12.2 6 3.8l3 8.4",
    "M4.1 9.6h3.8",
    "M10.4 8.4c.4-.5 1-.8 1.6-.8 1.1 0 1.8.6 1.8 1.7v2.9",
    "M13.8 10.2h-1.7c-1 0-1.7.4-1.7 1.1 0 .6.6 1.1 1.4 1.1 1 0 2-.6 2-1.6",
  ],
  bullet: ["M6.2 4.4h7", "M6.2 8h7", "M6.2 11.6h7", "M3.3 4.4h.1", "M3.3 8h.1", "M3.3 11.6h.1"],
  numbered: [
    "M6.6 4.4h6.6",
    "M6.6 8h6.6",
    "M6.6 11.6h6.6",
    "M3.2 3.4h.9v2.4",
    "M2.9 7.6c.2-.4.6-.6 1-.6.6 0 1 .3 1 .8 0 .5-.4.8-1 1.2l-1 .7h2.1",
    "M3 11c.2-.3.5-.4.9-.4.5 0 .9.3.9.7 0 .3-.2.6-.6.7.4.1.7.4.7.8 0 .5-.4.8-1 .8-.4 0-.8-.2-1-.4",
  ],
  checklist: [
    "M3 4.2l1.2 1.2 2.2-2.2",
    "M8.2 4.6h5",
    "M3 8.2l1.2 1.2 2.2-2.2",
    "M8.2 8.6h5",
    "M3.2 11.2h2.6v2.6H3.2z",
    "M8.2 12.5h5",
  ],
  table: [
    "M2.8 4a1.2 1.2 0 0 1 1.2-1.2h8A1.2 1.2 0 0 1 13.2 4v8a1.2 1.2 0 0 1-1.2 1.2H4A1.2 1.2 0 0 1 2.8 12V4Z",
    "M2.8 6.6h10.4",
    "M2.8 9.8h10.4",
    "M6.8 2.8v10.4",
    "M10 2.8v10.4",
  ],
  quote: ["M4.2 4.4v7.2", "M7 5.8h6", "M7 8.4h5", "M7 11h3.8"],
  code: ["M5.6 4.8 2.8 8l2.8 3.2", "M10.4 4.8 13.2 8l-2.8 3.2", "M8.8 3.6 7.2 12.4"],
  divider: ["M2.8 8h10.4"],
  paperclip: [
    "M12.2 6.8 7 12a2.8 2.8 0 0 1-4-4l5.8-5.8a1.9 1.9 0 0 1 2.7 2.7L6.2 10.2a.9.9 0 0 1-1.3-1.3l4.6-4.6",
  ],
  file: [
    "M4.2 2.6h4.8l3.2 3.2v7.6a1.2 1.2 0 0 1-1.2 1.2H4.2A1.2 1.2 0 0 1 3 13.4V3.8a1.2 1.2 0 0 1 1.2-1.2Z",
    "M9 2.6v3.2h3.2",
  ],
  download: ["M8 2.8v7.6", "M5.3 7.8 8 10.5l2.7-2.7", "M3.4 12.8h9.2"],
  folder: [
    "M2.6 4.6a1.2 1.2 0 0 1 1.2-1.2h2.5l1.5 1.6h4.4a1.2 1.2 0 0 1 1.2 1.2v5.2a1.2 1.2 0 0 1-1.2 1.2H3.8a1.2 1.2 0 0 1-1.2-1.2V4.6Z",
  ],
  calendar: [
    "M2.8 5a1.4 1.4 0 0 1 1.4-1.4h7.6A1.4 1.4 0 0 1 13.2 5v7a1.4 1.4 0 0 1-1.4 1.4H4.2A1.4 1.4 0 0 1 2.8 12V5Z",
    "M5.4 2.4v2.2",
    "M10.6 2.4v2.2",
    "M2.8 6.8h10.4",
  ],
  more: ["M4 8h.1", "M8 8h.1", "M12 8h.1"],
  tag: [
    "M2.8 7.8V3.6c0-.4.4-.8.8-.8h4.2l5.2 5.2a1.2 1.2 0 0 1 0 1.7l-3.3 3.3a1.2 1.2 0 0 1-1.7 0L2.8 7.8Z",
    "M5.8 5.8h.1",
  ],
  prompts: ["M3.2 4.2h9.6", "M3.2 7.4h6.4", "M3.2 10.6h8", "M11.6 9.8v3.6", "M9.8 11.6h3.6"],
  clock: ["M8 13.2a5.2 5.2 0 1 0 0-10.4 5.2 5.2 0 0 0 0 10.4Z", "M8 5.2V8l2 1.2"],
  chevronDown: ["M4.4 6.2 8 9.8l3.6-3.6"],
  fineliner: ["M8 2.4 5.4 8.6l1.3 4.8h2.6l1.3-4.8L8 2.4Z", "M6.3 8.8h3.4", "M8 2.4v3.4"],
  shapeLine: ["M3.2 12.8 12.8 3.2"],
  shapeArrow: ["M3.2 12.8 12.6 3.4", "M7.6 3.4h5v5"],
  shapeRect: ["M3.2 4.2a1 1 0 0 1 1-1h7.6a1 1 0 0 1 1 1v7.6a1 1 0 0 1-1 1H4.2a1 1 0 0 1-1-1V4.2Z"],
  shapeCircle: ["M8 13a5 5 0 1 0 0-10 5 5 0 0 0 0 10Z"],
  paperGrid: ["M3 3h10v10H3z", "M3 6.3h10", "M3 9.7h10", "M6.3 3v10", "M9.7 3v10"],
  collapse: ["M10.4 4.2 6.6 8l3.8 3.8", "M4.6 4v8"],
} as const;

export type IconName = keyof typeof ICONS;

const PAPER_FRAME_MILLIS = 100;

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
