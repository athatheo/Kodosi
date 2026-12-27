import type { Eraser, Paper, Pen, Side, Tip, Tools, Width } from "@notes/contract";
import { say } from "@notes/words";
import { choice, choices, colorName, onOff, paint, swatches } from "../choices";
import {
  button,
  hint,
  isOpen,
  label,
  make,
  pickerHeading,
  popover,
  toolButton,
  trackPointer,
} from "../dom";
import { type Point, pack, preview, WIDE } from "../ink/ink";
import {
  ERASERS,
  type InHand,
  nibOf,
  type ShapeKind,
  TOOLS,
  WIDTHS,
  withColor,
  withTip,
} from "../ink/pens";
import { type GlyphName, glyph } from "../signs";

type Kept = Omit<Tools, "sketch" | "folded">;
type Doing = "pen" | "eraser" | "lasso" | "shape";

interface Hooks {
  /** Something else is in hand, or lies ready in another way. */
  changed(): void;
  /** The paper of the page in front. */
  paper(): Paper;
  paperChanged(paper: Paper): void;
  /** Whether a finger draws, where one can. */
  finger(): boolean | undefined;
  drawWithFinger(on: boolean): void;
  /** Whether the pens stand beside the page. In a small window they lie above it. */
  beside(): boolean;
}

const SVG = "http://www.w3.org/2000/svg";
const TIPS: readonly Tip[] = ["pen", "fineliner", "marker"];
const SHAPES: readonly ShapeKind[] = ["line", "arrow", "rect", "circle", "triangle", "diamond"];
const PAPERS: readonly Paper[] = [
  "blank",
  "dots",
  "ruled",
  "grid",
  "thin",
  "narrow",
  "wide",
  "dotted",
  "graph",
  "cornell",
  "music",
  "calendar",
];

/** Where a person tries a pen, a page is that much smaller than on the paper. */
const CLOSER = 3.4;
const TRIAL_HEIGHT = 148;

/** A line of a hand that tries a pen, pressed hardest in its middle. A broad one waves less, or it would be cut. */
function trialOf(width: number, pressed: boolean): Point[] {
  const middle = TRIAL_HEIGHT / 2;
  const edge = width / 2 + 4;
  const wave = Math.max(0, Math.min(36, middle - edge));
  const start = Math.max(60, edge);
  return Array.from({ length: 25 }, (_, at) => ({
    x: start + ((WIDE - 2 * start) * at) / 24,
    y: middle - wave * Math.sin((2.7 * Math.PI * at) / 24),
    p: pressed ? 0.3 + 0.35 * Math.sin((Math.PI * at) / 24) : 0,
  }));
}

function tipName(tip: Tip): string {
  switch (tip) {
    case "pen":
      return say("Pen");
    case "fineliner":
      return say("Fineliner");
    case "marker":
      return say("Marker");
  }
}

function widthName(width: Width): string {
  switch (width) {
    case "fine":
      return say("Fine");
    case "thin":
      return say("Thin");
    case "medium":
      return say("Medium");
    case "thick":
      return say("Thick");
    case "bold":
      return say("Bold");
  }
}

function eraserName(eraser: Eraser): string {
  switch (eraser) {
    case "small":
      return say("Small eraser");
    case "medium":
      return say("Medium eraser");
    case "large":
      return say("Large eraser");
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
    case "triangle":
      return say("Triangle");
    case "diamond":
      return say("Diamond");
  }
}

