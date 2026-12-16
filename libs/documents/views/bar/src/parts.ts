import { cssString } from "@documents/client";
import { say } from "@documents/words";
import { Baseline, ChevronDown, Eye, type IconNode, Minus, Plus } from "lucide";
import { composingKey, keys } from "./keyboard";
import {
  attachMenu,
  closeFrom,
  closePopover,
  focusFirst,
  giveTip,
  decorativeIcon as icon,
  type MenuEntry,
  openPopover,
  reposition,
} from "./popover";

type Fit = "wide" | "mid" | "narrow";

function fit<E extends HTMLElement>(element: E, fits?: Fit): E {
  if (fits) element.dataset.fits = fits;
  return element;
}

export class Bar {
  readonly element = document.createElement("div");

  constructor(label: string) {
    this.element.className = "document-bar";
    this.element.role = "toolbar";
    this.element.ariaLabel = label;
    this.element.addEventListener("mousedown", (event) => {
      if (!(event.target as HTMLElement).closest("input")) event.preventDefault();
    });
  }

  shows(part: Fit): boolean {
    return this.element.querySelector(`[data-fits="${part}"]`)?.checkVisibility() ?? false;
  }

  show(...parts: HTMLElement[]): void {
    closePopover();
    this.element.replaceChildren(...parts);
  }
}

export function readOnly(): HTMLElement {
  const label = document.createElement("span");
  label.className = "bar-read-only";
  label.append(icon(Eye), say("Read only"));
  return label;
}

export function rule(fits?: Fit): HTMLElement {
  const line = document.createElement("span");
  line.className = "bar-rule";
  line.ariaHidden = "true";
  return fit(line, fits);
}

export function gap(): HTMLElement {
  const space = document.createElement("span");
  space.className = "bar-gap";
  return space;
}

interface Look {
  active?: boolean;
  enabled?: boolean;
}

export interface Key {
  element: HTMLButtonElement;
  show(look: Look): void;
}

interface IconKey {
  label: string;
  icon: IconNode;
  shortcut?: string;
  fits?: Fit;
}

function iconKey(options: IconKey): Key {
  const key = fit(document.createElement("button"), options.fits);
  key.type = "button";
  key.className = "bar-key";
  key.append(icon(options.icon));
  giveTip(key, options.label, options.shortcut);
  return {
    element: key,
    show({ active, enabled = true }) {
      key.disabled = !enabled;
      if (active !== undefined) key.ariaPressed = String(active);
    },
  };
}

export function keyOf(
  options: IconKey & {
    press(key: HTMLButtonElement, fromKeyboard: boolean): void;
  },
): Key {
  const key = iconKey(options);
  key.element.addEventListener("click", (event) => options.press(key.element, event.detail === 0));
  return key;
}

export function menuKey(
  options: IconKey & {
    align?: "start" | "end";
    entries(): readonly MenuEntry[];
  },
): Key {
  const key = iconKey(options);
  attachMenu(key.element, options.entries, options.align);
  return key;
}

export function openPanel(anchor: HTMLElement, content: HTMLElement): void {
  openPopover(anchor, content, { kind: "panel" });
  const field = content.querySelector<HTMLInputElement>("input:enabled");
  if (field) {
    field.focus();
    field.select();
  } else if (document.activeElement === anchor) {
    content.tabIndex = -1;
    content.focus({ preventScroll: true });
  }
}

export function panelKey(
  options: IconKey & {
    align?: "start" | "end";
    build(): HTMLElement;
  },
): Key {
  return keyOf({
    ...options,
    press(key, fromKeyboard) {
      if (key.ariaExpanded === "true") return closeFrom(key);
      const content = options.build();
      openPopover(key, content, { kind: "panel", align: options.align ?? "start" });
      if (fromKeyboard) focusFirst(content);
    },
  });
}

interface Toggle {
  label: string;
  icon: IconNode;
  shortcut?: string;
  press(): void;
}

export interface Toggles {
  element: HTMLElement;
  show(looks: readonly Look[]): void;
}

