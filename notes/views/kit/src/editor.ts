// The lines of one page. The browser handles typing within a line; this file handles everything that spans lines
// (Return, joining, pasting, tasks, undo) and hands pencil gestures to the drawings.
//
// Each run of text lines is its own editable element and drawings sit between the runs, outside any editable
// element: a system's handwriting recognition takes over a pencil wherever text can be edited.

import type { Color, Ink, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { capture, erases, finished, NEW_DRAWING, redrawn, tall } from "./drawing";
import { lowest, type Nib, type Point, redraw, resize, sheet, strokeId, WIDE } from "./ink";
import { Chosen, loop } from "./lasso";
import {
  type Change,
  cut,
  ended,
  insert,
  joinBack,
  joinForward,
  type Line,
  nearest,
  type Place,
  split,
  toggled,
  typed,
  words,
} from "./lines";
import { FIRST, type Mode, nibOf } from "./pens";
import { boundsOf, recolored, shifted } from "./shapes";

type Inks = Readonly<Record<string, Ink>>;

export interface Page {
  readonly lines: readonly Line[];
  readonly inks: Inks;
}

interface Hooks {
  /** The person changed the page. `drew` is set when a drawing changed too. */
  changed(drew: boolean): void;
  /** The person pressed Copy with nothing selected, on `line`. */
  copied(line: number): void;
}

interface Selected {
  readonly from: Place;
  readonly to: Place;
  readonly collapsed: boolean;
}

interface Moment {
  readonly page: Page;
  readonly caret: Place | undefined;
}

interface Gesture {
  /** The ID of the drawing under the pencil. */
  readonly id: string;
  cancel(): void;
}

/** A stroke that the host draws, on the drawing `id` as it was when the stroke began. */
interface Hosted {
  readonly id: string;
  readonly ink: Ink;
  readonly before: Moment;
}

interface Lassoed {
  /** The ID of the drawing whose strokes the lasso chose. */
  readonly id: string;
  readonly strokes: ReadonlySet<number>;
}

const MOST_UNDO = 200;
const TYPING_PAUSE = 800;
const BLANK: Line = { kind: "text", text: "" };

function alike(one: Page, other: Page): boolean {
  return (
    one.lines.length === other.lines.length &&
    one.lines.every(
      (line, at) => line.kind === other.lines[at]?.kind && line.text === other.lines[at]?.text,
    ) &&
    (one.inks === other.inks || JSON.stringify(one.inks) === JSON.stringify(other.inks))
  );
}

/** Whether a gesture on the drawing `id` left the page as it was, without comparing the rest of the page. */
function unchanged(before: Page, after: Page, id: string): boolean {
  const shown = (page: Page) => page.lines.some((line) => line.kind === "ink" && line.text === id);
  if (shown(before) !== shown(after)) return false;
  const [was, is] = [before.inks[id], after.inks[id]];
  return (
    !shown(after) ||
    was === is ||
    (was !== undefined &&
      is !== undefined &&
      was.height === is.height &&
      was.strokes.length === is.strokes.length &&
      was.strokes.every((stroke, at) => stroke === is.strokes[at]))
  );
}

function isDrawing(node: unknown): node is HTMLElement {
  return node instanceof HTMLElement && node.dataset.kind === "ink";
}

/** Whether a text line's element is as `render` makes it: one piece of text, or the break of an empty line. */
function tidy(element: HTMLElement): boolean {
  const only = element.childNodes.length === 1 ? element.firstChild : null;
  if (only instanceof Text) return only.data !== "" && !only.data.includes("\n");
  return only instanceof HTMLElement && only.tagName === "BR";
}

export class Editor {
  readonly root = document.createElement("div");
  /** The empty area below the last line, where a pencil starts a new drawing. */
  readonly rest = document.createElement("div");
  /** Whether a line can be a task. On a page of things to copy, `[ ] ` is text like any other. */
  tasks = true;
  /** What the pen and the marker draw with. */
  nib: Nib = nibOf("pen", FIRST.pen);
  private readonly hooks: Hooks;
  private page: Page = { lines: [BLANK], inks: {} };
  private elements: HTMLElement[] = [];
  private past: Moment[] = [];
  private future: Moment[] = [];
  private typedAt = 0;
  private composing = false;
  private armed = -1;
  private doing: Mode = "pen";
  private gesture: Gesture | undefined;
  private hosted: Hosted | undefined;
  /** The page as another device changed it while the pencil was down. */
  private held: Page | undefined;
  private chosen: Lassoed | undefined;
  private marks: Chosen | undefined;
  /** The element of each drawing on the page, by the drawing's ID. */
  private drawings = new Map<string, HTMLElement>();
  /** The drawings that show no strokes yet, until they come near the view. */
  private readonly unfilled = new Set<HTMLElement>();
  private filler: IntersectionObserver | undefined;
  private filling = 0;
  /** The element that scrolls the page, which drawings come near before they show their strokes. */
  scroller: HTMLElement | undefined;
  private editable = true;
  private name = "";

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.className = "lines";
    this.root.setAttribute("role", "group");
    this.rest.className = "rest";
    this.root.addEventListener("beforeinput", (event) => this.before(event));
    this.root.addEventListener("input", () => this.read());
    this.root.addEventListener("keydown", (event) => this.key(event));
    this.root.addEventListener("compositionstart", () => {
      this.composing = true;
      this.remember();
    });
    this.root.addEventListener("compositionend", () => {
      this.composing = false;
      this.read();
    });
    for (const surface of [this.root, this.rest]) {
      surface.addEventListener("pointerdown", (event) => this.pencil(event));
      // Fingers scroll these surfaces natively, so only the pencil's own touch is stopped from scrolling.
      surface.addEventListener("touchstart", (event) => this.hold(event), { passive: false });
      // A tap elsewhere lets go of what the lasso chose. A pencil does that as it starts its next gesture.
      surface.addEventListener("click", (event) => {
        if (event.pointerType !== "pen" && !this.marks?.holds(event.target)) this.unchoose();
      });
    }
    this.rest.addEventListener("click", (event) => {
      if (event.pointerType !== "pen") this.writeOn();
    });
    for (const sign of ["pointerover", "pointerdown"] as const) {
      document.addEventListener(sign, (event) => this.near(event), true);
    }
    this.render();
  }

  get lines(): readonly Line[] {
    return this.page.lines;
  }

  get inks(): Inks {
    return this.page.inks;
  }

  /** A page that has not loaded yet is read-only. */
  get writable(): boolean {
    return this.editable;
  }

  set writable(writable: boolean) {
    if (writable === this.editable) return;
    this.editable = writable;
    for (const run of this.root.querySelectorAll<HTMLElement>(":scope > .text")) {
      run.contentEditable = String(writable);
    }
  }

  /** The accessible name of the page's text. */
  set label(name: string) {
    this.name = name;
    this.root.setAttribute("aria-label", name);
    for (const run of this.root.querySelectorAll(":scope > .text"))
      run.setAttribute("aria-label", name);
  }

  /** What the pencil does. Putting the lasso down lets go of what it chose. */
  get mode(): Mode {
    return this.doing;
  }

  set mode(mode: Mode) {
    this.doing = mode;
    if (mode !== "lasso") this.unchoose();
  }

  get canUndo(): boolean {
    return this.past.length > 0;
  }

  get canRedo(): boolean {
    return this.future.length > 0;
  }

  /** Undoes from the toolbox or with a tap of two fingers, without placing the caret, which would bring up a keyboard. */
  undo(): void {
    this.step(this.past, this.future, false);
  }

  redo(): void {
    this.step(this.future, this.past, false);
  }

  /** Gives the strokes that the lasso chose another color. Returns whether it had chosen any. */
  paint(color: Color | undefined): boolean {
    const { chosen } = this;
    const ink = chosen && this.page.inks[chosen.id];
    if (!chosen || !ink) return false;
    const kept: number[] = [];
    const strokes = ink.strokes.map((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      // The marker has no color of the ink to fall back on, so it keeps its own.
      const next = stroke.tool === "marker" ? (color ?? stroke.color) : color;
      const painted = next === stroke.color ? stroke : recolored(stroke, next, strokeId());
      kept.push(painted.id);
      return painted;
    });
    this.edit(chosen.id, strokes, kept);
    return true;
  }

  /** Removes the strokes that the lasso chose. Returns whether it had chosen any. */
  discard(): boolean {
    const { chosen } = this;
    const ink = chosen && this.page.inks[chosen.id];
    if (!chosen || !ink) return false;
    this.edit(
      chosen.id,
      ink.strokes.filter((stroke) => !chosen.strokes.has(stroke.id)),
      [],
    );
    return true;
  }

  /** How wide a drawing is on the screen, in CSS pixels. */
  get drawingWidth(): number {
    const svg = this.root.querySelector(":scope > .ln[data-kind='ink'] > svg");
    if (svg) return svg.getBoundingClientRect().width;
    const run = this.root.querySelector(":scope > .text");
    return (
      this.root.clientWidth -
      (run ? Number.parseFloat(getComputedStyle(run).paddingInlineStart) : 0)
    );
  }

  /**
   * The host draws a stroke itself, for less delay, from `x`, `y` in the viewport. Returns whether a drawing takes
   * the stroke. The page then keeps still, as it does under its own pencil, until the stroke ends.
   */
  penDown(x: number, y: number): boolean {
    const surface = this.surface(document.elementFromPoint(x, y));
    if (!surface || !this.editable || this.gesture) return false;
    this.unchoose();
    const before = this.now();
    const line = surface === this.rest ? this.begin() : this.lineOf(surface);
    const id = this.page.lines[line]?.text;
    const ink = id ? this.page.inks[id] : undefined;
    if (!id || !ink) return false;
    this.hosted = { id, ink, before };
    this.gesture = {
      id,
      cancel: () => {
        this.hosted = undefined;
      },
    };
    return true;
  }

  /** The host's stroke ended after drawing `points`, in the viewport. A straightened line has its two ends. */
  penUp(points: readonly Point[], straight: boolean): void {
    const { hosted } = this;
    if (!hosted) return;
    [this.hosted, this.gesture] = [undefined, undefined];
    const line = this.page.lines.findIndex(
      (other) => other.kind === "ink" && other.text === hosted.id,
    );
    const box = this.lineAt(line)?.querySelector("svg")?.getBoundingClientRect();
    const scale = box?.width ? WIDE / box.width : 0;
    const drawn =
      box && scale && points.length
        ? finished(
            hosted.ink,
            points.map((point) => ({
              x: (point.x - box.left) * scale,
              y: (point.y - box.top) * scale,
              p: point.p,
            })),
            this.nib,
            straight,
          )
        : undefined;
    this.lifted(hosted.id, hosted.ink, drawn, hosted.before);
  }

  penCancel(): void {
    const { hosted } = this;
    if (!hosted) return;
    [this.hosted, this.gesture] = [undefined, undefined];
    this.lifted(hosted.id, hosted.ink, undefined, hosted.before);
  }

  /** Lets go of the strokes that the lasso chose. Returns whether it had chosen any. */
  unchoose(): boolean {
    if (!this.chosen) return false;
    this.chosen = undefined;
    this.mark();
    return true;
  }

  /** Shows another page, or the same page after another device changed it, keeping the caret on its line. */
  show(page: Page, keepCaret: boolean): void {
    if (keepCaret && this.gesture) {
      this.held = page;
      return;
    }
    if (keepCaret && alike(page, this.page)) return;
    const caret = keepCaret ? this.selected()?.to : undefined;
    const line = caret ? this.page.lines[caret.line] : undefined;
    // Another page starts without the caret, so a keyboard on the screen goes down with the page that it wrote on.
    if (
      !keepCaret &&
      document.activeElement instanceof HTMLElement &&
      this.root.contains(document.activeElement)
    )
      document.activeElement.blur();
    this.page = page;
    // Undoing past this point would also remove what another device wrote, so history restarts here.
    [this.past, this.future] = [[], []];
    this.render();
    if (!caret || !line) return;
    const near = nearest(page.lines, line, caret.line);
    const at =
      near >= 0 && Math.abs(near - caret.line) <= 8
        ? near
        : Math.min(caret.line, page.lines.length - 1);
    this.put({ line: at, at: Math.min(caret.at, page.lines[at]?.text.length ?? 0) });
  }

  /** Puts the caret at the end of the last text line. */
  focusEnd(): void {
    const last = this.page.lines.findLastIndex((line) => line.kind !== "ink");
    if (last >= 0) this.put({ line: last, at: this.page.lines[last]?.text.length ?? 0 });
  }

  /** Brings the line with the caret back into sight, as after a keyboard made the page shorter. */
  reveal(): void {
    const line = this.current();
    if (line !== undefined) this.elements[line]?.scrollIntoView({ block: "nearest" });
  }

  /** The line with the caret, or the focused drawing. */
  current(): number | undefined {
    const active = document.activeElement;
    if (isDrawing(active) && active.parentElement === this.root) return this.lineOf(active);
    return active && this.root.contains(active) ? this.selected()?.to.line : undefined;
  }

  toggle(line: number): void {
    if (!this.tasks) return;
    // Without the caret in the page, as after a tap on a phone, placing it would bring up the keyboard.
    const focused = this.root.contains(document.activeElement);
    const caret = this.selected()?.to ?? { line, at: 0 };
    this.apply({ lines: toggled(this.page.lines, line), caret }, focused);
  }

  lineAt(index: number): HTMLElement | undefined {
    return this.elements[index];
  }

  lineOf(element: Element): number {
    return this.elements.indexOf(element as HTMLElement);
  }

  wordsOf(line: number): string {
    return words(
      this.page.lines,
      { line, at: 0 },
      { line, at: this.page.lines[line]?.text.length ?? 0 },
    );
  }

  /**
   * Draws the lines again. The runs of text that are in the page stay in it: a run that left the page, or came
   * into it, would move the focus, and iOS then starts its keyboard again in the middle of typing, which stops
   * the app for a moment and loses keys of a hardware keyboard.
   */
  private render(): void {
    this.abandon();
    this.armed = -1;
    const runs = [...this.root.querySelectorAll<HTMLElement>(":scope > .text")];
    const children: HTMLElement[] = [];
    const drawings = this.drawings;
    this.drawings = new Map();
    let run: HTMLElement | undefined;
    this.elements = this.page.lines.map((line) => {
      const element = line.kind === "ink" ? this.drawing(line.text, drawings) : this.element(line);
      if (line.kind === "ink") {
        run = undefined;
        children.push(element);
      } else {
        if (!run) {
          run = runs.shift() ?? this.run();
          run.replaceChildren();
          children.push(run);
        }
        run.append(element);
      }
      return element;
    });
    this.place(children);
    for (const element of this.unfilled) {
      if (element.isConnected) continue;
      this.unfilled.delete(element);
      this.filler?.unobserve(element);
    }
    this.mark();
  }

  /** Makes `children` the children of the page's text, without moving those that are among them already. */
  private place(children: readonly HTMLElement[]): void {
    const kept = new Set<Node>(children);
    let at = this.root.firstChild;
    const drop = () => {
      const gone = at;
      at = at?.nextSibling ?? null;
      gone?.remove();
    };
    for (const child of children) {
      while (at && !kept.has(at)) drop();
      if (child === at) at = at.nextSibling;
      else this.root.insertBefore(child, at);
    }
    while (at) drop();
  }

  private run(): HTMLElement {
    const run = document.createElement("div");
    run.className = "text";
    run.contentEditable = String(this.editable);
    run.setAttribute("role", "textbox");
    run.setAttribute("aria-multiline", "true");
    run.setAttribute("aria-label", this.name);
    return run;
  }

  private element(line: Line): HTMLElement {
    const element = document.createElement("div");
    element.className = "ln";
    element.dataset.kind = line.kind;
    if (line.text) element.textContent = line.text;
    else element.append(document.createElement("br"));
    return element;
  }

  /**
   * The element of the drawing `id`: the one that the page showed it in before, if any, with only the strokes that
   * changed drawn again. Redrawing whole drawings would update their part of an e-paper screen for nothing.
   */
  private drawing(id: string, before: Map<string, HTMLElement>): HTMLElement {
    let element = before.get(id);
    before.delete(id);
    if (element) {
      element.classList.remove("armed");
    } else {
      element = document.createElement("div");
      element.className = "ln";
      element.dataset.kind = "ink";
      element.dataset.ink = id;
      element.tabIndex = 0;
      element.setAttribute("role", "img");
      element.setAttribute("aria-label", say("Drawing"));
    }
    const ink = this.page.inks[id];
    const svg = element.querySelector<SVGSVGElement>(":scope > svg");
    if (!ink) {
      svg?.remove();
    } else if (!svg) {
      element.prepend(sheet(ink));
      this.later(element);
    } else if (this.unfilled.has(element)) {
      resize(svg, ink);
    } else {
      redraw(svg, ink);
    }
    this.drawings.set(id, element);
    return element;
  }

  /**
   * Leaves a drawing's strokes for when it comes within half a screen of the view, as most of a long page is out of
   * sight.
   */
  private later(element: HTMLElement): void {
    this.unfilled.add(element);
    this.filler ??= new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting && entry.target instanceof HTMLElement) this.fill(entry.target);
        }
      },
      { root: this.scroller ?? null, rootMargin: "50% 0px" },
    );
    this.filler.observe(element);
    // The drawings in sight get their strokes before the first frame that shows them, and those near it soon after.
    // Every position is read before any drawing changes, so the page is laid out once.
    this.filling ||= requestAnimationFrame(() => {
      this.filling = 0;
      const view = (this.scroller ?? document.documentElement).getBoundingClientRect();
      const seen = [...this.unfilled].filter((element) => {
        const box = element.getBoundingClientRect();
        return box.bottom >= view.top && box.top <= view.bottom;
      });
      for (const element of seen) this.fill(element);
    });
  }

  /** Draws the strokes of a drawing that the page left for later. */
  private fill(element: HTMLElement): void {
    if (!this.unfilled.delete(element)) return;
    this.filler?.unobserve(element);
    const ink = this.page.inks[element.dataset.ink ?? ""];
    const svg = element.querySelector<SVGSVGElement>(":scope > svg");
    if (ink && svg) redraw(svg, ink);
  }

  /** The line nodes as they stand in the page, which after native editing may differ from `elements`. */
  private nodes(): Node[] {
    return [...this.root.childNodes].flatMap((child) =>
      child instanceof HTMLElement && child.classList.contains("text")
        ? [...child.childNodes]
        : [child],
    );
  }

  private placeOf(node: Node, offset: number): Place | undefined {
    const nodes = this.nodes();
    const inside = (node instanceof Element ? node : node.parentElement)?.closest(".ln");
    if (!inside) {
      // The selection sits on a run itself, between its lines.
      const child = node.childNodes[Math.min(offset, node.childNodes.length - 1)];
      const line = child ? nodes.indexOf(child) : -1;
      return line < 0 ? undefined : { line, at: 0 };
    }
    const line = nodes.indexOf(inside);
    if (line < 0) return undefined;
    if (isDrawing(inside)) return { line, at: 0 };
    const before = document.createRange();
    before.selectNodeContents(inside);
    before.setEnd(node, offset);
    return { line, at: before.toString().length };
  }

  private selected(): Selected | undefined {
    const selection = getSelection();
    if (
      !selection?.anchorNode ||
      !selection.focusNode ||
      !this.root.contains(selection.anchorNode) ||
      selection.anchorNode === this.root
    ) {
      return undefined;
    }
    const anchor = this.placeOf(selection.anchorNode, selection.anchorOffset);
    const focus = this.placeOf(selection.focusNode, selection.focusOffset);
    if (!anchor || !focus) return undefined;
    const forward =
      anchor.line < focus.line || (anchor.line === focus.line && anchor.at <= focus.at);
    return {
      from: forward ? anchor : focus,
      to: forward ? focus : anchor,
      collapsed: selection.isCollapsed,
    };
  }

  /** Moves the caret to a position in a text line, or the focus to a drawing. */
  private put(place: Place, reveal = true): void {
    const element = this.elements[place.line];
    if (!element) return;
    const selection = getSelection();
    if (element.dataset.kind === "ink") {
      selection?.removeAllRanges();
      element.focus({ preventScroll: true });
    } else {
      const run = element.parentElement;
      if (run !== document.activeElement) run?.focus({ preventScroll: true });
      const text = element.firstChild instanceof Text ? element.firstChild : undefined;
      if (text) selection?.collapse(text, Math.min(place.at, text.length));
      else selection?.collapse(element, 0);
    }
    if (reveal) element.scrollIntoView({ block: "nearest" });
  }

  /** The caret, while a run of text has the focus. */
  private typing(): Place | undefined {
    const active = document.activeElement;
    const run = active?.parentElement === this.root && active.classList.contains("text");
    return run ? this.selected()?.to : undefined;
  }

  private now(): Moment {
    const line = this.current();
    return {
      page: this.page,
      caret: this.selected()?.to ?? (line === undefined ? undefined : { line, at: 0 }),
    };
  }

  private remember(moment = this.now()): void {
    this.past.push(moment);
    if (this.past.length > MOST_UNDO) this.past.shift();
    this.future = [];
  }

  private apply(change: Change, focus = true): void {
    this.remember();
    this.typedAt = 0;
    this.page = { lines: change.lines.length ? change.lines : [BLANK], inks: this.page.inks };
    this.render();
    if (focus) this.put(change.caret);
    this.hooks.changed(false);
  }

  private step(from: Moment[], to: Moment[], focus = true): void {
    const moment = from.pop();
    if (!moment) return;
    const here = this.now();
    to.push(here);
    this.page = moment.page;
    this.render();
    // A pencil gesture is remembered without a caret, and the keys need one to step again.
    const caret = moment.caret ?? here.caret;
    if (focus && caret)
      this.put({ line: Math.min(caret.line, this.page.lines.length - 1), at: caret.at });
    // The notebook drops a drawing together with its line, so a step that brings one back sends the strokes too.
    this.hooks.changed(true);
  }

  private before(event: InputEvent): void {
    const type = event.inputType;
    if (type === "historyUndo" || type === "historyRedo") {
      event.preventDefault();
      if (type === "historyUndo") this.step(this.past, this.future);
      else this.step(this.future, this.past);
      return;
    }
    const selected = this.selected();
    if (!selected || type === "insertCompositionText") return;
    if (
      type.startsWith("format") ||
      type === "insertOrderedList" ||
      type === "insertUnorderedList"
    ) {
      event.preventDefault();
      return;
    }
    const { lines } = this.page;
    const whole = (): Change =>
      selected.collapsed
        ? { lines, caret: selected.to }
        : cut(lines, selected.from, ended(lines, selected.from, selected.to));
    if (type === "insertParagraph" || type === "insertLineBreak") {
      event.preventDefault();
      const cleared = whole();
      this.apply(split(cleared.lines, cleared.caret));
      return;
    }
    if (type === "insertFromPaste" || type === "insertFromDrop" || type === "insertFromYank") {
      event.preventDefault();
      const cleared = whole();
      const pasted = event.dataTransfer?.getData("text/plain") ?? "";
      this.apply(insert(cleared.lines, cleared.caret, pasted, this.tasks));
      return;
    }
    if (!selected.collapsed && selected.from.line !== selected.to.line) {
      event.preventDefault();
      const cleared = whole();
      this.apply(
        event.data ? insert(cleared.lines, cleared.caret, event.data, this.tasks) : cleared,
      );
      return;
    }
    if (selected.collapsed && type.startsWith("delete")) {
      const { line, at } = selected.to;
      if (type.endsWith("Backward") && at === 0) {
        event.preventDefault();
        this.back(line);
        return;
      }
      if (type.endsWith("Forward") && at === (lines[line]?.text.length ?? 0)) {
        event.preventDefault();
        const joined = joinForward(lines, line);
        if (joined) this.apply(joined);
        return;
      }
    }
    const now = event.timeStamp;
    if (now - this.typedAt > TYPING_PAUSE) this.remember();
    this.typedAt = now;
  }

  /**
   * Backspace at the start of a line. Before a drawing, the first press only highlights it and the second removes
   * it, so one keypress never deletes a drawing by surprise.
   */
  private back(line: number): void {
    const { lines } = this.page;
    const joined = joinBack(lines, line);
    if (joined) {
      this.apply(joined);
    } else if (lines[line - 1]?.kind === "ink" && this.armed === line - 1) {
      this.apply({ lines: lines.toSpliced(line - 1, 1), caret: { line: line - 1, at: 0 } });
    } else if (lines[line - 1]?.kind === "ink") {
      this.armed = line - 1;
      this.lineAt(line - 1)?.classList.add("armed");
    }
  }

  /** Reads back what the browser typed into the lines. */
  private read(): void {
    const caret = this.selected()?.to;
    const nodes = this.nodes();
    const kept =
      nodes.length === this.page.lines.length &&
      nodes.every((node, at) => node === this.elements[at]);
    let lines: Line[];
    if (kept) {
      lines = this.page.lines.map((line, at) => {
        if (line.kind === "ink") return line;
        const text = (nodes[at]?.textContent ?? "").replaceAll("\n", "");
        return text === line.text ? line : { kind: line.kind, text };
      });
    } else {
      // The browser split or merged lines on its own (as mobile keyboards do), so rebuild the model from the DOM.
      lines = nodes.flatMap((node): Line[] => {
        if (!(node instanceof HTMLElement))
          return node.textContent ? [{ kind: "text", text: node.textContent }] : [];
        const kind = node.dataset.kind;
        if (kind === "ink") return node.dataset.ink ? [{ kind, text: node.dataset.ink }] : [];
        const text = node.textContent ?? "";
        return text.split("\n").map((part) => ({
          kind: kind === "open" || kind === "done" ? kind : "text",
          text: part,
        }));
      });
    }
    if (this.armed >= 0) {
      this.lineAt(this.armed)?.classList.remove("armed");
      this.armed = -1;
    }
    let moved = caret;
    if (caret && this.tasks && !this.composing) {
      const line = lines[caret.line];
      const task = line ? typed(line) : undefined;
      if (line && task && task !== line) {
        lines[caret.line] = task;
        moved = {
          line: caret.line,
          at: Math.max(0, caret.at - (line.text.length - task.text.length)),
        };
      }
    }
    const untidy = nodes.some(
      (node) => node instanceof HTMLElement && node.dataset.kind !== "ink" && !tidy(node),
    );
    this.page = { lines: lines.length ? lines : [BLANK], inks: this.page.inks };
    // Typing within a line leaves the line's element as it should be, so the page is drawn again only for the rest.
    if ((!kept || untidy || moved !== caret) && !this.composing) {
      this.render();
      if (moved) this.put(moved);
    }
    this.hooks.changed(false);
  }

  private key(event: KeyboardEvent): void {
    if (isDrawing(event.target)) {
      this.keyOnDrawing(event, this.lineOf(event.target));
      return;
    }
    const selected = this.selected();
    const command = event.metaKey || event.ctrlKey;
    // WebKit sends no `beforeinput` for a Backspace that finds nothing to delete in its own run of text.
    if (
      event.key === "Backspace" &&
      this.editable &&
      selected?.collapsed &&
      selected.to.at === 0 &&
      !event.isComposing &&
      event.keyCode !== 229
    ) {
      event.preventDefault();
      this.back(selected.to.line);
      return;
    }
    if (!command && !event.altKey && !event.shiftKey && selected?.collapsed) {
      this.leave(event, selected.to.line);
      return;
    }
    if (!command || event.altKey) return;
    const key = event.key.toLowerCase();
    if (key === "enter" && selected && this.tasks) {
      event.preventDefault();
      this.toggle(selected.to.line);
    } else if (key === "z") {
      event.preventDefault();
      if (event.shiftKey) this.step(this.future, this.past);
      else this.step(this.past, this.future);
    } else if (key === "y" && !event.metaKey) {
      event.preventDefault();
      this.step(this.future, this.past);
    } else if (key === "c" && selected?.collapsed) {
      event.preventDefault();
      this.hooks.copied(selected.to.line);
    }
  }

  /** The caret cannot leave a run of text by itself, so the arrow keys step from its edge onto a drawing. */
  private leave(event: KeyboardEvent, line: number): void {
    const by = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (!by || this.page.lines[line + by]?.kind !== "ink") return;
    const caret = getSelection()?.getRangeAt(0).getClientRects()[0];
    const box = this.lineAt(line)?.getBoundingClientRect();
    if (caret && box) {
      const room = by > 0 ? box.bottom - caret.bottom : caret.top - box.top;
      if (room > caret.height / 2) return;
    }
    event.preventDefault();
    this.put({ line: line + by, at: 0 });
  }

  private keyOnDrawing(event: KeyboardEvent, line: number): void {
    const { lines } = this.page;
    const command = event.metaKey || event.ctrlKey;
    if (line < 0 || !this.editable) return;
    if (command && event.key.toLowerCase() === "z") {
      event.preventDefault();
      if (event.shiftKey) this.step(this.future, this.past);
      else this.step(this.past, this.future);
    } else if (command || event.altKey) {
      return;
    } else if (
      (event.key === "Backspace" || event.key === "Delete") &&
      this.chosen?.id === lines[line]?.text
    ) {
      event.preventDefault();
      this.discard();
    } else if (event.key === "Backspace" || event.key === "Delete") {
      event.preventDefault();
      const left = lines.toSpliced(line, 1);
      const before = left.findLastIndex((other, at) => at < line && other.kind !== "ink");
      const caret =
        before >= 0 ? { line: before, at: left[before]?.text.length ?? 0 } : { line: 0, at: 0 };
      this.apply({ lines: left, caret });
    } else if (event.key === "Enter") {
      event.preventDefault();
      this.apply(split(lines, { line, at: 0 }));
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      const next = line + (event.key === "ArrowDown" ? 1 : -1);
      if (!lines[next]) return;
      event.preventDefault();
      this.put({ line: next, at: event.key === "ArrowDown" ? 0 : (lines[next]?.text.length ?? 0) });
    }
  }

  /** A click below the last line continues the text there, on a new line when the page ends with a drawing. */
  private writeOn(): void {
    const { lines } = this.page;
    if (!this.editable) return;
    if (lines.at(-1)?.kind === "ink") this.apply(split(lines, { line: lines.length - 1, at: 0 }));
    else this.focusEnd();
  }

  private hold(event: TouchEvent): void {
    if (!this.surface(event.target)) return;
    // WebKit labels stylus touches. In other engines the pencil's `pointerdown` has already begun the stroke.
    const pencil = [...event.changedTouches].some(
      (touch) => "touchType" in touch && touch.touchType === "stylus",
    );
    if ((pencil || this.gesture || this.marks?.holds(event.target)) && event.cancelable)
      event.preventDefault();
  }

  /**
   * A pen pans a page as a finger does unless the surface forbids panning. On a laptop with a touch screen that
   * would also stop the finger, so the surfaces forbid it only from the moment a pen shows up.
   */
  private near(event: PointerEvent): void {
    const root = document.documentElement;
    if (event.pointerType === "pen") root.dataset.pen = "";
    else if (event.pointerType === "touch") delete root.dataset.pen;
  }

  /** The drawing surface under an event target: an existing drawing, or the empty area below the lines. */
  private surface(target: EventTarget | null): HTMLElement | undefined {
    if (target === this.rest) return this.rest;
    return target instanceof Element
      ? (target.closest<HTMLElement>(".ln[data-kind='ink']") ?? undefined)
      : undefined;
  }

  /**
   * Draws with a pencil, erases with its eraser end or the eraser, or chooses strokes with the lasso. Fingers keep
   * scrolling the page.
   */
  private pencil(down: PointerEvent): void {
    const surface = this.surface(down.target);
    if (!surface || down.pointerType !== "pen" || !this.editable) return;
    if (this.marks?.holds(down.target)) return;
    const erasing = erases(down) || this.doing === "eraser";
    const lasso = this.doing === "lasso" && !erasing;
    if (surface === this.rest && (erasing || lasso)) return;
    down.preventDefault();
    if (this.gesture) return;
    this.unchoose();
    const before = this.now();
    const line = surface === this.rest ? this.begin() : this.lineOf(surface);
    const element = this.lineAt(line);
    const id = this.page.lines[line]?.text;
    const ink = id ? this.page.inks[id] : undefined;
    if (!element || !id || !ink) return;
    this.fill(element);
    let over = false;
    const cancel = lasso
      ? loop(down, element, ink, (strokes) => {
          over = true;
          this.gesture = undefined;
          const { held } = this;
          this.held = undefined;
          if (held) this.show(held, true);
          this.choose(id, strokes);
        })
      : capture(down, element, ink, erasing ? undefined : this.nib, (drawn) => {
          over = true;
          this.gesture = undefined;
          this.lifted(id, ink, drawn, before);
        });
    if (!over) this.gesture = { id, cancel };
  }

  /** Drawing a page again removes the element under the pencil, so the gesture ends there and leaves nothing. */
  private abandon(): void {
    const { gesture } = this;
    if (!gesture) return;
    this.gesture = undefined;
    this.held = undefined;
    gesture.cancel();
    if (this.page.inks[gesture.id]?.strokes.length !== 0) return;
    const lines = this.page.lines.filter((line) => line.kind !== "ink" || line.text !== gesture.id);
    this.page = { lines: lines.length ? lines : [BLANK], inks: this.page.inks };
  }

  /** Keeps a finished gesture, on top of what another device changed while the pencil was down. */
  private lifted(id: string, from: Ink, drawn: Ink | undefined, before: Moment): void {
    const { held } = this;
    this.held = undefined;
    if (!held) {
      this.drew(id, drawn, before);
      return;
    }
    if (!drawn) {
      this.show(held, true);
      return;
    }
    const ink = redrawn(held.inks[id], from, drawn);
    const others = held.lines.filter((line) => line.kind !== "ink" || line.text !== id);
    const lines = !ink.strokes.length
      ? others
      : others.length < held.lines.length
        ? held.lines
        : [...held.lines, { kind: "ink", text: id } as const];
    this.show({ lines: lines.length ? lines : [BLANK], inks: { ...held.inks, [id]: ink } }, true);
    this.hooks.changed(true);
  }

  private begin(): number {
    const id = crypto.randomUUID().slice(0, 8);
    const lines = [...this.page.lines, { kind: "ink", text: id } as const];
    // The run that keeps the focus is filled again, which leaves the caret at its start.
    const caret = this.typing();
    this.page = { lines, inks: { ...this.page.inks, [id]: { height: NEW_DRAWING, strokes: [] } } };
    this.render();
    if (caret) this.put(caret, false);
    return lines.length - 1;
  }

  /** Keeps what a pencil gesture left. A drawing without strokes leaves the page. */
  private drew(id: string, drawn: Ink | undefined, before: Moment): void {
    const ink = drawn ?? this.page.inks[id];
    const line = this.page.lines.findIndex((other) => other.kind === "ink" && other.text === id);
    if (ink?.strokes.length) {
      this.page = { lines: this.page.lines, inks: { ...this.page.inks, [id]: ink } };
      const element = this.lineAt(line);
      if (element) this.fill(element);
      const svg = element?.querySelector<SVGSVGElement>(":scope > svg");
      if (svg) redraw(svg, ink);
      this.mark();
    } else {
      const lines = this.page.lines.toSpliced(line, 1);
      const caret = this.typing();
      this.page = { lines: lines.length ? lines : [BLANK], inks: this.page.inks };
      this.render();
      if (caret) this.put({ line: caret.line - (caret.line > line ? 1 : 0), at: caret.at }, false);
    }
    if (unchanged(before.page, this.page, id)) return;
    this.remember(before);
    this.hooks.changed(true);
  }

  /** Chooses the strokes that the lasso surrounded. The drawing takes the focus, for its keys to act on them. */
  private choose(id: string, strokes: readonly number[]): void {
    this.chosen = strokes.length ? { id, strokes: new Set(strokes) } : undefined;
    this.mark();
    if (!this.chosen) return;
    const line = this.page.lines.findIndex((other) => other.kind === "ink" && other.text === id);
    getSelection()?.removeAllRanges();
    this.lineAt(line)?.focus({ preventScroll: true });
  }

  /** Frames the strokes that the lasso chose, as they are in the drawing now. */
  private mark(): void {
    this.marks?.clear();
    this.marks = undefined;
    const { chosen } = this;
    if (!chosen) return;
    const line = this.page.lines.findIndex(
      (other) => other.kind === "ink" && other.text === chosen.id,
    );
    const element = this.lineAt(line);
    const ink = this.page.inks[chosen.id];
    const strokes = new Set(
      ink?.strokes.filter((stroke) => chosen.strokes.has(stroke.id)).map((stroke) => stroke.id),
    );
    if (!element || !ink || !strokes.size) {
      this.chosen = undefined;
      return;
    }
    this.chosen = { id: chosen.id, strokes };
    this.fill(element);
    this.marks = new Chosen(element, ink, strokes, {
      moved: (dx, dy) => this.shift(dx, dy),
      removed: () => this.discard(),
    });
  }

  /** Moves the chosen strokes, as far as the drawing's sides and top allow. The drawing grows downward to fit. */
  private shift(dx: number, dy: number): void {
    const { chosen } = this;
    const ink = chosen && this.page.inks[chosen.id];
    if (!chosen || !ink) return;
    const bounds = boundsOf(ink.strokes.filter((stroke) => chosen.strokes.has(stroke.id)));
    if (!bounds) return;
    const x = Math.min(Math.max(dx, Math.min(0, -bounds.left)), Math.max(0, WIDE - bounds.right));
    const y = Math.max(dy, Math.min(0, -bounds.top));
    const kept: number[] = [];
    const strokes = ink.strokes.map((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      const moved = shifted(stroke, x, y, strokeId());
      kept.push(moved.id);
      return moved;
    });
    this.edit(chosen.id, strokes, kept);
  }

  /** Keeps what the lasso did to the strokes of the drawing `id`, with `kept` chosen afterward. */
  private edit(id: string, strokes: readonly Stroke[], kept: readonly number[]): void {
    const ink = this.page.inks[id];
    if (!ink) return;
    const before = this.now();
    this.chosen = kept.length ? { id, strokes: new Set(kept) } : undefined;
    const height = Math.max(
      ink.height,
      tall(lowest({ height: ink.height, strokes: [...strokes] })),
    );
    this.drew(id, { height, strokes: [...strokes] }, before);
  }
}