function paperName(paper: Paper): string {
  switch (paper) {
    case "blank":
      return say("Blank");
    case "dots":
      return say("Dots");
    case "ruled":
      return say("Ruled");
    case "grid":
      return say("Grid");
    case "thin":
      return say("Faint");
    case "narrow":
      return say("Narrow");
    case "wide":
      return say("Wide");
    case "dotted":
      return say("Dotted");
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

function titled(words: string, value: string): HTMLElement {
  const row = make("div", "pop-title", words);
  row.append(make("span", "", value));
  return row;
}

function namesOf<Name extends string>(sizes: Readonly<Record<Name, unknown>>): Name[] {
  return Object.keys(sizes) as Name[];
}

/** The pens beside the page. A tap takes a tool, and a tap on the tool in hand opens its choices. */
export class Rail {
  readonly root = make("div", "rail float");
  readonly popovers: readonly HTMLElement[];

  private tools: Kept = TOOLS;
  private doing: Doing = "pen";
  /** What the eraser took the place of. */
  private before: Doing = "pen";
  private shape: ShapeKind = "line";

  private readonly penKeys: readonly HTMLButtonElement[];
  private readonly eraserKey = toolButton("tool", "eraser", say("Eraser"));
  private readonly lassoKey = toolButton("tool", "lasso", say("Lasso"));
  private readonly shapeKey = button("tool");
  private readonly paperKey = toolButton("tool", "paper", say("Paper"));
  private readonly grip = make("div", "grip");

  private readonly penMenu = popover("pens-pen", say("Pen"), () => this.drawPen(), "rail-pop");
  private readonly eraserMenu = popover(
    "pens-eraser",
    say("Eraser"),
    () => this.drawEraser(),
    "rail-pop",
  );
  private readonly shapeMenu = popover(
    "pens-shape",
    say("Shape"),
    () => this.drawShapes(),
    "rail-pop",
  );
  private readonly paperMenu = popover(
    "pens-paper",
    say("Paper"),
    () => this.drawPapers(),
    "rail-pop",
  );
  private readonly hooks: Hooks;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.setAttribute("role", "toolbar");
    this.root.setAttribute("aria-label", say("Pens"));
    this.popovers = [this.penMenu, this.eraserMenu, this.shapeMenu, this.paperMenu];

    // Only the tool in hand opens its choices.
    const takes = (key: HTMLButtonElement, take: () => void) => {
      key.addEventListener("click", (event) => {
        if (key.getAttribute("aria-pressed") === "true") return;
        event.preventDefault();
        take();
      });
      return key;
    };
    this.penKeys = this.tools.pens.map((_, held) =>
      takes(button("tool pen-key"), () => {
        this.doing = "pen";
        this.keep({ held });
      }),
    );
    takes(this.eraserKey, () => {
      this.before = this.doing;
      this.take("eraser");
    });
    takes(this.lassoKey, () => this.take("lasso"));
    takes(this.shapeKey, () => this.take("shape"));
    this.paperKey.popoverTargetElement = this.paperMenu;

    // The switch among the papers says the same for whoever cannot drag.
    this.grip.setAttribute("aria-hidden", "true");
    this.grip.append(glyph("grip"));
    hint(this.grip, say("Move the pens"));
    this.grip.addEventListener("pointerdown", (event) => this.drag(event));

    this.root.append(
      this.grip,
      ...this.penKeys,
      make("span", "sep"),
      this.eraserKey,
      this.lassoKey,
      this.shapeKey,
      this.paperKey,
    );
    this.draw();
  }

  get inHand(): InHand {
    const { doing, pen, shape, tools } = this;
    return {
      mode: doing === "pen" ? pen.tip : doing,
      nib: nibOf(pen),
      shape,
      eraserRadius: ERASERS[tools.eraser],
    };
  }

  get side(): Side {
    return this.tools.side;
  }

  get kept(): Kept {
    return this.tools;
  }

  /** Lays the tools as the person left them. */
  lay({ pens, held, eraser, once, side }: Kept): void {
    this.keep({ pens, held, eraser, once, side });
  }

  /** Whoever erases once gets back what was in hand before. */
  erased(): void {
    if (this.doing === "eraser" && this.tools.once) this.take(this.before);
  }

  /** Once a selection is dealt with, a hand expects its pen. */
  write(): void {
    if (this.doing === "lasso") this.take("pen");
  }

  close(): void {
    this.popovers.find(isOpen)?.hidePopover();
  }

  private get pen(): Pen {
    return this.tools.pens[this.tools.held]!;
  }

  private take(doing: Doing): void {
    this.doing = doing;
    this.draw();
    this.hooks.changed();
  }

  private keep(changed: Partial<Kept>): void {
    this.tools = { ...this.tools, ...changed };
    this.draw();
    this.hooks.changed();
  }

  /** Puts another pen in the place of the one in hand. */
  private change(pen: Pen): void {
    const { pens, held } = this.tools;
    this.keep({ pens: pens.with(held, pen) as Kept["pens"] });
  }

  private draw(): void {
    const { doing, shape, tools } = this;
    const press = (key: HTMLButtonElement, inHand: boolean, menu: HTMLElement | null) => {
      key.setAttribute("aria-pressed", String(inHand));
      key.popoverTargetElement = inHand ? menu : null;
    };
    this.penKeys.forEach((key, at) => {
      const { tip, color, width } = tools.pens[at]!;
      const ink = make("span", "nib");
      paint(ink, tip, color);
      ink.dataset.width = width;
      key.replaceChildren(glyph(tip), ink);
      label(key, `${tipName(tip)} · ${colorName(color)}`);
      press(key, doing === "pen" && at === tools.held, this.penMenu);
    });
    press(this.eraserKey, doing === "eraser", this.eraserMenu);
    press(this.lassoKey, doing === "lasso", null);
    const shapes = doing === "shape";
    this.shapeKey.replaceChildren(glyph(shapes ? shape : "shapes"));
    label(this.shapeKey, shapes ? shapeName(shape) : say("Shapes"));
    press(this.shapeKey, shapes, this.shapeMenu);
  }

  private drawPen(): void {
    const { pen, penMenu: menu } = this;
    const change = (next: Pen) => {
      this.change(next);
      menu.hidePopover();
    };
    const tips = TIPS.map((tip) =>
      this.sign(tip, tipName(tip), tip === pen.tip, () => {
        this.change(withTip(pen, tip));
        this.drawPen();
      }),
    );
    const widths = namesOf(WIDTHS[pen.tip]).map((width) => {
      const key = choice("width", widthName(width), width === pen.width, () =>
        change({ ...pen, width }),
      );
      key.dataset.width = width;
      return key;
    });
    menu.replaceChildren(
      pickerHeading(menu),
      this.trial(pen),
      choices("choices", say("Pen"), tips),
      titled(say("Width"), widthName(pen.width)),
      choices("widths", say("Width"), widths),
      titled(say("Color"), colorName(pen.color)),
      swatches(
        pen.tip,
        (color) => color === pen.color,
        (color) => change(withColor(pen, color)),
      ),
    );
  }

  /** A line that this pen really draws. */
  private trial(pen: Pen): HTMLElement {
    const nib = nibOf(pen);
    const width = CLOSER * nib.width;
    const svg = document.createElementNS(SVG, "svg");
    svg.setAttribute("viewBox", `0 0 ${WIDE} ${TRIAL_HEIGHT}`);
    svg.classList.add(nib.tool ? "marks" : "pens");
    svg.append(preview(pack(0, { ...nib, width }, trialOf(width, pen.tip === "pen"))));
    const box = make("div", "trial");
    box.setAttribute("aria-hidden", "true");
    box.append(svg);
    return box;
  }

  private drawEraser(): void {
    const { eraserMenu: menu, tools } = this;
    const sizes = namesOf(ERASERS).map((eraser) => {
      const key = choice("width eraser", eraserName(eraser), eraser === tools.eraser, () => {
        this.keep({ eraser });
        menu.hidePopover();
      });
      key.dataset.width = eraser;
      return key;
    });
    menu.replaceChildren(
      pickerHeading(menu),
      choices("widths", say("Eraser"), sizes),
      onOff(say("Return to the pen after erasing"), tools.once, (once) => this.keep({ once })),
    );
  }

  private drawShapes(): void {
    const { shapeMenu: menu } = this;
    const keys = SHAPES.map((shape) =>
      this.sign(shape, shapeName(shape), shape === this.shape, () => {
        this.shape = shape;
        this.take("shape");
        menu.hidePopover();
      }),
    );
    menu.replaceChildren(pickerHeading(menu), choices("choices", say("Shape"), keys));
  }

  private drawPapers(): void {
    const { hooks, paperMenu: menu } = this;
    const lies = hooks.paper();
    const papers = PAPERS.map((paper) => {
      const key = choice("choice", paperName(paper), paper === lies, () => {
        menu.hidePopover();
        hooks.paperChanged(paper);
      });
      const sample = make("span", "paper-sample");
      sample.dataset.template = paper;
      key.append(sample, make("span", "", paperName(paper)));
      return key;
    });
    const rows = [pickerHeading(menu), choices("choices", say("Paper"), papers)];
    const finger = hooks.finger();
    if (finger !== undefined)
      rows.push(onOff(say("Draw with finger"), finger, (on) => hooks.drawWithFinger(on)));
    if (hooks.beside())
      rows.push(
        onOff(say("Pens on the right"), this.side === "right", (right) =>
          this.keep({ side: right ? "right" : "left" }),
        ),
      );
    menu.replaceChildren(...rows);
  }

  private sign(name: GlyphName, words: string, chosen: boolean, run: () => void) {
    const key = choice("choice", words, chosen, run);
    key.append(glyph(name), make("span", "", words));
    return key;
  }

  /** The pens go to the side where the person lets go of them. */
  private drag(down: PointerEvent): void {
    down.preventDefault();
    const { clientX: x, clientY: y } = down;
    const { style } = this.root;
    trackPointer(
      this.grip,
      down,
      (event) => {
        style.translate = `${event.clientX - x}px ${event.clientY - y}px`;
      },
      () => {
        style.translate = "";
      },
      (up) => {
        const page = this.root.parentElement?.getBoundingClientRect();
        if (up && page)
          this.keep({ side: up.clientX < page.left + page.width / 2 ? "left" : "right" });
      },
    );
  }
}