export function wellOf(legend: string, toggles: readonly Toggle[], fits?: Fit): Toggles {
  const well = fit(document.createElement("div"), fits);
  well.className = "bar-well";
  well.role = "group";
  well.ariaLabel = legend;
  const keys = toggles.map((toggle) => {
    const key = well.appendChild(document.createElement("button"));
    key.type = "button";
    key.className = "bar-toggle";
    key.append(icon(toggle.icon));
    giveTip(key, toggle.label, toggle.shortcut);
    key.addEventListener("click", () => toggle.press());
    return key;
  });
  return {
    element: well,
    show(looks) {
      for (const [index, key] of keys.entries()) {
        const { active = false, enabled = true } = looks[index] ?? {};
        key.ariaPressed = String(active);
        key.disabled = !enabled;
      }
    },
  };
}

export interface Choice<V extends string> {
  value: V;
  label: string;
  icon?: IconNode;
  shortcut?: string;
}

interface Segments<V extends string> {
  element: HTMLElement;
  show(value: V | null, enabled?: boolean): void;
}

export function segmentsOf<V extends string>(
  label: string,
  choices: readonly Choice<V>[],
  pick: (value: V) => void,
  fits?: Fit,
): Segments<V> {
  const track = fit(document.createElement("div"), fits);
  track.className = "bar-segments";
  track.role = "radiogroup";
  track.ariaLabel = label;
  const thumb = track.appendChild(document.createElement("span"));
  thumb.className = "bar-thumb";
  thumb.hidden = true;
  const buttons = choices.map((choice) => {
    const button = track.appendChild(document.createElement("button"));
    button.type = "button";
    button.role = "radio";
    button.className = "bar-segment";
    if (choice.icon) {
      button.append(icon(choice.icon));
      giveTip(button, choice.label, choice.shortcut);
    } else {
      button.classList.add("bar-segment-words");
      button.textContent = choice.label;
    }
    button.addEventListener("click", () => pick(choice.value));
    return button;
  });
  let chosen: HTMLButtonElement | undefined;
  const move = () => {
    thumb.hidden = !chosen || chosen.offsetWidth === 0;
    if (!chosen || thumb.hidden) return;
    thumb.style.width = `${chosen.offsetWidth}px`;
    thumb.style.transform = `translateX(${chosen.offsetLeft}px)`;
  };
  new ResizeObserver(move).observe(track);
  return {
    element: track,
    show(value, enabled = true) {
      chosen = buttons[choices.findIndex((choice) => choice.value === value)];
      for (const button of buttons) {
        button.ariaChecked = String(button === chosen);
        button.disabled = !enabled;
      }
      move();
    },
  };
}

interface Picker {
  element: HTMLButtonElement;
  show(text: string, enabled?: boolean, look?: Partial<CSSStyleDeclaration>): void;
}

export function pickerOf(options: {
  label: string;
  width: number;
  fits?: Fit;
  entries(): readonly MenuEntry[];
}): Picker {
  const button = fit(document.createElement("button"), options.fits);
  button.type = "button";
  button.className = "bar-picker";
  button.style.maxWidth = `${options.width}px`;
  const text = button.appendChild(document.createElement("span"));
  text.className = "bar-picker-text";
  button.append(icon(ChevronDown));
  giveTip(button, options.label);
  attachMenu(button, options.entries);
  return {
    element: button,
    show(value, enabled = true, look = {}) {
      text.textContent = value;
      button.ariaDescription = value;
      text.removeAttribute("style");
      Object.assign(text.style, look);
      button.disabled = !enabled;
    },
  };
}

const FONTS = [
  "Aptos",
  "Arial",
  "Calibri",
  "Cambria",
  "Courier New",
  "Georgia",
  "Helvetica",
  "Times New Roman",
  "Verdana",
];

export function fontRow(read: () => string, choose: (name: string) => void): PanelRow {
  const label = say("Font");
  const font = pickerOf({
    label,
    width: 200,
    entries: () => {
      const current = read();
      const names = FONTS.includes(current) ? FONTS : [current, ...FONTS];
      return names.map((name) => ({
        label: name,
        checked: name === current,
        look: { fontFamily: `${cssString(name)}, sans-serif` },
        run: () => {
          choose(name);
          font.show(name);
        },
      }));
    },
  });
  font.show(read());
  return [label, font.element];
}

