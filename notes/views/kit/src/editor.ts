// The lines of one page. The browser handles typing within a line; this file handles everything that spans lines
// (Return, joining, pasting, tasks, undo) and hands pencil gestures to the drawings.
//
// Each run of text lines is its own editable element and drawings sit between the runs, outside any editable
// element: a system's handwriting recognition takes over a pencil wherever text can be edited.

import type { Ink } from "@notes/contract";
import { say } from "@notes/words";
import { capture, erases, NEW_DRAWING, redrawn } from "./drawing";
import { picture } from "./ink";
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

export type Inks = Readonly<Record<string, Ink>>;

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

interface Stroke {
  /** The ID of the drawing under the pencil. */
  readonly id: string;
  cancel(): void;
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
  private readonly hooks: Hooks;
  private page: Page = { lines: [BLANK], inks: {} };
  private elements: HTMLElement[] = [];
  private past: Moment[] = [];
  private future: Moment[] = [];
  private typedAt = 0;
  private composing = false;
  private armed = -1;
  private stroke: Stroke | undefined;
  /** The page as another device changed it while the pencil was down. */
  private held: Page | undefined;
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

  /** Shows another page, or the same page after another device changed it, keeping the caret on its line. */
  show(page: Page, keepCaret: boolean): void {
    if (keepCaret && this.stroke) {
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
    let run: HTMLElement | undefined;
    this.elements = this.page.lines.map((line) => {
      const element = this.element(line);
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
    if (line.kind === "ink") {
      element.dataset.ink = line.text;
      element.tabIndex = 0;
      element.setAttribute("role", "img");
      element.setAttribute("aria-label", say("Drawing"));
      const ink = this.page.inks[line.text];
      if (ink) element.append(picture(ink));
    } else if (line.text) {
      element.textContent = line.text;
    } else {
      element.append(document.createElement("br"));
    }
    return element;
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
      const range = document.createRange();
      if (text) range.setStart(text, Math.min(place.at, text.length));
      else range.setStart(element, 0);
      range.collapse(true);
      selection?.removeAllRanges();
      selection?.addRange(range);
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

  private step(from: Moment[], to: Moment[]): void {
    const moment = from.pop();
    if (!moment) return;
    const here = this.now();
    to.push(here);
    this.page = moment.page;
    this.render();
    // A pencil gesture is remembered without a caret, and the keys need one to step again.
    const caret = moment.caret ?? here.caret;
    if (caret) this.put({ line: Math.min(caret.line, this.page.lines.length - 1), at: caret.at });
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
    if ((pencil || this.stroke) && event.cancelable) event.preventDefault();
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

  /** Draws with a pencil, or erases with its eraser end. Fingers keep scrolling the page. */
  private pencil(down: PointerEvent): void {
    const surface = this.surface(down.target);
    if (!surface || down.pointerType !== "pen" || !this.editable) return;
    if (surface === this.rest && erases(down)) return;
    down.preventDefault();
    if (this.stroke) return;
    const before = this.now();
    const line = surface === this.rest ? this.begin() : this.lineOf(surface);
    const element = this.lineAt(line);
    const id = this.page.lines[line]?.text;
    const ink = id ? this.page.inks[id] : undefined;
    if (!element || !id || !ink) return;
    let over = false;
    const cancel = capture(down, element, ink, (drawn) => {
      over = true;
      this.stroke = undefined;
      this.lifted(id, ink, drawn, before);
    });
    if (!over) this.stroke = { id, cancel };
  }

  /** Drawing a page again removes the element under the pencil, so the gesture ends there and leaves nothing. */
  private abandon(): void {
    const { stroke } = this;
    if (!stroke) return;
    this.stroke = undefined;
    this.held = undefined;
    stroke.cancel();
    if (this.page.inks[stroke.id]?.strokes.length !== 0) return;
    const lines = this.page.lines.filter((line) => line.kind !== "ink" || line.text !== stroke.id);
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
      this.lineAt(line)?.replaceChildren(picture(ink));
    } else {
      const lines = this.page.lines.toSpliced(line, 1);
      const caret = this.typing();
      this.page = { lines: lines.length ? lines : [BLANK], inks: this.page.inks };
      this.render();
      if (caret) this.put({ line: caret.line - (caret.line > line ? 1 : 0), at: caret.at }, false);
    }
    if (alike(this.page, before.page)) return;
    this.remember(before);
    this.hooks.changed(true);
  }
}
