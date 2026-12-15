import type { Color, Paper, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { button, icon, iconButton, label, make, pickerHeading } from "./dom";
import type { Nib } from "./ink";
import {
  type Choice,
  DEFAULT_PRESETS,
  type Drawing,
  ERASERS,
  MARKER_COLORS,
  MARKER_PRESETS,
  type Mode,
  nibOf,
  type PaperKind,
  PEN_COLORS,
  type ShapeKind,
  WIDTHS,
} from "./pens";

interface Hooks {
  readonly artwork: HTMLButtonElement;
  changed(): void;
  selection(): readonly Stroke[];
  painted(color: Color | undefined): boolean;
  paperChanged(paper: PaperKind): void;
  undo(): void;
  redo(): void;
}

const MODES: readonly Mode[] = ["pen", "fineliner", "marker", "shape", "eraser", "lasso"];
const SHAPES = [
  { kind: "line", icon: "shapeLine", name: () => say("Line") },
  { kind: "arrow", icon: "shapeArrow", name: () => say("Arrow") },
  { kind: "rect", icon: "shapeRect", name: () => say("Rectangle") },
  { kind: "circle", icon: "shapeCircle", name: () => say("Circle") },
  { kind: "triangle", icon: "shapeTriangle", name: () => say("Triangle") },
  { kind: "diamond", icon: "shapeDiamond", name: () => say("Diamond") },
] as const;
const PAPERS: readonly PaperKind[] = [
  undefined,
  "ruled",
  "thin",
  "narrow",
  "wide",
  "dotted",
  "dots",
  "grid",
  "graph",
  "cornell",
  "music",
  "calendar",
];

function paperName(paper: PaperKind): string {
  switch (paper) {
    case undefined:
      return say("Blank");
    case "dots":
      return say("Dot grid");
    case "ruled":
      return say("Ruled");
    case "thin":
      return say("Thin lines");
    case "narrow":
      return say("Narrow lines");
    case "wide":
      return say("Wide lines");
    case "dotted":
      return say("Dotted lines");
    case "grid":
      return say("Square grid");
    case "graph":
      return say("Small grid");
    case "cornell":
      return say("Cornell");
    case "music":
      return say("Music");
    case "calendar":
      return say("Calendar");
  }
}

function modeName(mode: Exclude<Mode, "shape">): string {
  switch (mode) {
    case "pen":
      return say("Pen");
    case "fineliner":
      return say("Fineliner");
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
  return [say("Fine"), say("Thin"), say("Medium"), say("Thick"), say("Bold")][at] ?? "";
}

function paint(element: HTMLElement, drawing: Drawing, color: Color | undefined): void {
  element.dataset.tool = drawing === "marker" ? "marker" : "pen";
  if (color) element.dataset.color = color;
  else delete element.dataset.color;
}

function picker(key: HTMLButtonElement, menu: HTMLElement | undefined): void {
  if (menu) key.setAttribute("popovertarget", menu.id);
  else key.removeAttribute("popovertarget");
}

export class Toolbox {
  readonly root = make("div", "tools");
  readonly toggle = button("tool tools-toggle");
  readonly choices = make("div", "choices");
  readonly shapePopover = make("div", "popover shape-popover");
  readonly paperPopover = make("div", "popover paper-popover");

  private mode: Mode = "pen";
  private activeShape: (typeof SHAPES)[number] = SHAPES[0];
  private activePaper: PaperKind = undefined;
  private readonly pens = { active: 0, presets: [...DEFAULT_PRESETS] };
  private readonly markers = { active: 0, presets: [...MARKER_PRESETS] };
  private beforeEraser: Mode = "pen";
  private eraser = 1;
  private once = false;
  private readonly keys = new Map<Mode, HTMLButtonElement>();
  private readonly presets: { btn: HTMLButtonElement; dot: HTMLSpanElement }[] = [];
  private readonly adjust = iconButton("tool", "adjust", say("Color and width"));
  private readonly sizes: HTMLButtonElement[] = [];
  private readonly returnKey = iconButton(
    "tool erase-once",
    "returnOnce",
    say("Return to previous tool after erasing"),
  );
  private readonly paperBtn = iconButton("tool paper-btn", "paperGrid", say("Paper template"));
  private readonly undoKey = iconButton("tool", "undo", say("Undo"));
  private readonly redoKey = iconButton("tool", "redo", say("Redo"));
  private readonly body = make("div", "tools-body");
  private readonly hooks: Hooks;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.hidden = true;
    this.toggle.hidden = true;
    this.root.setAttribute("role", "toolbar");
    this.root.setAttribute("aria-label", say("Pens"));

    this.choices.id = "nib-choices";
    this.choices.popover = "auto";
    this.choices.setAttribute("role", "dialog");
    picker(this.adjust, this.choices);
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
      const key =
        mode === "shape"
          ? iconButton("tool shape-tool", this.activeShape.icon, this.activeShape.name())
          : iconButton("tool", mode, modeName(mode));
      key.addEventListener("click", (event) => {
        if (mode === this.mode) {
          if (mode === "eraser") this.select(this.beforeEraser);
          return;
        }
        event.preventDefault();
        this.select(mode);
      });
      this.keys.set(mode, key);
      this.body.append(key);
    }

    this.body.append(make("span", "sep"), this.adjust, this.returnKey);

    for (let i = 0; i < this.pens.presets.length; i += 1) {
      const btn = button("nib preset-nib");
      const dot = make("span", "dot");
      btn.append(dot);
      btn.addEventListener("click", (event) => {
        if (btn.hasAttribute("popovertarget")) return;
        event.preventDefault();
        if (this.mode === "lasso" && this.hooks.painted(this.bank.presets[i]?.color)) return;
        this.bank.active = i;
        this.select(this.mode === "lasso" ? "pen" : this.mode);
      });
      this.presets.push({ btn, dot });
      this.body.append(btn);
    }
    const names = [say("Small eraser"), say("Medium eraser"), say("Large eraser")];
    ERASERS.forEach((radius, index) => {
      const key = button("tool eraser-size");
      label(key, names[index]!);
      key.style.setProperty("--diameter", `${Math.round(8 + radius)}px`);
      key.addEventListener("click", () => {
        this.eraser = index;
        this.draw();
        this.hooks.changed();
      });
      this.sizes.push(key);
      this.body.append(key);
    });
    this.returnKey.append(make("span", "", say("Once")));
    this.returnKey.addEventListener("click", () => {
      this.once = !this.once;
      this.returnKey.setAttribute("aria-pressed", String(this.once));
    });
    this.body.append(make("span", "sep"), this.paperBtn);
    this.body.append(hooks.artwork);
    this.body.append(make("span", "sep"), this.undoKey, this.redoKey);

    this.undoKey.addEventListener("click", () => hooks.undo());
    this.redoKey.addEventListener("click", () => hooks.redo());
    this.body.id = "drawing-tools";
    this.toggle.setAttribute("aria-controls", this.body.id);
    this.toggle.append(icon("pen"), icon("chevronDown"));
    this.toggle.addEventListener("click", () => this.setCollapsed(!this.body.hidden));
    this.setCollapsed(false);
    this.root.append(this.body, this.toggle);
    this.draw();
  }

  get doing(): Mode {
    return this.mode;
  }

  get shape(): ShapeKind {
    return this.activeShape.kind;
  }

  get eraserRadius(): number {
    return ERASERS[this.eraser]!;
  }

  erased(): void {
    if (this.mode === "eraser" && this.once) this.select(this.beforeEraser);
  }

  get pen(): Nib {
    return nibOf(this.drawing(), this.bank.presets[this.bank.active]!);
  }

  setPaper(paper: Paper | undefined): void {
    if (paper === this.activePaper) return;
    this.activePaper = paper;
    this.paperBtn.classList.toggle("active", paper !== undefined);
    if (this.paperPopover.matches(":popover-open")) this.drawPaperPopover();
  }

  show(): void {
    this.root.hidden = false;
    this.toggle.hidden = false;
  }

  expand(): void {
    this.show();
    this.setCollapsed(false);
  }

  hide(): void {
    for (const p of [this.choices, this.shapePopover, this.paperPopover]) {
      if (p.matches(":popover-open")) p.hidePopover();
    }
    this.root.hidden = true;
    this.toggle.hidden = true;
  }

  history(undo: boolean, redo: boolean): void {
    this.undoKey.disabled = !undo;
    this.redoKey.disabled = !redo;
  }

  private setCollapsed(collapsed: boolean): void {
    this.root.classList.toggle("is-collapsed", collapsed);
    this.body.hidden = collapsed;
    this.toggle.setAttribute("aria-expanded", String(!collapsed));
    label(this.toggle, collapsed ? say("Show drawing tools") : say("Collapse toolbar"));
  }

  private select(mode: Mode): void {
    if (mode === "eraser" && this.mode !== "eraser") this.beforeEraser = this.mode;
    this.mode = mode;
    this.draw();
    this.hooks.changed();
  }

  private get bank() {
    return this.mode === "marker" ? this.markers : this.pens;
  }

  private drawing(): Drawing {
    if (this.mode === "marker") return "marker";
    if (this.mode === "fineliner") return "fineliner";
    return "pen";
  }

  private draw(): void {
    for (const [mode, key] of this.keys) {
      const active = mode === this.mode;
      key.setAttribute("aria-pressed", String(active));
      if (mode === "shape") {
        picker(key, active ? this.shapePopover : undefined);
      } else if (mode !== "eraser" && mode !== "lasso") {
        picker(key, active ? this.choices : undefined);
      }
    }
    const erasing = this.mode === "eraser";
    this.sizes.forEach((key, at) => {
      key.hidden = !erasing;
      key.setAttribute("aria-pressed", String(this.eraser === at));
    });
    this.returnKey.hidden = !erasing;
    this.returnKey.setAttribute("aria-pressed", String(this.once));
    this.adjust.hidden = erasing;
    const style = this.mode === "lasso" ? say("Color") : say("Color and width");
    label(this.adjust, style);
    this.choices.setAttribute("aria-label", style);
    this.presets.forEach(({ btn, dot }, i) => {
      const preset = this.bank.presets[i]!;
      btn.hidden = erasing;
      const active = !erasing && this.mode !== "lasso" && i === this.bank.active;
      label(
        btn,
        this.mode === "marker"
          ? say("Marker preset {index}", { index: i + 1 })
          : say("Pen preset {index}", { index: i + 1 }),
      );
      btn.setAttribute("aria-pressed", String(active));
      picker(btn, active ? this.choices : undefined);
      paint(dot, this.drawing(), preset.color);
      dot.dataset.width = String(preset.step);
    });
  }

  private drawShapePopover(): void {
    const row = make("div", "shape-row");
    for (const shape of SHAPES) {
      const btn = iconButton("tool shape-choice", shape.icon, shape.name());
      btn.append(make("span", "", btn.title));
      btn.setAttribute("aria-pressed", String(shape === this.activeShape));
      btn.addEventListener("click", () => {
        this.activeShape = shape;
        const key = this.keys.get("shape")!;
        key.replaceChildren(icon(shape.icon));
        label(key, btn.title);
        this.shapePopover.hidePopover();
        this.select("shape");
      });
      row.append(btn);
    }
    this.shapePopover.replaceChildren(pickerHeading(this.shapePopover), row);
  }

  private drawPaperPopover(): void {
    const list = make("div", "paper-grid-list");
    for (const paper of PAPERS) {
      const btn = button("paper-choice");
      const sample = make("span", "paper-sample");
      sample.dataset.template = paper ?? "blank";
      sample.setAttribute("aria-hidden", "true");
      btn.append(sample, make("span", "", paperName(paper)));
      btn.setAttribute("aria-pressed", String(paper === this.activePaper));
      btn.addEventListener("click", () => {
        this.paperPopover.hidePopover();
        this.hooks.paperChanged(paper);
      });
      list.append(btn);
    }
    this.paperPopover.replaceChildren(pickerHeading(this.paperPopover), list);
  }

  private drawChoices(): void {
    const selected = this.mode === "lasso" ? this.hooks.selection() : [];
    const drawing =
      selected.length && selected.every((stroke) => stroke.tool === "marker")
        ? "marker"
        : this.drawing();
    const picked = this.bank.presets[this.bank.active]!;

    const colors = make("div", "swatches");
    colors.setAttribute("role", "radiogroup");
    colors.setAttribute("aria-label", say("Color"));
    for (const color of drawing === "marker" ? MARKER_COLORS : PEN_COLORS) {
      const key = button("swatch");
      paint(key, drawing, color);
      key.setAttribute("role", "radio");
      const active = selected.length
        ? selected.every((stroke) => stroke.color === color)
        : color === picked.color;
      key.setAttribute("aria-checked", String(active));
      label(key, colorName(color));
      key.addEventListener("click", () => {
        if (!this.hooks.painted(color)) this.choose({ ...picked, color });
        this.choices.hidePopover();
      });
      colors.append(key);
    }

    this.choices.replaceChildren(pickerHeading(this.choices), colors);
    if (this.mode === "lasso") return;
    const widths = make("div", "widths");
    widths.setAttribute("role", "radiogroup");
    widths.setAttribute("aria-label", say("Width"));
    WIDTHS[drawing].forEach((_, at) => {
      const key = button("width");
      paint(key, drawing, picked.color);
      key.dataset.width = String(at);
      key.setAttribute("role", "radio");
      key.setAttribute("aria-checked", String(at === picked.step));
      label(key, widthName(at));
      key.addEventListener("click", () => {
        this.choose({ ...picked, step: at });
        this.choices.hidePopover();
      });
      widths.append(key);
    });
    this.choices.append(widths);
  }

  private choose(choice: Choice): void {
    this.bank.presets[this.bank.active] = choice;
    this.select(this.mode === "lasso" ? "pen" : this.mode);
  }
}