export function colourRow(
  current: string | null,
  choose: (value: string | null) => void,
): PanelRow {
  const colors: readonly Swatch[] = [
    { value: null, label: say("Automatic"), icon: Baseline },
    { value: "#7F7F7F", label: say("Gray") },
    { value: "#C00000", label: say("Dark red") },
    { value: "#E97132", label: say("Orange") },
    { value: "#00B050", label: say("Green") },
    { value: "#0070C0", label: say("Blue") },
    { value: "#002060", label: say("Dark blue") },
    { value: "#7030A0", label: say("Purple") },
  ];
  const label = say("Colour");
  return [label, swatchesOf(label, colors, current, choose)];
}

export function sizeStepper(
  sizes: readonly number[],
  read: () => number,
  choose: (points: number) => void,
  fits?: Fit,
) {
  const well = fit(document.createElement("div"), fits);
  well.className = "bar-well bar-stepper";
  well.role = "group";
  well.ariaLabel = say("Size");
  const key = (larger: boolean) => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "bar-toggle";
    button.append(icon(larger ? Plus : Minus));
    giveTip(button, larger ? say("Larger") : say("Smaller"));
    button.addEventListener("click", () => {
      const now = read();
      const next = larger
        ? sizes.find((point) => point > now)
        : sizes.findLast((point) => point < now);
      if (next === undefined) return;
      choose(next);
      show(read());
    });
    return button;
  };
  const smaller = well.appendChild(key(false));
  const value = well.appendChild(document.createElement("span"));
  value.className = "bar-stepper-value";
  const larger = well.appendChild(key(true));
  const show = (points: number) => {
    value.textContent = String(Math.round(points * 2) / 2);
    smaller.disabled = points <= (sizes[0] ?? 0);
    larger.disabled = points >= (sizes.at(-1) ?? 0);
  };
  show(read());
  return { element: well, show };
}

export interface ZoomPart {
  element: HTMLElement;
  show(percent: number, canShrink: boolean, canGrow: boolean): void;
}

export function zoomOf(options: {
  step(larger: boolean): void;
  entries(): readonly MenuEntry[];
}): ZoomPart {
  const well = document.createElement("div");
  well.className = "bar-well bar-zoom";
  well.role = "group";
  well.ariaLabel = say("Zoom");
  const key = (larger: boolean) => {
    const button = fit(document.createElement("button"), "narrow");
    button.type = "button";
    button.className = "bar-toggle";
    button.append(icon(larger ? Plus : Minus));
    giveTip(button, larger ? say("Zoom in") : say("Zoom out"), keys(larger ? "+" : "−"));
    button.addEventListener("click", () => options.step(larger));
    return button;
  };
  const smaller = well.appendChild(key(false));
  const size = well.appendChild(document.createElement("button"));
  size.type = "button";
  size.className = "bar-zoom-size";
  giveTip(size, say("Zoom"));
  attachMenu(size, options.entries, "end");
  const larger = well.appendChild(key(true));
  return {
    element: well,
    show(percent, canShrink, canGrow) {
      size.textContent = `${percent}%`;
      size.ariaLabel = say("Zoom {percent}%", { percent });
      smaller.disabled = !canShrink;
      larger.disabled = !canGrow;
    },
  };
}

export interface Swatch {
  value: string | null;
  label: string;
  fill?: string;
  icon?: IconNode;
}

export function swatchesOf(
  legend: string,
  swatches: readonly Swatch[],
  chosen: string | null,
  pick: (value: string | null) => void,
): HTMLElement {
  const row = document.createElement("div");
  row.className = "bar-swatches";
  row.role = "radiogroup";
  row.ariaLabel = legend;
  const same = (value: string | null) => value?.toLowerCase() === chosen?.toLowerCase();
  for (const swatch of swatches) {
    const button = row.appendChild(document.createElement("button"));
    button.type = "button";
    button.role = "radio";
    button.className = "bar-swatch";
    button.style.backgroundColor = swatch.fill ?? swatch.value ?? "var(--well)";
    button.ariaChecked = String(same(swatch.value));
    if (swatch.icon) button.append(icon(swatch.icon));
    giveTip(button, swatch.label);
    button.addEventListener("click", () => {
      for (const other of row.children) (other as HTMLElement).ariaChecked = "false";
      button.ariaChecked = "true";
      pick(swatch.value);
    });
  }
  return row;
}

