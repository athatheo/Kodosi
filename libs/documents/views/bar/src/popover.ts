import { Check, createElement, type IconNode } from "lucide";
import { composingKey } from "./keyboard";

const TIP_DELAY = 450;
const TIP_WARM = 600;
const GAP = 6;

export function viewOf(element: HTMLElement): HTMLElement {
  return element.closest<HTMLElement>(".document-view") ?? document.body;
}

function place(box: HTMLElement, anchor: HTMLElement, align: "start" | "end" | "middle"): void {
  // The keyboard can pan or shrink just the visible part of a WebView.
  const view = window.visualViewport;
  const x = (view?.offsetLeft ?? 0) + GAP;
  const y = (view?.offsetTop ?? 0) + GAP;
  const width = Math.max(0, (view?.width ?? window.innerWidth) - 2 * GAP);
  const height = Math.max(0, (view?.height ?? window.innerHeight) - 2 * GAP);
  box.style.setProperty("--bar-width", `${width}px`);
  box.style.setProperty("--bar-height", `${height}px`);
  const room = anchor.getBoundingClientRect();
  // Measure the final layout, independent of the opening animation.
  const w = box.offsetWidth;
  const h = box.offsetHeight;
  const below = room.bottom + GAP;
  const top = below + h <= y + height ? below : room.top - GAP - h;
  const left =
    align === "start"
      ? room.left
      : align === "end"
        ? room.right - w
        : room.left + (room.width - w) / 2;
  box.style.top = `${Math.max(y, Math.min(top, y + height - h))}px`;
  box.style.left = `${Math.max(x, Math.min(left, x + width - w))}px`;
}

let tip: HTMLElement | undefined;
let tipTimer = 0;
let tipClosed = -Infinity;

function hideTip(): void {
  clearTimeout(tipTimer);
  tipTimer = 0;
  if (tip) {
    tip.remove();
    tip = undefined;
    tipClosed = performance.now();
  }
  stopIfIdle();
}

export function giveTip(element: HTMLElement, label: string, shortcut?: string): void {
  element.ariaLabel = label;
  element.addEventListener("pointerenter", (event) => {
    if (event.pointerType === "touch" || element.ariaExpanded === "true") return;
    hideTip();
    listen();
    const warm = performance.now() - tipClosed < TIP_WARM;
    tipTimer = window.setTimeout(
      () => {
        tipTimer = 0;
        if (!element.isConnected || !element.getClientRects().length) {
          stopIfIdle();
          return;
        }
        tip = document.createElement("div");
        tip.className = "bar-tip";
        tip.dataset.instant = String(warm);
        tip.append(label);
        if (shortcut) tip.appendChild(document.createElement("kbd")).textContent = shortcut;
        viewOf(element).append(tip);
        place(tip, element, "middle");
      },
      warm ? 0 : TIP_DELAY,
    );
  });
  element.addEventListener("pointerleave", hideTip);
}

interface Open {
  box: HTMLElement;
  anchor: HTMLElement;
  align: "start" | "end";
}

const opened: Open[] = [];
let listening: AbortController | undefined;

function stopIfIdle(): void {
  if (opened.length || tipTimer || tip) return;
  listening?.abort();
  listening = undefined;
}

function closeTop(): void {
  const top = opened.pop();
  if (!top) return;
  top.box.remove();
  top.anchor.ariaExpanded = "false";
  hideTip();
}

function closeOver(node: Node | null): void {
  const holder = opened.findLastIndex(
    ({ box, anchor }) => node !== null && (box.contains(node) || anchor.contains(node)),
  );
  while (opened.length > holder + 1) closeTop();
}

export function closePopover(): void {
  hideTip();
  while (opened.length > 0) closeTop();
}

const outside = (event: PointerEvent) => {
  hideTip();
  closeOver(event.target as Node);
};

const escape = (event: KeyboardEvent) => {
  if (event.key !== "Escape" || composingKey(event)) return;
  hideTip();
  const top = opened.at(-1);
  if (!top) return;
  event.preventDefault();
  event.stopPropagation();
  closeFrom(top.anchor);
};

export function reposition(): void {
  hideTip();
  for (const { box, anchor, align } of opened) place(box, anchor, align);
}

function listen(): void {
  if (listening) return;
  listening = new AbortController();
  const signal = listening.signal;
  document.addEventListener("pointerdown", outside, { capture: true, signal });
  document.addEventListener("keydown", escape, { capture: true, signal });
  window.addEventListener("resize", reposition, { signal });
  window.visualViewport?.addEventListener("resize", reposition, { signal });
  window.visualViewport?.addEventListener("scroll", reposition, { signal });
  window.addEventListener("blur", closePopover, { signal });
}

