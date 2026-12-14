import type { Color, Paper } from "@notes/contract";
import { say } from "@notes/words";
import { button, type IconName, icon, iconButton, label, make } from "./dom";
import type { Nib } from "./ink";
import {
  type Choice,
  COLORS,
  DEFAULT_PRESETS,
  type Drawing,
  FIRST,
  type Mode,
  nibOf,
  type PaperKind,
  type ShapeKind,
  WIDTHS,
} from "./pens";

export interface PenSettings {
  readonly label: string;
  open(): void;
}

interface Hooks {
  readonly penSettings?: PenSettings | undefined;
  changed(): void;
  painted(color: Color | undefined): boolean;
  paperChanged(paper: PaperKind): void;
  undo(): void;
  redo(): void;
}

const MODES: readonly Mode[] = ["pen", "fineliner", "marker", "shape", "eraser", "lasso"];
const SHAPES: readonly ShapeKind[] = ["line", "arrow", "rect", "circle"];
const PAPERS: readonly PaperKind[] = [undefined, "dots", "ruled", "grid"];

function shapeIcon(shape: ShapeKind): IconName {
  switch (shape) {
    case "line":
      return "shapeLine";
    case "arrow":
      return "shapeArrow";
    case "rect":
      return "shapeRect";
    case "circle":
      return "shapeCircle";
  }
}

function shapeName(shape: ShapeKind): string {
  switch (shape) {
    case "line":
      return say("Line");
    case "arrow":
      return say("Arrow");
    case "rect":
      return say("Rectangle");
    case "circle":
      return say("Circle");
  }
}

function paperName(paper: PaperKind): string {
  switch (paper) {
    case undefined:
      return say("Blank");
    case "dots":
      return say("Dot grid");
    case "ruled":
      return say("Ruled");
    case "grid":
      return say("Square grid");
  }
}

function modeIcon(mode: Mode, shape: ShapeKind): IconName {
  switch (mode) {
    case "pen":
      return "pen";
    case "fineliner":
      return "fineliner";
    case "marker":
      return "marker";
    case "shape":
      return shapeIcon(shape);
    case "eraser":
      return "eraser";
    case "lasso":
      return "lasso";
  }
}