export function sizeGridOf(options: {
  label: string;
  columns: number;
  rows: number;
  pick(columns: number, rows: number): void;
}): HTMLElement {
  const panel = document.createElement("div");
  panel.className = "bar-size";
  const grid = panel.appendChild(document.createElement("div"));
  grid.className = "bar-size-grid";
  grid.role = "group";
  grid.ariaLabel = options.label;
  grid.style.gridTemplateColumns = `repeat(${options.columns}, auto)`;
  const size = panel.appendChild(document.createElement("div"));
  size.className = "bar-size-text";
  const cells: HTMLButtonElement[] = [];
  const light = (columns: number, rows: number) => {
    for (const [index, cell] of cells.entries()) {
      const lit = index % options.columns < columns && Math.floor(index / options.columns) < rows;
      cell.toggleAttribute("data-lit", lit);
    }
    size.textContent = columns > 0 ? `${columns} × ${rows}` : options.label;
  };
  for (let row = 1; row <= options.rows; row++) {
    for (let column = 1; column <= options.columns; column++) {
      const cell = grid.appendChild(document.createElement("button"));
      cell.type = "button";
      cell.className = "bar-size-cell";
      cell.ariaLabel = `${column} × ${row}`;
      cell.addEventListener("pointerenter", () => light(column, row));
      cell.addEventListener("focus", () => light(column, row));
      cell.addEventListener("click", () => {
        closePopover();
        options.pick(column, row);
      });
      cells.push(cell);
    }
  }
  grid.addEventListener("pointerleave", () => light(0, 0));
  grid.addEventListener("keydown", (event) => {
    if (composingKey(event)) return;
    const at = cells.indexOf(document.activeElement as HTMLButtonElement);
    const column = at % options.columns;
    const steps: Record<string, number> = {
      ArrowRight: column < options.columns - 1 ? 1 : 0,
      ArrowLeft: column > 0 ? -1 : 0,
      ArrowDown: options.columns,
      ArrowUp: -options.columns,
    };
    const step = steps[event.key];
    if (at < 0 || step === undefined) return;
    event.preventDefault();
    cells[at + step]?.focus();
  });
  light(0, 0);
  return panel;
}

export function fieldPanel(
  label: string,
  value: string,
  take: (text: string) => string | undefined,
): HTMLElement {
  const field = document.createElement("input");
  field.className = "bar-field";
  field.ariaLabel = label;
  field.value = value;
  field.enterKeyHint = "done";
  field.spellcheck = false;
  const panel = panelOf([[label, field]]);
  const note = document.createElement("div");
  note.className = "bar-panel-note";
  note.role = "alert";
  panel.append(note);
  field.addEventListener("input", () => {
    if (!note.textContent) return;
    field.ariaInvalid = null;
    note.textContent = "";
    reposition();
  });
  field.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || composingKey(event)) return;
    event.preventDefault();
    const error = take(field.value.trim());
    if (error) {
      field.ariaInvalid = "true";
      note.textContent = error;
      reposition();
    }
  });
  return panel;
}

export type PanelRow = readonly [name: string, control: HTMLElement];

export function panelOf(rows: readonly PanelRow[], foot?: HTMLElement): HTMLElement {
  const panel = document.createElement("div");
  const grid = panel.appendChild(document.createElement("div"));
  grid.className = "bar-panel-rows";
  for (const [name, control] of rows) {
    const label = grid.appendChild(document.createElement("span"));
    label.className = "bar-panel-name";
    label.textContent = name;
    grid.append(control);
  }
  if (foot) panel.append(foot);
  return panel;
}

export function footOf(
  keys: readonly { label: string; icon: IconNode; enabled?: boolean; press(): void }[],
): HTMLElement {
  const foot = document.createElement("div");
  foot.className = "bar-panel-foot";
  for (const key of keys) {
    const button = foot.appendChild(document.createElement("button"));
    button.type = "button";
    button.className = "bar-panel-key";
    button.disabled = key.enabled === false;
    button.append(icon(key.icon), key.label);
    button.addEventListener("click", () => {
      closePopover();
      key.press();
    });
  }
  return foot;
}