export function openPopover(
  anchor: HTMLElement,
  content: HTMLElement,
  options: { align?: "start" | "end"; kind: "menu" | "panel" },
): void {
  closeOver(anchor);
  hideTip();
  const box = document.createElement("div");
  box.className = `bar-popover bar-${options.kind}`;
  box.append(content);
  box.addEventListener("mousedown", (event) => {
    if (!(event.target as HTMLElement).closest("input")) event.preventDefault();
  });
  viewOf(anchor).append(box);
  const align = options.align ?? "start";
  place(box, anchor, align);
  anchor.ariaExpanded = "true";
  listen();
  opened.push({ box, anchor, align });
}

export function closeFrom(anchor: HTMLElement): void {
  const at = opened.findIndex((open) => open.anchor === anchor);
  if (at < 0) return;
  const focused = opened.some(({ box }, i) => i >= at && box.contains(document.activeElement));
  while (opened.length > at) closeTop();
  if (focused) anchor.focus({ preventScroll: true });
}

export type MenuEntry =
  | {
      label: string;
      icon?: IconNode;
      hint?: string;
      checked?: boolean;
      disabled?: boolean;
      look?: Partial<CSSStyleDeclaration>;
      run(): void;
    }
  | { heading: string }
  | "separator";

export function attachMenu(
  button: HTMLButtonElement,
  entries: () => readonly MenuEntry[],
  align: "start" | "end" = "start",
): void {
  button.ariaHasPopup = "menu";
  button.ariaExpanded = "false";
  const open = (focus?: "current" | "first" | "last") => {
    const { list, items } = menuOf(entries(), () => closeFrom(button));
    list.ariaLabel = button.ariaLabel;
    openPopover(button, list, { kind: "menu", align });
    if (!focus) return;
    const selected = focus === "current" && items.find((item) => item.ariaChecked === "true");
    const target = selected || (focus === "last" ? items.at(-1) : items[0]);
    (target ?? list).focus();
  };
  button.addEventListener("click", (event) => {
    if (button.ariaExpanded === "true") closeFrom(button);
    else open(event.detail === 0 ? "current" : undefined);
  });
  button.addEventListener("keydown", (event) => {
    if (composingKey(event)) return;
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    event.stopPropagation();
    if (button.ariaExpanded === "true") closeFrom(button);
    open(event.key === "ArrowUp" ? "last" : "first");
  });
}

function menuOf(entries: readonly MenuEntry[], done: () => void) {
  const list = document.createElement("div");
  list.role = "menu";
  list.tabIndex = -1;
  const items: HTMLButtonElement[] = [];
  const icons = entries.some((entry) => typeof entry === "object" && "icon" in entry);
  for (const entry of entries) {
    if (entry === "separator") {
      list.appendChild(document.createElement("div")).className = "bar-menu-separator";
      continue;
    }
    if ("heading" in entry) {
      const heading = list.appendChild(document.createElement("div"));
      heading.className = "bar-menu-heading";
      heading.textContent = entry.heading;
      continue;
    }
    const item = list.appendChild(document.createElement("button"));
    item.type = "button";
    item.className = "bar-menu-item";
    item.tabIndex = -1;
    item.role = entry.checked === undefined ? "menuitem" : "menuitemradio";
    if (entry.checked !== undefined) item.ariaChecked = String(entry.checked);
    item.disabled = entry.disabled ?? false;
    if (!item.disabled) items.push(item);
    if (icons) {
      const icon = item.appendChild(document.createElement("span"));
      icon.className = "bar-menu-icon";
      if (entry.icon) icon.append(createElement(entry.icon));
    }
    const label = item.appendChild(document.createElement("span"));
    label.className = "bar-menu-label";
    label.textContent = entry.label;
    Object.assign(label.style, entry.look ?? {});
    if (entry.hint) {
      const hint = item.appendChild(document.createElement("span"));
      hint.className = "bar-menu-hint";
      hint.textContent = entry.hint;
    }
    if (entry.checked !== undefined) {
      const check = item.appendChild(document.createElement("span"));
      check.className = "bar-menu-check";
      if (entry.checked) check.append(createElement(Check));
    }
    item.addEventListener("click", () => {
      done();
      entry.run();
    });
  }
  list.addEventListener("keydown", (event) => {
    if (composingKey(event)) return;
    if (event.key === "Tab") {
      done();
      return;
    }
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    event.stopPropagation();
    if (!items.length) return;
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "Home") items[0]?.focus();
    else if (event.key === "End") items.at(-1)?.focus();
    else if (event.key === "ArrowUp") items.at(at <= 0 ? -1 : at - 1)?.focus();
    else items[(at + 1) % items.length]?.focus();
  });
  return { list, items };
}

export function focusFirst(content: HTMLElement): void {
  const selected = content.querySelector<HTMLElement>("[aria-checked='true']:enabled");
  (selected ?? content.querySelector<HTMLElement>("input:enabled, button:enabled"))?.focus();
}
