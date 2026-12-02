// The pencil's toolbox: the pen, the marker, the eraser and the lasso, the color and width of the pen in hand, and
// undo and redo. It shows once a pencil has come near the page.

import type { Color } from "@notes/contract";
import { say } from "@notes/words";
import { button, iconButton, label, make } from "./dom";
import type { Nib } from "./ink";
import { type Choice, COLORS, type Drawing, FIRST, type Mode, nibOf, WIDTHS } from "./pens";

interface Hooks {
  /** The pencil does something else now. */
  changed(): void;
  /** A color was picked. Returns whether it went to strokes that the lasso chose rather than to the pen. */
  painted(color: Color | undefined): boolean;
  undo(): void;
  redo(): void;
}

const MODES: readonly Mode[] = ["pen", "marker", "eraser", "lasso"];

function modeName(mode: Mode): string {
  switch (mode) {
    case "pen":
      return say("Pen");
    case "marker":
      return say("Marker");
    case "eraser":
      return say("Eraser");
    case "lasso":
      return say("Lasso");
  }
}

function colorName(color: Color | undefined): string {
  switch (color) {
    case undefined:
      return say("Ink");
    case "blue":
      return say("Blue");
    case "red":
      return say("Red");
    case "green":
      return say("Green");
    case "orange":
      return say("Orange");
    case "purple":
      return say("Purple");
    case "yellow":
      return say("Yellow");
  }
}

function widthName(at: number): string {
  return [say("Thin"), say("Medium"), say("Thick")][at] ?? "";
}

function paint(element: HTMLElement, drawing: Drawing, color: Color | undefined): void {
  element.dataset.tool = drawing;
  if (color) element.dataset.color = color;
  else delete element.dataset.color;
}

export class Toolbox {
  readonly root = make("div", "tools");
  /** The colors and widths of the pen in hand, which opens above the toolbox. */
  readonly choices = make("div", "choices");
  private mode: Mode = "pen";
  private readonly picks: Record<Drawing, Choice> = { ...FIRST };
  private readonly keys = new Map<Mode, HTMLButtonElement>();
  private readonly nib = button("nib");
  private readonly dot = make("span", "dot");
  private readonly undoKey = iconButton("tool", "undo", say("Undo"));
  private readonly redoKey = iconButton("tool", "redo", say("Redo"));
  private readonly hooks: Hooks;
  /** Whether the colors and widths were open when a key was pressed, as the press itself closes them. */
  private wereOpen = false;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.hidden = true;
    this.root.setAttribute("role", "toolbar");
    this.root.setAttribute("aria-label", say("Pens"));
    for (const mode of MODES) {
      const key = iconButton("tool", mode, modeName(mode));
      key.addEventListener("pointerdown", () => {
        this.wereOpen = this.choices.matches(":popover-open");
      });
      key.addEventListener("click", () => {
        this.pick(mode);
        this.wereOpen = false;
      });
      this.keys.set(mode, key);
      this.root.append(key);
    }
    this.choices.id = "nib-choices";
    this.choices.popover = "auto";
    this.choices.setAttribute("role", "dialog");
    this.choices.setAttribute("aria-label", say("Color and width"));
    // Drawn only as they open, since drawing them as they close would take the focus from the key that opened them.
    this.choices.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") this.drawChoices();
    });
    this.nib.append(this.dot);
    this.nib.setAttribute("popovertarget", this.choices.id);
    label(this.nib, say("Color and width"));
    this.undoKey.addEventListener("click", () => hooks.undo());
    this.redoKey.addEventListener("click", () => hooks.redo());
    this.root.append(
      make("span", "sep"),
      this.nib,
      make("span", "sep"),
      this.undoKey,
      this.redoKey,
    );
    this.draw();
  }

  /** What the pencil does now. */
  get doing(): Mode {
    return this.mode;
  }

  /** What the pencil draws with next: the marker while it is in hand, else the pen. */
  get pen(): Nib {
    return nibOf(this.drawing(), this.picks[this.drawing()]);
  }

  /** Shows the toolbox, from the first time a pencil comes near the page. */
  show(): void {
    this.root.hidden = false;
  }

  history(undo: boolean, redo: boolean): void {
    this.undoKey.disabled = !undo;
    this.redoKey.disabled = !redo;
  }

  /** Picks a mode. Picking the pen or the marker that is already in hand opens or closes its colors and widths. */
  private pick(mode: Mode): void {
    if (mode === this.mode && mode !== "eraser" && mode !== "lasso") {
      if (this.choices.matches(":popover-open")) this.choices.hidePopover();
      else if (!this.wereOpen) this.choices.showPopover();
      return;
    }
    this.mode = mode;
    this.draw();
    this.hooks.changed();
  }

  private drawing(): Drawing {
    return this.mode === "marker" ? "marker" : "pen";
  }

  private draw(): void {
    for (const [mode, key] of this.keys)
      key.setAttribute("aria-pressed", String(mode === this.mode));
    const drawing = this.drawing();
    const { color, width } = this.picks[drawing];
    paint(this.dot, drawing, color);
    this.dot.dataset.width = String(Math.max(0, WIDTHS[drawing].indexOf(width)));
  }

  private drawChoices(): void {
    const drawing = this.drawing();
    const picked = this.picks[drawing];
    const colors = make("div", "swatches");
    colors.setAttribute("role", "radiogroup");
    colors.setAttribute("aria-label", say("Color"));
    for (const color of COLORS[drawing]) {
      const key = button("swatch");
      paint(key, drawing, color);
      key.setAttribute("role", "radio");
      key.setAttribute("aria-checked", String(color === picked.color));
      label(key, colorName(color));
      key.addEventListener("click", () => {
        if (!this.hooks.painted(color)) this.choose(drawing, { ...this.picks[drawing], color });
        this.choices.hidePopover();
      });
      colors.append(key);
    }
    const widths = make("div", "widths");
    widths.setAttribute("role", "radiogroup");
    widths.setAttribute("aria-label", say("Width"));
    WIDTHS[drawing].forEach((width, at) => {
      const key = button("width");
      paint(key, drawing, picked.color);
      key.dataset.width = String(at);
      key.setAttribute("role", "radio");
      key.setAttribute("aria-checked", String(width === picked.width));
      label(key, widthName(at));
      key.addEventListener("click", () => {
        this.choose(drawing, { ...this.picks[drawing], width });
        this.choices.hidePopover();
      });
      widths.append(key);
    });
    this.choices.replaceChildren(colors, widths);
  }

  private choose(drawing: Drawing, choice: Choice): void {
    this.picks[drawing] = choice;
    if (this.mode !== drawing) this.mode = drawing;
    this.draw();
    this.hooks.changed();
  }
}