function modeName(mode: Mode, shape: ShapeKind): string {
  switch (mode) {
    case "pen":
      return say("Pen");
    case "fineliner":
      return say("Fineliner");
    case "marker":
      return say("Marker");
    case "shape":
      return shapeName(shape);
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
  return [say("Fine"), say("Thin"), say("Medium"), say("Thick"), say("Bold")][at] ?? "";
}

function paint(element: HTMLElement, drawing: Drawing, color: Color | undefined): void {
  element.dataset.tool = drawing === "marker" ? "marker" : "pen";
  if (color) element.dataset.color = color;
  else delete element.dataset.color;
}

export class Toolbox {
  readonly root = make("div", "tools");
  readonly choices = make("div", "choices");
  readonly shapePopover = make("div", "popover shape-popover");
  readonly paperPopover = make("div", "popover paper-popover");

  private mode: Mode = "pen";
  private activeShape: ShapeKind = "line";
  private activePaper: PaperKind = undefined;
  private activePreset = 0;
  private readonly presets: Choice[] = DEFAULT_PRESETS.map((p) => ({ ...p }));
  private readonly picks: Record<Drawing, Choice> = {
    pen: { ...FIRST.pen },
    fineliner: { ...FIRST.fineliner },
    marker: { ...FIRST.marker },
  };
  private readonly keys = new Map<Mode, HTMLButtonElement>();
  private readonly presetButtons: HTMLButtonElement[] = [];
  private readonly presetDots: HTMLSpanElement[] = [];
  private readonly paperBtn = iconButton("tool paper-btn", "paperGrid", say("Paper template"));
  private readonly undoKey = iconButton("tool", "undo", say("Undo"));
  private readonly redoKey = iconButton("tool", "redo", say("Redo"));
  private readonly collapseBtn = iconButton(
    "tool collapse-btn",
    "collapse",
    say("Collapse toolbar"),
  );
  private readonly expandBtn = iconButton("tool expand-btn", "pen", say("Show drawing tools"));
  private readonly body = make("div", "tools-body");
  private readonly hooks: Hooks;
  private wereOpen = false;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.hidden = true;
    this.root.setAttribute("role", "toolbar");
    this.root.setAttribute("aria-label", say("Pens"));

    this.choices.id = "nib-choices";
    this.choices.popover = "auto";
    this.choices.setAttribute("role", "dialog");
    this.choices.setAttribute("aria-label", say("Color and width"));
    this.choices.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") this.drawChoices();
    });

    this.shapePopover.id = "shape-choices";
    this.shapePopover.popover = "auto";
    this.shapePopover.setAttribute("role", "dialog");
    this.shapePopover.setAttribute("aria-label", say("Shape"));
    this.shapePopover.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") this.drawShapePopover();
    });

    this.paperPopover.id = "paper-choices";
    this.paperPopover.popover = "auto";
    this.paperPopover.setAttribute("role", "dialog");
    this.paperPopover.setAttribute("aria-label", say("Paper template"));
    this.paperPopover.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") this.drawPaperPopover();
    });
    this.paperBtn.setAttribute("popovertarget", this.paperPopover.id);

    for (const mode of MODES) {
      const key = iconButton(
        mode === "shape" ? "tool shape-tool" : "tool",
        modeIcon(mode, this.activeShape),
        modeName(mode, this.activeShape),
      );
      key.addEventListener("pointerdown", () => {
        this.wereOpen =
          mode === "shape"
            ? this.shapePopover.matches(":popover-open")
            : this.choices.matches(":popover-open");
      });
      key.addEventListener("click", () => {
        this.pick(mode);
        this.wereOpen = false;
      });
      this.keys.set(mode, key);
      this.body.append(key);
    }

    const settings = hooks.penSettings;
    if (settings) {
      const key = button("tool pen-settings", settings.label);
      key.setAttribute("aria-haspopup", "dialog");
      key.addEventListener("click", () => settings.open());
      this.body.append(key);
    }
    this.body.append(make("span", "sep"));

    for (let i = 0; i < this.presets.length; i += 1) {
      const btn = button("nib preset-nib");
      const dot = make("span", "dot");
      btn.append(dot);
      label(btn, say("Pen preset {index}", { index: i + 1 }));
      btn.addEventListener("pointerdown", () => {
        this.wereOpen = this.choices.matches(":popover-open");
      });
      btn.addEventListener("click", () => {
        this.pickPreset(i);
        this.wereOpen = false;
      });
      this.presetButtons.push(btn);
      this.presetDots.push(dot);
      this.body.append(btn);
    }

    this.body.append(
      make("span", "sep"),
      this.paperBtn,
      make("span", "sep"),
      this.undoKey,
      this.redoKey,
    );

    this.undoKey.addEventListener("click", () => hooks.undo());
    this.redoKey.addEventListener("click", () => hooks.redo());
    this.collapseBtn.addEventListener("click", () => this.setCollapsed(true));
    this.expandBtn.addEventListener("click", () => this.setCollapsed(false));
    this.expandBtn.hidden = true;

    this.root.append(this.body, this.collapseBtn, this.expandBtn);
    this.draw();
  }

  get doing(): Mode {
    return this.mode;
  }

  get shape(): ShapeKind {
    return this.activeShape;
  }

  get paper(): PaperKind {
    return this.activePaper;
  }

  get pen(): Nib {
    const drawing = this.drawing();
    const choice =
      drawing === "marker"
        ? this.picks.marker
        : (this.presets[this.activePreset] ?? this.picks[drawing]);
    return nibOf(drawing, choice);
  }

  setPaper(paper: Paper | undefined): void {
    this.activePaper = paper;
    this.paperBtn.classList.toggle("active", paper !== undefined);
    if (this.paperPopover.matches(":popover-open")) this.drawPaperPopover();
  }

  show(): void {
    this.root.hidden = false;
  }

  hide(): void {
    for (const p of [this.choices, this.shapePopover, this.paperPopover]) {
      if (p.matches(":popover-open")) p.hidePopover();
    }
    this.root.hidden = true;
  }

  get shown(): boolean {
    return !this.root.hidden;
  }

  history(undo: boolean, redo: boolean): void {
    this.undoKey.disabled = !undo;
    this.redoKey.disabled = !redo;
  }

  private setCollapsed(collapsed: boolean): void {
    this.root.classList.toggle("is-collapsed", collapsed);
    const focused = this.root.contains(document.activeElement);
    this.body.hidden = collapsed;
    this.collapseBtn.hidden = collapsed;
    this.expandBtn.hidden = !collapsed;
    if (focused) (collapsed ? this.expandBtn : this.collapseBtn).focus({ preventScroll: true });
  }

  private pick(mode: Mode): void {
    if (mode === "shape") {
      if (this.mode === "shape") {
        if (this.shapePopover.matches(":popover-open")) this.shapePopover.hidePopover();
        else if (!this.wereOpen) this.shapePopover.showPopover();
        return;
      }
      this.mode = "shape";
      this.draw();
      this.hooks.changed();
      return;
    }
    if (mode === this.mode && mode !== "eraser" && mode !== "lasso") {
      if (this.choices.matches(":popover-open")) this.choices.hidePopover();
      else if (!this.wereOpen) this.choices.showPopover();
      return;
    }
    this.mode = mode;
    this.draw();
    this.hooks.changed();
  }

  private pickPreset(index: number): void {
    const wasPenLike = this.mode === "pen" || this.mode === "fineliner" || this.mode === "shape";
    if (wasPenLike && index === this.activePreset) {
      if (this.choices.matches(":popover-open")) this.choices.hidePopover();
      else if (!this.wereOpen) this.choices.showPopover();
      return;
    }
    this.activePreset = index;
    if (!wasPenLike) this.mode = "pen";
    this.draw();
    this.hooks.changed();
  }

  private drawing(): Drawing {
    if (this.mode === "marker") return "marker";
    if (this.mode === "fineliner") return "fineliner";
    return "pen";
  }

  private draw(): void {
    for (const [mode, key] of this.keys) {
      key.setAttribute("aria-pressed", String(mode === this.mode));
      if (mode === "shape") {
        key.replaceChildren(icon(shapeIcon(this.activeShape)));
        label(key, shapeName(this.activeShape));
      }
    }
    const isMarker = this.mode === "marker";
    this.presets.forEach((preset, i) => {
      const btn = this.presetButtons[i];
      const dot = this.presetDots[i];
      if (!btn || !dot) return;
      const active =
        !isMarker &&
        i === this.activePreset &&
        (this.mode === "pen" || this.mode === "fineliner" || this.mode === "shape");
      btn.setAttribute("aria-pressed", String(active));
      paint(dot, "pen", preset.color);
      const widths = WIDTHS.pen;
      const idx = Math.max(
        0,
        widths.findIndex((w) => w >= preset.width),
      );
      dot.dataset.width = String(Math.min(4, idx));
    });
    this.paperBtn.classList.toggle("active", this.activePaper !== undefined);
  }

  private drawShapePopover(): void {
    const row = make("div", "shape-row");
    for (const shape of SHAPES) {
      const btn = iconButton("tool", shapeIcon(shape), shapeName(shape));
      btn.setAttribute("aria-pressed", String(shape === this.activeShape));
      btn.addEventListener("click", () => {
        this.activeShape = shape;
        this.mode = "shape";
        this.shapePopover.hidePopover();
        this.draw();
        this.hooks.changed();
      });
      row.append(btn);
    }
    this.shapePopover.replaceChildren(make("div", "pop-heading", say("Shape")), row);
  }

  private drawPaperPopover(): void {
    const list = make("div", "paper-grid-list");
    for (const paper of PAPERS) {
      const btn = button("pill", paperName(paper));
      btn.setAttribute("aria-pressed", String(paper === this.activePaper));
      btn.addEventListener("click", () => {
        this.activePaper = paper;
        this.paperPopover.hidePopover();
        this.draw();
        this.hooks.paperChanged(paper);
      });
      list.append(btn);
    }
    this.paperPopover.replaceChildren(make("div", "pop-heading", say("Paper template")), list);
  }

  private drawChoices(): void {
    const drawing = this.drawing();
    const picked =
      drawing === "marker"
        ? this.picks.marker
        : (this.presets[this.activePreset] ?? this.picks[drawing]);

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
        if (!this.hooks.painted(color)) this.choose(drawing, { ...picked, color });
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
        this.choose(drawing, { ...picked, width });
        this.choices.hidePopover();
      });
      widths.append(key);
    });
    this.choices.replaceChildren(colors, widths);
  }

  private choose(drawing: Drawing, choice: Choice): void {
    if (drawing === "marker") {
      this.picks.marker = choice;
    } else {
      this.presets[this.activePreset] = choice;
      this.picks[drawing] = choice;
    }
    this.draw();
    this.hooks.changed();
  }
}
