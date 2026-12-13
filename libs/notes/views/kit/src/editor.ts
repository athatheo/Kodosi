import type { Color, FileMeta, Ink, Paper, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { fileBadge, formatBytes, isImageMime, showLightbox } from "./attachments";
import type { LoadedFile } from "./book";
import { splice, type TextStep } from "./changes";
import { arrange, button, composingKey, iconButton, make } from "./dom";
import { capture, captureShape, erases, finished, NEW_DRAWING, redrawn, tall } from "./drawing";
import {
  inDrawing,
  type Nib,
  type Point,
  redraw,
  resize,
  sameInks,
  scaleOf,
  sheet,
  strokeId,
  WIDE,
} from "./ink";
import { renderInline } from "./inline";
import { Chosen, loop } from "./lasso";
import {
  type Change,
  cut,
  ended,
  indentLine,
  insert,
  isListKind,
  isNonEditableBlock,
  joinBack,
  joinForward,
  type Line,
  type LineKind,
  nearest,
  type Place,
  print,
  printSingleLine,
  setLineKind,
  split,
  toggled,
  typed,
  words,
} from "./lines";
import { FIRST, type Mode, nibOf, type PaperKind, type ShapeKind } from "./pens";
import { boundsOf, lowest, recolored, shifted } from "./shapes";
import { defaultTableLines, renderTableBlock } from "./table";
import type { InlineFormat, InsertAction } from "./toolbar";

type Inks = Readonly<Record<string, Ink>>;
type Files = Readonly<Record<string, FileMeta>>;

export interface Page {
  readonly lines: readonly Line[];
  readonly inks: Inks;
  readonly files: Files;
}

interface Hooks {
  changed(step?: TextStep): void;
  copied(line: number): void;
  getFile(id: string): LoadedFile | undefined;
  saveFile(id: string, meta: FileMeta): void;
  showFile?: ((path: string) => void) | undefined;
  attachFiles(files: readonly File[]): void;
  pasteClipboardImage?: (() => void) | undefined;
  linkClicked(url: string): void;
  selectionChanged(): void;
  typed(): void;
  slashChanged(query: string | undefined, anchor: DOMRect | undefined): void;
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
  readonly id: string;
  cancel(): void;
}

interface Hosted {
  readonly id: string;
  readonly ink: Ink;
  readonly before: Moment;
  readonly view: ReturnType<typeof scaleOf>;
  readonly nib: Nib;
}

interface Lassoed {
  readonly id: string;
  readonly strokes: ReadonlySet<number>;
}

const MOST_UNDO = 200;
const TYPING_PAUSE = 800;
const BLANK: Line = { kind: "text", text: "" };
const INLINE_SYNTAX = /(\*\*|~~|`|\*[^*\s]|https?:\/\/|\[[^\]]+\]\(http)/;

function sameFiles(one: Files, other: Files): boolean {
  const keys = Object.keys(one);
  if (keys.length !== Object.keys(other).length) return false;
  return keys.every((k) => {
    const a = one[k];
    const b = other[k];
    return (
      a &&
      b &&
      a.name === b.name &&
      a.mime === b.mime &&
      a.size === b.size &&
      a.localPath === b.localPath
    );
  });
}

function alike(one: Page, other: Page): boolean {
  return (
    one.lines.length === other.lines.length &&
    one.lines.every(
      (line, at) =>
        line.kind === other.lines[at]?.kind &&
        line.text === other.lines[at]?.text &&
        line.indent === other.lines[at]?.indent &&
        line.ordinal === other.lines[at]?.ordinal &&
        line.lang === other.lines[at]?.lang,
    ) &&
    sameInks(one.inks, other.inks) &&
    sameFiles(one.files, other.files)
  );
}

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

function isBlockElement(node: unknown): boolean {
  if (!(node instanceof HTMLElement)) return false;
  const k = node.dataset.kind;
  return k === "ink" || k === "file" || k === "hr" || k === "code" || k === "table-block";
}

function isTextLine(line: Line): boolean {
  return !isNonEditableBlock(line) && line.kind !== "code" && line.kind !== "table";
}

function tidy(element: HTMLElement): boolean {
  const only = element.childNodes.length === 1 ? element.firstChild : null;
  if (only instanceof Text) return only.data !== "" && !only.data.includes("\n");
  return only instanceof HTMLElement && only.tagName === "BR";
}

export function canonicalPage(lines: readonly Line[], inks: Inks, files: Files): Page {
  const safeLines = lines.length ? lines : [BLANK];
  let nextInks = inks;
  const inkKeys = Object.keys(inks);
  if (inkKeys.length) {
    const shownInk = new Set<string>();
    for (const line of safeLines) {
      if (line.kind === "ink") shownInk.add(line.text);
    }
    if (inkKeys.some((id) => !shownInk.has(id))) {
      const pruned: Record<string, Ink> = {};
      for (const id of inkKeys) {
        const ink = inks[id];
        if (ink && shownInk.has(id)) pruned[id] = ink;
      }
      nextInks = pruned;
    }
  }
  let nextFiles = files;
  const fileKeys = Object.keys(files);
  if (fileKeys.length) {
    const shownFiles = new Set<string>();
    for (const line of safeLines) {
      if (line.kind === "file") shownFiles.add(line.text);
    }
    if (fileKeys.some((id) => !shownFiles.has(id))) {
      const pruned: Record<string, FileMeta> = {};
      for (const id of fileKeys) {
        const file = files[id];
        if (file && shownFiles.has(id)) pruned[id] = file;
      }
      nextFiles = pruned;
    }
  }
  return { lines: safeLines, inks: nextInks, files: nextFiles };
}

export class Editor {
  readonly root = document.createElement("div");
  readonly rest = document.createElement("div");
  tasks = true;
  drawWithPointer = false;
  searchQuery = "";
  shapeKind: ShapeKind = "line";
  paperKind: PaperKind = undefined;
  nib: Nib = nibOf("pen", FIRST.pen);
  private readonly hooks: Hooks;
  private page: Page = { lines: [BLANK], inks: {}, files: {} };
  private printed:
    | { lines: readonly Line[]; text: string; line: number; offset: number }
    | undefined;
  private typingLine: number | undefined;
  private elements: HTMLElement[] = [];
  private past: Moment[] = [];
  private future: Moment[] = [];
  private typedAt = 0;
  private composing = false;
  private armed = -1;
  private activeLine = -1;
  private doing: Mode = "pen";
  private gesture: Gesture | undefined;
  private hosted: Hosted | undefined;
  private held: Page | undefined;
  private chosen: Lassoed | undefined;
  private marks: Chosen | undefined;
  private drawings = new Map<string, HTMLElement>();
  private readonly unfilled = new Set<HTMLElement>();
  private filler: IntersectionObserver | undefined;
  private filling = 0;
  scroller: HTMLElement | undefined;
  private editable = true;
  private name = "";

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.className = "lines";
    this.root.setAttribute("role", "group");
    this.rest.className = "rest";
    this.root.addEventListener("beforeinput", (event) => this.before(event));
    this.root.addEventListener("input", (event) => this.onInput(event));
    this.root.addEventListener("keydown", (event) => this.key(event));
    this.root.addEventListener("paste", (event) => this.onPaste(event));
    this.root.addEventListener("compositionstart", () => {
      this.composing = true;
      this.remember();
    });
    this.root.addEventListener("compositionend", () => {
      this.composing = false;
      this.read();
    });
    this.root.addEventListener("focusout", () => {
      requestAnimationFrame(() => {
        if (!this.root.contains(document.activeElement)) {
          this.setActiveLine(-1);
          this.hooks.slashChanged(undefined, undefined);
          this.hooks.selectionChanged();
        }
      });
    });
    document.addEventListener("selectionchange", () => this.onSelectionChange());

    for (const surface of [this.root, this.rest]) {
      surface.addEventListener("pointerdown", (event) => this.pencil(event));
      surface.addEventListener("touchstart", (event) => this.hold(event), { passive: false });
      surface.addEventListener("click", (event) => {
        if (event.pointerType !== "pen" && !this.marks?.holds(event.target)) this.unchoose();
      });
    }
    this.rest.addEventListener("click", (event) => {
      if (event.pointerType !== "pen" && !this.drawWithPointer) this.writeOn();
    });
    this.render();
  }

  get lines(): readonly Line[] {
    return this.page.lines;
  }

  get markdown(): string {
    const lines = this.page.lines;
    if (this.printed?.lines !== lines)
      this.printed = { lines, text: print(lines), line: 0, offset: 0 };
    return this.printed.text;
  }

  get inks(): Inks {
    return this.page.inks;
  }

  get files(): Files {
    return this.page.files;
  }

  get writable(): boolean {
    return this.editable;
  }

  set writable(writable: boolean) {
    if (writable === this.editable) return;
    this.editable = writable;
    if (!writable) this.chosen = undefined;
    // Only text runs and drawing elements survive a render.
    for (const run of this.root.querySelectorAll<HTMLElement>(":scope > .text")) {
      run.contentEditable = String(writable);
    }
    for (const button of this.root.querySelectorAll<HTMLElement>(".ink-grow")) {
      button.hidden = !writable;
    }
    // End any pen gesture and refresh controls even if the page is unchanged.
    this.render();
  }

  set label(name: string) {
    this.name = name;
    this.root.setAttribute("aria-label", name);
    for (const run of this.root.querySelectorAll(":scope > .text"))
      run.setAttribute("aria-label", name);
  }

  get mode(): Mode {
    return this.doing;
  }

  set mode(mode: Mode) {
    this.doing = mode;
    if (mode !== "lasso") this.unchoose();
  }

  get canUndo(): boolean {
    return this.editable && this.past.length > 0;
  }

  get canRedo(): boolean {
    return this.editable && this.future.length > 0;
  }

  undo(): void {
    this.step(this.past, this.future, false);
  }

  redo(): void {
    this.step(this.future, this.past, false);
  }

  setSearchQuery(query: string): void {
    if (this.searchQuery === query) return;
    this.searchQuery = query;
    this.refreshPreviews();
  }

  refreshFile(id: string): void {
    for (let i = 0; i < this.page.lines.length; i += 1) {
      const line = this.page.lines[i];
      if (line?.kind !== "file" || line.text !== id) continue;
      const old = this.elements[i];
      if (!old?.parentElement) continue;
      const fresh = this.fileBlock(id, i);
      old.replaceWith(fresh);
      this.elements[i] = fresh;
    }
  }

  activeKind(): LineKind | undefined {
    const idx = this.current();
    return idx === undefined ? undefined : this.page.lines[idx]?.kind;
  }

  selectedText(): string {
    const sel = this.selected();
    if (sel && !sel.collapsed) {
      let touchesPreview = false;
      for (let i = sel.from.line; i <= sel.to.line; i += 1) {
        if (this.elements[i]?.dataset.preview === "true") {
          touchesPreview = true;
          break;
        }
      }
      if (!touchesPreview) {
        return words(this.page.lines, sel.from, ended(this.page.lines, sel.from, sel.to));
      }
    }
    const native = getSelection();
    if (
      native &&
      !native.isCollapsed &&
      native.anchorNode &&
      this.root.contains(native.anchorNode)
    ) {
      return native.toString();
    }
    return "";
  }

  selectionRect(): DOMRect | undefined {
    const sel = getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount || !sel.anchorNode) return undefined;
    if (!this.root.contains(sel.anchorNode)) return undefined;
    const rect = sel.getRangeAt(0).getBoundingClientRect();
    return rect.width > 0 || rect.height > 0 ? rect : undefined;
  }

  applyInline(fmt: InlineFormat): void {
    if (!this.editable) return;
    const sel = this.selected();
    if (!sel) return;
    const markers: Record<InlineFormat, string> = {
      bold: "**",
      italic: "*",
      strike: "~~",
      code: "`",
    };
    const m = markers[fmt];
    const { from, to } = sel;
    if (from.line !== to.line) return;
    const line = this.page.lines[from.line];
    if (!line || !isTextLine(line)) return;
    const before = line.text.slice(0, from.at);
    const chosen = line.text.slice(from.at, to.at);
    const after = line.text.slice(to.at);

    let nextText: string;
    let nextAt: number;
    if (chosen.startsWith(m) && chosen.endsWith(m) && chosen.length >= m.length * 2) {
      const inner = chosen.slice(m.length, -m.length);
      nextText = before + inner + after;
      nextAt = from.at + inner.length;
    } else if (before.endsWith(m) && after.startsWith(m)) {
      nextText = before.slice(0, -m.length) + chosen + after.slice(m.length);
      nextAt = from.at - m.length + chosen.length;
    } else {
      nextText = `${before}${m}${chosen}${m}${after}`;
      nextAt = chosen ? to.at + m.length * 2 : from.at + m.length;
    }
    const nextLines = this.page.lines.map((l, i) =>
      i === from.line ? { ...l, text: nextText } : l,
    );
    this.apply({ lines: nextLines, caret: { line: from.line, at: nextAt } });
  }

  applyBlock(action: InsertAction, stripSlash = false): void {
    if (!this.editable) return;
    const sel = this.selected();
    const index = sel?.to.line ?? this.current() ?? Math.max(0, this.page.lines.length - 1);
    let lines = [...this.page.lines];
    if (stripSlash) {
      const target = lines[index];
      if (target && target.kind === "text" && target.text.startsWith("/")) {
        lines[index] = { kind: "text", text: "" };
      }
    }

    if (action === "table") {
      const tableLines: Line[] = defaultTableLines().map((t) => ({ kind: "table", text: t }));
      const cur = lines[index];
      if (cur && cur.kind === "text" && cur.text.trim() === "") {
        lines.splice(index, 1, ...tableLines, BLANK);
      } else {
        lines.splice(index + 1, 0, ...tableLines, BLANK);
      }
      this.apply(
        { lines, caret: { line: Math.min(index + tableLines.length, lines.length - 1), at: 0 } },
        false,
      );
      requestAnimationFrame(() => {
        const firstCell = this.root.querySelector<HTMLElement>(
          ".md-table th[data-r='-1'][data-c='0']",
        );
        firstCell?.focus();
      });
      return;
    }

    if (action === "ink") {
      this.insertDrawingAt(index, lines);
      return;
    }

    if (action === "timestamp") {
      const stamp = new Intl.DateTimeFormat(undefined, {
        dateStyle: "medium",
        timeStyle: "short",
      }).format(new Date());
      const cur = lines[index];
      if (cur && isTextLine(cur)) {
        const at = stripSlash ? 0 : (sel?.to.at ?? cur.text.length);
        const text = cur.text.slice(0, at) + stamp + cur.text.slice(at);
        lines[index] = { ...cur, text };
        this.apply({ lines, caret: { line: index, at: at + stamp.length } });
      }
      return;
    }

    if (action === "file") return;

    const updated = setLineKind(lines, index, action);
    const caretLine = action === "hr" ? Math.min(index + 1, updated.length - 1) : index;
    const caretAt = action === "hr" ? 0 : (updated[caretLine]?.text.length ?? 0);
    this.apply({ lines: updated, caret: { line: caretLine, at: caretAt } }, action !== "code");
    if (action === "code") {
      requestAnimationFrame(() => {
        const codeEl = this.lineAt(index)?.querySelector<HTMLElement>(".code-body");
        codeEl?.focus();
      });
    }
  }

  clearSlash(): void {
    if (!this.editable) return;
    const sel = this.selected();
    const index = sel?.to.line ?? this.current();
    if (index === undefined) return;
    const target = this.page.lines[index];
    if (target && target.kind === "text" && target.text.startsWith("/")) {
      const next = this.page.lines.map((l, i) =>
        i === index ? { kind: "text" as const, text: "" } : l,
      );
      this.apply({ lines: next, caret: { line: index, at: 0 } });
    }
  }

  insertSketch(): void {
    if (!this.editable) return;
    const index = this.current() ?? Math.max(0, this.page.lines.length - 1);
    this.insertDrawingAt(index, [...this.page.lines]);
  }

  setPaper(paper: Paper | undefined): void {
    this.paperKind = paper;
    const inkLines = this.page.lines.filter((l) => l.kind === "ink");
    if (!inkLines.length || !this.editable) return;
    const focused = this.current();
    const targetId =
      (focused !== undefined && this.page.lines[focused]?.kind === "ink"
        ? this.page.lines[focused]?.text
        : undefined) ?? inkLines.at(-1)?.text;
    if (!targetId) return;
    const existing = this.page.inks[targetId];
    if (!existing || existing.paper === paper) return;
    this.remember();
    const updated: Ink = {
      height: existing.height,
      strokes: existing.strokes,
      ...(paper ? { paper } : {}),
    };
    this.page = { ...this.page, inks: { ...this.page.inks, [targetId]: updated } };
    this.render();
    this.hooks.changed();
  }

  activePaper(): Paper | undefined {
    const inkLine = this.page.lines.findLast((l) => l.kind === "ink");
    return inkLine ? this.page.inks[inkLine.text]?.paper : this.paperKind;
  }

  private insertDrawingAt(index: number, baseLines: Line[]): void {
    const id = crypto.randomUUID().slice(0, 8);
    const cur = baseLines[index];
    const insertAt = cur && cur.kind === "text" && cur.text.trim() === "" ? index : index + 1;
    const deleteCount = cur && cur.kind === "text" && cur.text.trim() === "" ? 1 : 0;
    baseLines.splice(insertAt, deleteCount, { kind: "ink", text: id }, BLANK);
    this.remember();
    this.page = {
      lines: baseLines,
      inks: {
        ...this.page.inks,
        [id]: {
          height: NEW_DRAWING,
          strokes: [],
          ...(this.paperKind ? { paper: this.paperKind } : {}),
        },
      },
      files: this.page.files,
    };
    this.render();
    this.lineAt(insertAt)?.scrollIntoView({ block: "nearest" });
    this.hooks.changed();
  }

  insertAttachment(id: string, meta: FileMeta): void {
    if (!this.editable) return;
    const index = this.current() ?? Math.max(0, this.page.lines.length - 1);
    const lines = [...this.page.lines];
    const cur = lines[index];
    const replaceEmpty = cur && cur.kind === "text" && cur.text.trim() === "";
    const insertAt = replaceEmpty ? index : index + 1;
    lines.splice(insertAt, replaceEmpty ? 1 : 0, { kind: "file", text: id }, BLANK);
    this.remember();
    this.page = {
      lines,
      inks: this.page.inks,
      files: { ...this.page.files, [id]: meta },
    };
    this.render();
    this.put({ line: Math.min(insertAt + 1, lines.length - 1), at: 0 });
    this.hooks.changed();
  }

  paint(color: Color | undefined): boolean {
    const { chosen } = this;
    const ink = chosen && this.page.inks[chosen.id];
    if (!chosen || !ink) return false;
    const kept: number[] = [];
    const strokes = ink.strokes.map((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      const next = stroke.tool === "marker" ? (color ?? stroke.color) : color;
      const painted = next === stroke.color ? stroke : recolored(stroke, next, strokeId());
      kept.push(painted.id);
      return painted;
    });
    this.edit(chosen.id, strokes, kept);
    return true;
  }

  discard(): void {
    const { chosen } = this;
    const ink = chosen && this.page.inks[chosen.id];
    if (!chosen || !ink) return;
    this.edit(
      chosen.id,
      ink.strokes.filter((stroke) => !chosen.strokes.has(stroke.id)),
      [],
    );
  }

  get drawingWidth(): number {
    const svg = this.root.querySelector(":scope > .ln[data-kind='ink'] > svg");
    if (svg) return svg.getBoundingClientRect().width;
    const run = this.root.querySelector(":scope > .text");
    return (
      this.root.clientWidth - (run ? Number.parseFloat(getComputedStyle(run).marginInlineStart) : 0)
    );
  }

  penDown(x: number, y: number): void {
    const surface = this.surface(document.elementFromPoint(x, y));
    if (!surface || !this.editable || this.gesture) return;
    this.unchoose();
    const before = this.now();
    const line = surface === this.rest ? this.begin() : this.lineOf(surface);
    const id = this.page.lines[line]?.text;
    const ink = id ? this.page.inks[id] : undefined;
    const svg = this.lineAt(line)?.querySelector("svg");
    if (!id || !ink || !svg) return;
    this.hosted = { id, ink, before, view: scaleOf(svg), nib: this.nib };
    this.gesture = {
      id,
      cancel: () => {
        this.hosted = undefined;
      },
    };
  }

  penUp(points: readonly Point[], straight: boolean): void {
    const { hosted } = this;
    if (!hosted) return;
    [this.hosted, this.gesture] = [undefined, undefined];
    const { view } = hosted;
    const drawn =
      view.scale && points.length
        ? finished(
            hosted.ink,
            points.map((point) => inDrawing(view, point.x, point.y, point.p)),
            hosted.nib,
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

  unchoose(): boolean {
    if (!this.chosen) return false;
    this.chosen = undefined;
    this.mark();
    return true;
  }

  show(page: Page, keepCaret: boolean): void {
    const clean = canonicalPage(page.lines, page.inks, page.files);
    if (keepCaret && this.gesture) {
      this.held = clean;
      return;
    }
    if (keepCaret && alike(clean, this.page)) return;
    const caret = keepCaret ? this.selected()?.to : undefined;
    const line = caret ? this.page.lines[caret.line] : undefined;
    if (
      !keepCaret &&
      document.activeElement instanceof HTMLElement &&
      this.root.contains(document.activeElement)
    )
      document.activeElement.blur();
    this.page = clean;
    [this.past, this.future] = [[], []];
    this.activeLine = keepCaret ? (caret?.line ?? -1) : -1;
    this.render();
    if (!caret || !line) return;
    const near = nearest(clean.lines, line, caret.line);
    const at =
      near >= 0 && Math.abs(near - caret.line) <= 8
        ? near
        : Math.min(caret.line, clean.lines.length - 1);
    this.put({ line: at, at: Math.min(caret.at, clean.lines[at]?.text.length ?? 0) });
  }

  focusEnd(): void {
    const last = this.page.lines.findLastIndex((line) => isTextLine(line));
    if (last >= 0) this.put({ line: last, at: this.page.lines[last]?.text.length ?? 0 });
  }

  focusStart(): void {
    const first = this.page.lines.findIndex((line) => isTextLine(line));
    if (first >= 0) this.put({ line: first, at: 0 });
  }

  reveal(): void {
    const line = this.current();
    if (line !== undefined) this.elements[line]?.scrollIntoView({ block: "nearest" });
  }

  current(): number | undefined {
    const active = document.activeElement;
    if (
      active instanceof HTMLElement &&
      isBlockElement(active) &&
      active.parentElement === this.root
    )
      return this.lineOf(active);
    return active && this.root.contains(active) ? this.selected()?.to.line : undefined;
  }

  toggle(line: number): void {
    if (!this.tasks) return;
    const focused = this.root.contains(document.activeElement);
    const caret = this.selected()?.to ?? { line, at: 0 };
    const top = this.scroller?.scrollTop;
    this.apply({ lines: toggled(this.page.lines, line), caret }, focused, false);
    if (this.scroller && top !== undefined) this.scroller.scrollTop = top;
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

  private onSelectionChange(): void {
    this.clampCaretIntoLine();
    const sel = this.selected();
    if (sel) {
      if (sel.collapsed) this.setActiveLine(sel.to.line);
      this.checkSlash(sel);
    } else {
      this.hooks.slashChanged(undefined, undefined);
    }
    this.hooks.selectionChanged();
  }

  /** Prevents the browser from placing a collapsed caret directly inside `.text` outside any `.ln`. */
  private clampCaretIntoLine(): void {
    const selection = getSelection();
    if (!selection || !selection.isCollapsed || !selection.anchorNode) return;
    const node = selection.anchorNode;
    if (!(node instanceof HTMLElement) || !node.classList.contains("text")) return;
    if (!this.root.contains(node)) return;
    const children = [...node.children].filter((c): c is HTMLElement => c instanceof HTMLElement);
    if (!children.length) return;
    const at = Math.min(selection.anchorOffset, children.length - 1);
    const target = children[at] ?? children[0];
    if (!target) return;
    const lineIndex = this.elements.indexOf(target);
    if (lineIndex >= 0) this.put({ line: lineIndex, at: 0 }, false);
  }

  private setActiveLine(next: number): void {
    if (next === this.activeLine) return;
    const prev = this.activeLine;
    this.activeLine = next;
    if (prev >= 0) this.syncLineDisplay(prev, false);
    if (next >= 0) this.syncLineDisplay(next, true);
  }

  private refreshPreviews(): void {
    for (let i = 0; i < this.page.lines.length; i += 1) {
      if (i !== this.activeLine) this.syncLineDisplay(i, false);
    }
  }

  private syncLineDisplay(index: number, raw: boolean): void {
    const line = this.page.lines[index];
    const el = this.elements[index];
    if (!line || !el || !isTextLine(line)) return;
    const needsRich = !raw && (INLINE_SYNTAX.test(line.text) || this.searchQuery.length > 0);
    if (!needsRich) {
      if (el.dataset.preview === "true") {
        delete el.dataset.preview;
        const sel = this.selected();
        const at = sel?.to.line === index ? sel.to.at : undefined;
        if (line.text) el.textContent = line.text;
        else el.replaceChildren(document.createElement("br"));
        if (at !== undefined && document.activeElement?.contains(el)) {
          this.put({ line: index, at: Math.min(at, line.text.length) }, false);
        }
      }
      return;
    }
    el.dataset.preview = "true";
    el.replaceChildren(
      renderInline(
        line.text,
        {
          onLink: (url) => this.hooks.linkClicked(url),
        },
        this.searchQuery,
      ),
    );
  }

  private checkSlash(sel: Selected): void {
    if (!sel.collapsed || !this.editable) {
      this.hooks.slashChanged(undefined, undefined);
      return;
    }
    const line = this.page.lines[sel.to.line];
    if (!line || line.kind !== "text" || !line.text.startsWith("/") || line.text.includes(" ")) {
      this.hooks.slashChanged(undefined, undefined);
      return;
    }
    const el = this.elements[sel.to.line];
    const rect = el?.getBoundingClientRect();
    this.hooks.slashChanged(line.text.slice(1), rect);
  }

  private disarm(): void {
    if (this.armed < 0) return;
    this.lineAt(this.armed)?.classList.remove("armed");
    this.armed = -1;
  }

  private render(): void {
    this.abandon();
    this.disarm();
    const runs = [...this.root.querySelectorAll<HTMLElement>(":scope > .text")];
    const children: HTMLElement[] = [];
    const drawings = this.drawings;
    this.drawings = new Map();
    let run: HTMLElement | undefined;
    const elems: HTMLElement[] = new Array(this.page.lines.length);

    let i = 0;
    while (i < this.page.lines.length) {
      const line = this.page.lines[i] ?? BLANK;

      if (line.kind === "table") {
        run = undefined;
        const start = i;
        const rawTable: string[] = [];
        while (i < this.page.lines.length && this.page.lines[i]?.kind === "table") {
          rawTable.push(this.page.lines[i]?.text ?? "");
          i += 1;
        }
        const end = i;
        const widget = renderTableBlock(rawTable, this.editable, {
          onChange: (updated) => {
            const curStart = this.elements.indexOf(widget);
            if (curStart < 0) return;
            const curLines = [...this.page.lines];
            let curEnd = curStart;
            while (curEnd < curLines.length && curLines[curEnd]?.kind === "table") curEnd += 1;
            const span = curEnd - curStart;
            const replacement: Line[] = updated.map((t) => ({ kind: "table", text: t }));
            if (replacement.length !== span) this.remember();
            curLines.splice(curStart, span, ...replacement);
            this.page = { ...this.page, lines: curLines };
            // Keep element mapping in sync without tearing down the focused table widget.
            const mapped = new Array(replacement.length).fill(widget) as HTMLElement[];
            this.elements.splice(curStart, span, ...mapped);
            this.hooks.changed();
          },
          onRemove: () => {
            const curStart = this.elements.indexOf(widget);
            if (curStart < 0) return;
            let curEnd = curStart;
            while (curEnd < this.page.lines.length && this.page.lines[curEnd]?.kind === "table") {
              curEnd += 1;
            }
            const nextLines = [...this.page.lines];
            nextLines.splice(curStart, curEnd - curStart);
            this.apply({
              lines: nextLines.length ? nextLines : [BLANK],
              caret: { line: Math.max(0, curStart - 1), at: 0 },
            });
          },
          onExit: (dir) => {
            const curStart = this.elements.indexOf(widget);
            if (curStart < 0) return;
            if (dir < 0) {
              const target = Math.max(0, curStart - 1);
              this.put({ line: target, at: this.page.lines[target]?.text.length ?? 0 });
            } else {
              let curEnd = curStart;
              while (curEnd < this.page.lines.length && this.page.lines[curEnd]?.kind === "table") {
                curEnd += 1;
              }
              if (curEnd < this.page.lines.length) {
                this.put({ line: curEnd, at: 0 });
              } else {
                this.apply({ lines: [...this.page.lines, BLANK], caret: { line: curEnd, at: 0 } });
              }
            }
          },
        });
        children.push(widget);
        for (let k = start; k < end; k += 1) elems[k] = widget;
        continue;
      }

      if (line.kind === "ink") {
        run = undefined;
        const el = this.drawing(line.text, drawings);
        children.push(el);
        elems[i] = el;
        i += 1;
        continue;
      }

      if (line.kind === "file") {
        run = undefined;
        const el = this.fileBlock(line.text, i);
        children.push(el);
        elems[i] = el;
        i += 1;
        continue;
      }

      if (line.kind === "hr") {
        run = undefined;
        const el = make("div", "ln hr-block");
        el.dataset.kind = "hr";
        el.tabIndex = 0;
        el.setAttribute("role", "separator");
        el.append(document.createElement("hr"));
        if (this.editable) {
          const del = iconButton("hr-del", "close", say("Remove"));
          del.addEventListener("pointerdown", (e) => e.preventDefault());
          del.addEventListener("click", (e) => {
            e.stopPropagation();
            this.removeLineAt(this.lineOf(el));
          });
          el.append(del);
        }
        children.push(el);
        elems[i] = el;
        i += 1;
        continue;
      }

      if (line.kind === "code") {
        run = undefined;
        const el = this.codeBlock(line, i);
        children.push(el);
        elems[i] = el;
        i += 1;
        continue;
      }

      if (!run) {
        run = runs.shift() ?? this.run();
        run.replaceChildren();
        children.push(run);
      }
      const el = this.element(line, i);
      run.append(el);
      elems[i] = el;
      i += 1;
    }

    this.elements = elems;
    arrange(this.root, children);
    for (const element of this.unfilled) {
      if (element.isConnected) continue;
      this.unfilled.delete(element);
      this.filler?.unobserve(element);
    }
    this.mark();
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

  private element(line: Line, index: number): HTMLElement {
    const element = document.createElement("div");
    element.className = "ln";
    element.dataset.kind = line.kind;
    if (line.indent) element.dataset.indent = String(line.indent);
    if (line.kind === "ol") element.dataset.ordinal = String(line.ordinal ?? 1);
    const shouldPreview =
      index !== this.activeLine && (INLINE_SYNTAX.test(line.text) || this.searchQuery.length > 0);
    if (shouldPreview) {
      element.dataset.preview = "true";
      element.append(
        renderInline(
          line.text,
          {
            onLink: (url) => this.hooks.linkClicked(url),
          },
          this.searchQuery,
        ),
      );
    } else if (line.text) {
      element.textContent = line.text;
    } else {
      element.append(document.createElement("br"));
    }
    return element;
  }

  private codeBlock(line: Line, index: number): HTMLElement {
    const wrap = make("div", "ln code-block");
    wrap.dataset.kind = "code";
    wrap.tabIndex = 0;

    const head = make("div", "code-head");
    const langInput = document.createElement("input");
    langInput.className = "code-lang";
    langInput.type = "text";
    langInput.value = line.lang ?? "";
    langInput.placeholder = say("Code");
    langInput.disabled = !this.editable;
    langInput.addEventListener("input", () => {
      const idx = this.lineOf(wrap);
      if (idx < 0) return;
      const cur = this.page.lines[idx];
      if (!cur) return;
      const lang = langInput.value.trim();
      const updated = this.page.lines.map((l, at) =>
        at === idx
          ? lang
            ? { kind: "code" as const, text: cur.text, lang }
            : { kind: "code" as const, text: cur.text }
          : l,
      );
      this.page = { ...this.page, lines: updated };
      this.hooks.changed();
    });

    const actions = make("div", "code-actions");
    const copyBtn = iconButton("code-btn", "copy", say("Copy code"));
    copyBtn.addEventListener("click", () => {
      const idx = this.lineOf(wrap);
      if (idx >= 0) this.hooks.copied(idx);
    });
    actions.append(copyBtn);
    if (this.editable) {
      const delBtn = iconButton("code-btn danger", "trash", say("Remove"));
      delBtn.addEventListener("click", () => {
        const idx = this.lineOf(wrap);
        if (idx < 0) return;
        const left = this.page.lines.toSpliced(idx, 1);
        this.apply({
          lines: left.length ? left : [BLANK],
          caret: { line: Math.max(0, idx - 1), at: 0 },
        });
      });
      actions.append(delBtn);
    }
    head.append(langInput, actions);

    const body = document.createElement("pre");
    body.className = "code-body";
    body.textContent = line.text;
    if (this.editable) {
      body.contentEditable = "plaintext-only";
      body.addEventListener("input", () => {
        const idx = this.lineOf(wrap);
        if (idx < 0) return;
        const cur = this.page.lines[idx];
        if (!cur) return;
        const updated = this.page.lines.map((l, at) =>
          at === idx ? { ...cur, text: body.textContent ?? "" } : l,
        );
        this.page = { ...this.page, lines: updated };
        this.hooks.changed();
      });
      body.addEventListener("keydown", (event) => {
        if (composingKey(event)) return;
        if (event.key === "Tab") {
          event.preventDefault();
          document.execCommand("insertText", false, "  ");
        } else if (event.key === "Backspace" && (body.textContent ?? "") === "") {
          event.preventDefault();
          const idx = this.lineOf(wrap);
          if (idx >= 0) {
            const left = this.page.lines.toSpliced(idx, 1, BLANK);
            this.apply({ lines: left, caret: { line: idx, at: 0 } });
          }
        }
      });
    }

    wrap.append(head, body);
    void index;
    return wrap;
  }

  private fileBlock(id: string, _index: number): HTMLElement {
    const meta = this.page.files[id] ?? {
      name: say("Attachment"),
      mime: "application/octet-stream",
      size: 0,
    };
    const loaded = this.hooks.getFile(id);
    const wrap = make("div", "ln file-block");
    wrap.dataset.kind = "file";
    wrap.dataset.file = id;
    wrap.tabIndex = 0;

    if (isImageMime(meta.mime, meta.name) && loaded?.data) {
      const src = `data:${loaded.mime || meta.mime};base64,${loaded.data}`;
      wrap.classList.add("is-image");
      const img = document.createElement("img");
      img.className = "file-img";
      img.src = src;
      img.alt = meta.name;
      img.addEventListener("click", () => {
        showLightbox(meta.name, src, () => this.hooks.saveFile(id, meta));
      });
      const overlay = make("div", "file-img-bar");
      overlay.append(make("span", "file-img-name", `${meta.name} · ${formatBytes(meta.size)}`));
      const btns = make("div", "file-actions");
      const saveBtn = iconButton("file-btn", "download", say("Save file"));
      saveBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        this.hooks.saveFile(id, meta);
      });
      btns.append(saveBtn);
      if (this.editable) {
        const delBtn = iconButton("file-btn danger", "trash", say("Remove"));
        delBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          this.removeLineAt(this.lineOf(wrap));
        });
        btns.append(delBtn);
      }
      overlay.append(btns);
      wrap.append(img, overlay);
      return wrap;
    }

    const card = make("div", "file-card");
    const badge = make("span", "file-badge", fileBadge(meta.mime, meta.name));
    const info = make("div", "file-info");
    info.append(make("span", "file-name", meta.name));
    const details = meta.localPath
      ? `${formatBytes(meta.size)} · ${meta.localPath}`
      : formatBytes(meta.size);
    info.append(make("span", "file-meta", details));

    const actions = make("div", "file-actions");
    const path = meta.localPath;
    const showFile = this.hooks.showFile;
    if (path && showFile) {
      const showBtn = iconButton("file-btn", "folder", say("Show in folder"));
      showBtn.addEventListener("click", () => showFile(path));
      actions.append(showBtn);
    }
    if (loaded?.data) {
      const saveBtn = iconButton("file-btn", "download", say("Save file"));
      saveBtn.addEventListener("click", () => this.hooks.saveFile(id, meta));
      actions.append(saveBtn);
    }
    if (this.editable) {
      const delBtn = iconButton("file-btn danger", "trash", say("Remove"));
      delBtn.addEventListener("click", () => this.removeLineAt(this.lineOf(wrap)));
      actions.append(delBtn);
    }
    card.append(badge, info, actions);
    wrap.append(card);
    return wrap;
  }

  private removeLineAt(line: number): void {
    if (line < 0 || !this.editable) return;
    const left = this.page.lines.toSpliced(line, 1);
    const before = left.findLastIndex((other, at) => at < line && isTextLine(other));
    const caret =
      before >= 0 ? { line: before, at: left[before]?.text.length ?? 0 } : { line: 0, at: 0 };
    this.apply({ lines: left.length ? left : [BLANK], caret });
  }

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
      const growBtn = button("ink-grow", "+ " + say("More room"));
      growBtn.hidden = !this.editable;
      growBtn.addEventListener("pointerdown", (e) => e.stopPropagation());
      growBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        this.growDrawing(id);
      });
      element.append(growBtn);
    }
    const ink = this.page.inks[id];
    if (ink?.paper) element.dataset.template = ink.paper;
    else delete element.dataset.template;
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

  private growDrawing(id: string): void {
    const ink = this.page.inks[id];
    if (!ink || !this.editable) return;
    this.remember();
    const updated: Ink = {
      height: ink.height + NEW_DRAWING,
      strokes: ink.strokes,
      ...(ink.paper ? { paper: ink.paper } : {}),
    };
    this.page = { ...this.page, inks: { ...this.page.inks, [id]: updated } };
    this.render();
    this.hooks.changed();
  }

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

  private fill(element: HTMLElement): void {
    if (!this.unfilled.delete(element)) return;
    this.filler?.unobserve(element);
    const ink = this.page.inks[element.dataset.ink ?? ""];
    const svg = element.querySelector<SVGSVGElement>(":scope > svg");
    if (ink && svg) redraw(svg, ink);
  }

  private nodes(): Node[] {
    const out: Node[] = [];
    for (const child of this.root.childNodes) {
      if (child instanceof HTMLElement && child.classList.contains("text")) {
        out.push(...child.childNodes);
      } else if (child instanceof HTMLElement && child.dataset.kind === "table-block") {
        let count = 0;
        for (const el of this.elements) {
          if (el === child) count += 1;
        }
        for (let k = 0; k < Math.max(1, count); k += 1) out.push(child);
      } else {
        out.push(child);
      }
    }
    return out;
  }

  private placeOf(node: Node, offset: number, nodes: readonly Node[]): Place | undefined {
    const inside = (node instanceof Element ? node : node.parentElement)?.closest(".ln");
    if (!inside) {
      const child = node.childNodes[Math.min(offset, node.childNodes.length - 1)];
      const line = child ? nodes.indexOf(child) : -1;
      return line < 0 ? undefined : { line, at: 0 };
    }
    const line = nodes.indexOf(inside);
    if (line < 0) return undefined;
    if (isBlockElement(inside)) return { line, at: 0 };
    const before = document.createRange();
    before.selectNodeContents(inside);
    try {
      before.setEnd(node, offset);
    } catch {
      return { line, at: 0 };
    }
    return { line, at: before.toString().length };
  }

  private selected(nodes?: readonly Node[]): Selected | undefined {
    const selection = getSelection();
    if (
      !selection?.anchorNode ||
      !selection.focusNode ||
      !this.root.contains(selection.anchorNode) ||
      selection.anchorNode === this.root
    ) {
      return undefined;
    }
    if (
      selection.anchorNode instanceof Element &&
      selection.anchorNode.closest(".table-wrap, .code-block")
    ) {
      return undefined;
    }
    if (selection.anchorNode.parentElement?.closest(".table-wrap, .code-block")) {
      return undefined;
    }
    nodes ??= this.nodes();
    const anchor = this.placeOf(selection.anchorNode, selection.anchorOffset, nodes);
    const focus = this.placeOf(selection.focusNode, selection.focusOffset, nodes);
    if (!anchor || !focus) return undefined;
    const forward =
      anchor.line < focus.line || (anchor.line === focus.line && anchor.at <= focus.at);
    return {
      from: forward ? anchor : focus,
      to: forward ? focus : anchor,
      collapsed: selection.isCollapsed,
    };
  }

  private put(place: Place, reveal = true): void {
    const element = this.elements[place.line];
    if (!element) return;
    this.setActiveLine(place.line);
    const selection = getSelection();
    if (isBlockElement(element)) {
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

  private apply(change: Change, focus = true, reveal = true): void {
    this.remember();
    this.typedAt = 0;
    this.page = canonicalPage(change.lines, this.page.inks, this.page.files);
    this.activeLine = focus ? change.caret.line : -1;
    this.render();
    if (focus) this.put(change.caret, reveal);
    this.hooks.changed();
  }

  private step(from: Moment[], to: Moment[], focus = true): void {
    if (!this.editable) return;
    const moment = from.pop();
    if (!moment) return;
    const here = this.now();
    to.push(here);
    this.page = moment.page;
    this.activeLine = moment.caret?.line ?? -1;
    this.render();
    const caret = moment.caret ?? here.caret;
    if (focus && caret)
      this.put({ line: Math.min(caret.line, this.page.lines.length - 1), at: caret.at });
    this.hooks.changed();
  }

  private onPaste(event: ClipboardEvent): void {
    if (!this.editable) return;
    const files: File[] = [];
    const seen = new Set<string>();
    const add = (file: File | null) => {
      if (!file) return;
      const key = `${file.name}:${file.size}:${file.type}`;
      if (seen.has(key)) return;
      seen.add(key);
      files.push(file);
    };
    if (event.clipboardData?.files?.length) {
      for (const f of event.clipboardData.files) add(f);
    }
    if (event.clipboardData?.items?.length) {
      for (const item of event.clipboardData.items) {
        if (item.kind === "file") add(item.getAsFile());
      }
    }
    if (files.length) {
      event.preventDefault();
      this.hooks.attachFiles(files);
      return;
    }
    const text = event.clipboardData?.getData("text/plain") ?? "";
    if (!text && this.hooks.pasteClipboardImage) {
      event.preventDefault();
      this.hooks.pasteClipboardImage();
    }
  }

  private onInput(event: Event): void {
    const at = this.typingLine;
    this.typingLine = undefined;
    if (event.target instanceof Element && event.target.closest(".table-wrap, .code-block")) {
      return;
    }
    this.disarm();
    if (at === undefined || !this.readTypedLine(at)) this.read();
    this.hooks.typed();
  }

  private readTypedLine(at: number): boolean {
    const node = this.elements[at];
    const line = this.page.lines[at];
    const selection = getSelection();
    if (
      this.composing ||
      !node ||
      !line ||
      !node.isConnected ||
      !selection?.isCollapsed ||
      !node.contains(selection.anchorNode) ||
      node.dataset.preview === "true" ||
      !tidy(node)
    )
      return false;
    const text = node.textContent ?? "";
    const next = { ...line, text };
    if (!text.isWellFormed() || typed(next, this.tasks) !== next) return false;
    const change = splice(printSingleLine(line), printSingleLine(next));
    if (!change) return true;
    const before = this.markdown;
    const cache = this.printed;
    let offset = cache?.line === at ? cache.offset : 0;
    if (cache?.line !== at) {
      for (let i = 0; i < at; i++) {
        const row = this.page.lines[i];
        if (row) offset += printSingleLine(row).length + 1;
      }
    }
    change.at += offset;
    const lines = this.page.lines.with(at, next);
    this.page = { ...this.page, lines };
    this.printed = {
      lines,
      line: at,
      offset,
      text: before.slice(0, change.at) + change.insert + before.slice(change.at + change.remove),
    };
    this.hooks.changed({ before, splice: change });
    const caret = this.selected(this.elements);
    if (caret) this.checkSlash(caret);
    return true;
  }

  private before(event: InputEvent): void {
    this.typingLine = undefined;
    const type = event.inputType;
    if (this.composing || event.isComposing || type === "insertCompositionText") return;
    if (event.target instanceof Element && event.target.closest(".table-wrap, .code-block")) {
      return;
    }
    this.clampCaretIntoLine();
    if (type === "historyUndo" || type === "historyRedo") {
      event.preventDefault();
      if (type === "historyUndo") this.step(this.past, this.future);
      else this.step(this.future, this.past);
      return;
    }
    const selected = this.selected();
    if (!selected) return;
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
      const files = event.dataTransfer?.files;
      if (files?.length) {
        event.preventDefault();
        this.hooks.attachFiles([...files]);
        return;
      }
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
        if (lines[line + 1]?.kind === "hr") {
          this.apply({ lines: lines.toSpliced(line + 1, 1), caret: { line, at } });
          return;
        }
        const joined = joinForward(lines, line);
        if (joined) this.apply(joined);
        return;
      }
    }
    const now = event.timeStamp;
    if (now - this.typedAt > TYPING_PAUSE) this.remember();
    this.typedAt = now;
    if (
      selected.from.line === selected.to.line &&
      (type === "insertText" || type === "deleteContentBackward" || type === "deleteContentForward")
    ) {
      const at = selected.from.line;
      const node = this.elements[at];
      const line = this.page.lines[at];
      const ranges = event.getTargetRanges();
      if (
        node &&
        line &&
        isTextLine(line) &&
        ranges.length === 1 &&
        ranges.every((r) => node.contains(r.startContainer) && node.contains(r.endContainer))
      )
        this.typingLine = at;
    }
  }

  private back(line: number): void {
    const { lines } = this.page;
    const joined = joinBack(lines, line);
    if (joined) {
      this.apply(joined);
    } else if (lines[line - 1]?.kind === "hr") {
      this.apply({ lines: lines.toSpliced(line - 1, 1), caret: { line: line - 1, at: 0 } });
    } else if (isNonEditableBlock(lines[line - 1]) && this.armed === line - 1) {
      this.apply({ lines: lines.toSpliced(line - 1, 1), caret: { line: line - 1, at: 0 } });
    } else if (isNonEditableBlock(lines[line - 1])) {
      this.armed = line - 1;
      this.lineAt(line - 1)?.classList.add("armed");
    }
  }

  private read(): void {
    const nodes = this.nodes();
    const caret = this.selected(nodes)?.to;
    const kept =
      nodes.length === this.page.lines.length &&
      nodes.every((node, at) => node === this.elements[at]);
    let lines: Line[];
    if (kept) {
      lines = this.page.lines.map((line, at) => {
        if (!isTextLine(line)) return line;
        const node = nodes[at];
        if (node instanceof HTMLElement && node.dataset.preview === "true") return line;
        const text = (node?.textContent ?? "").replaceAll("\n", "");
        return text === line.text ? line : { ...line, text };
      });
    } else {
      lines = [];
      let idx = 0;
      while (idx < nodes.length) {
        const node = nodes[idx];
        if (!(node instanceof HTMLElement)) {
          const stray = (node?.textContent ?? "").replaceAll("\n", "");
          if (stray) {
            const nextEl = nodes[idx + 1];
            const prevLine = lines.at(-1);
            if (prevLine && isTextLine(prevLine)) {
              lines[lines.length - 1] = { ...prevLine, text: prevLine.text + stray };
            } else if (nextEl instanceof HTMLElement && !isBlockElement(nextEl)) {
              // Merge stray text before first line into that line rather than splitting vertically.
              nextEl.textContent = stray + (nextEl.textContent ?? "");
            } else {
              lines.push({ kind: "text", text: stray });
            }
          }
          idx += 1;
          continue;
        }
        const kind = node.dataset.kind;
        if (kind === "table-block") {
          const origIdx = this.elements.indexOf(node);
          while (origIdx >= 0 && idx < nodes.length && nodes[idx] === node) {
            const mapped = this.page.lines[origIdx + (idx - nodes.indexOf(node))];
            if (mapped?.kind === "table") lines.push(mapped);
            idx += 1;
          }
          continue;
        }
        if (kind === "ink") {
          if (node.dataset.ink) lines.push({ kind: "ink", text: node.dataset.ink });
          idx += 1;
          continue;
        }
        if (kind === "file") {
          if (node.dataset.file) lines.push({ kind: "file", text: node.dataset.file });
          idx += 1;
          continue;
        }
        if (kind === "hr") {
          lines.push({ kind: "hr", text: "" });
          idx += 1;
          continue;
        }
        if (kind === "code") {
          const body = node.querySelector(".code-body")?.textContent ?? "";
          const lang = node.querySelector<HTMLInputElement>(".code-lang")?.value.trim() ?? "";
          lines.push(lang ? { kind: "code", text: body, lang } : { kind: "code", text: body });
          idx += 1;
          continue;
        }
        const origAt = this.elements.indexOf(node);
        if (node.dataset.preview === "true" && origAt >= 0 && this.page.lines[origAt]) {
          lines.push(this.page.lines[origAt]);
          idx += 1;
          continue;
        }
        const text = node.textContent ?? "";
        const indent = Number(node.dataset.indent || 0);
        const ordinal = Number(node.dataset.ordinal || 1);
        const lineKind: LineKind =
          kind === "open" ||
          kind === "done" ||
          kind === "ul" ||
          kind === "ol" ||
          kind === "h1" ||
          kind === "h2" ||
          kind === "h3" ||
          kind === "quote"
            ? kind
            : "text";
        for (const part of text.split("\n")) {
          lines.push({
            kind: lineKind,
            text: part,
            ...(indent > 0 ? { indent } : {}),
            ...(lineKind === "ol" ? { ordinal } : {}),
          });
        }
        idx += 1;
      }
    }

    this.disarm();

    let moved = caret;
    if (caret && !this.composing) {
      const line = lines[caret.line];
      const converted = line ? typed(line, this.tasks) : undefined;
      if (line && converted && converted !== line) {
        lines[caret.line] = converted;
        if (converted.kind === "hr") {
          lines.splice(caret.line + 1, 0, BLANK);
          moved = { line: caret.line + 1, at: 0 };
        } else if (converted.kind === "code") {
          moved = undefined;
        } else {
          moved = {
            line: caret.line,
            at: Math.max(0, caret.at - (line.text.length - converted.text.length)),
          };
        }
      }
    }

    const untidy = nodes.some(
      (node) =>
        node instanceof HTMLElement &&
        !isBlockElement(node) &&
        node.dataset.preview !== "true" &&
        !tidy(node),
    );
    this.page = canonicalPage(lines, this.page.inks, this.page.files);
    if ((!kept || untidy || moved !== caret) && !this.composing) {
      this.activeLine = moved?.line ?? -1;
      this.render();
      if (moved) this.put(moved);
      else if (caret && lines[caret.line]?.kind === "code") {
        requestAnimationFrame(() => {
          this.lineAt(caret.line)?.querySelector<HTMLElement>(".code-body")?.focus();
        });
      }
    }
    this.hooks.changed();
    const sel = this.selected();
    if (sel) this.checkSlash(sel);
  }

  private key(event: KeyboardEvent): void {
    if (composingKey(event)) return;
    if (event.target instanceof Element && event.target.closest(".table-wrap, .code-block")) {
      return;
    }
    if (event.target instanceof HTMLElement && isBlockElement(event.target)) {
      this.keyOnBlock(event, this.lineOf(event.target));
      return;
    }
    const selected = this.selected();
    const command = event.metaKey || event.ctrlKey;

    if (event.key === "Tab" && this.editable && selected?.collapsed) {
      const line = this.page.lines[selected.to.line];
      if (line && isListKind(line.kind)) {
        event.preventDefault();
        const changed = indentLine(this.page.lines, selected.to.line, event.shiftKey ? -1 : 1);
        if (changed) this.apply(changed);
        return;
      }
    }

    if (event.key === "Backspace" && this.editable && selected?.collapsed && selected.to.at === 0) {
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
    } else if (key === "b") {
      event.preventDefault();
      this.applyInline("bold");
    } else if (key === "i") {
      event.preventDefault();
      this.applyInline("italic");
    } else if (key === "e") {
      event.preventDefault();
      this.applyInline("code");
    } else if (key === "x" && event.shiftKey) {
      event.preventDefault();
      this.applyInline("strike");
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

  private leave(event: KeyboardEvent, line: number): void {
    const by = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    const next = this.page.lines[line + by];
    if (!by || !next || isTextLine(next)) return;
    const sel = getSelection();
    const caret = sel?.rangeCount ? sel.getRangeAt(0).getClientRects()[0] : undefined;
    const box = this.lineAt(line)?.getBoundingClientRect();
    if (caret && box) {
      const room = by > 0 ? box.bottom - caret.bottom : caret.top - box.top;
      if (room > caret.height / 2) return;
    }
    event.preventDefault();
    this.put({ line: line + by, at: 0 });
  }

  private keyOnBlock(event: KeyboardEvent, line: number): void {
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
      this.removeLineAt(line);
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

  private writeOn(): void {
    const { lines } = this.page;
    if (!this.editable) return;
    if (!isTextLine(lines.at(-1) ?? BLANK)) {
      this.apply(split(lines, { line: lines.length - 1, at: 0 }));
    } else {
      this.focusEnd();
    }
  }

  private hold(event: TouchEvent): void {
    if (!this.surface(event.target) || this.marks?.removes(event.target)) return;
    const pencil = [...event.changedTouches].some(
      (touch) => "touchType" in touch && touch.touchType === "stylus",
    );
    if (
      (pencil || this.drawWithPointer || this.gesture || this.marks?.holds(event.target)) &&
      event.cancelable
    )
      event.preventDefault();
  }

  private surface(target: EventTarget | null): HTMLElement | undefined {
    if (target === this.rest) return this.rest;
    return target instanceof Element
      ? (target.closest<HTMLElement>(".ln[data-kind='ink']") ?? undefined)
      : undefined;
  }

  private pencil(down: PointerEvent): void {
    const surface = this.surface(down.target);
    const allowed = down.pointerType === "pen" || (this.drawWithPointer && down.button === 0);
    if (!surface || !allowed || !this.editable) return;
    if (this.marks?.holds(down.target)) return;
    const erasing = erases(down) || this.doing === "eraser";
    const lasso = this.doing === "lasso" && !erasing;
    const shaping = this.doing === "shape" && !erasing;
    const monoline = this.doing === "fineliner";
    if (surface === this.rest && (erasing || lasso)) return;
    down.preventDefault();
    getSelection()?.removeAllRanges();
    if (this.gesture) return;
    this.unchoose();
    document.documentElement.dataset.drawing = "";
    const finishDrawing = () => {
      delete document.documentElement.dataset.drawing;
    };
    const before = this.now();
    const line = surface === this.rest ? this.begin() : this.lineOf(surface);
    const element = this.lineAt(line);
    const id = this.page.lines[line]?.text;
    const ink = id ? this.page.inks[id] : undefined;
    if (!element || !id || !ink) {
      finishDrawing();
      return;
    }
    this.fill(element);
    let over = false;
    const cancel = lasso
      ? loop(down, element, ink, (strokes) => {
          over = true;
          this.gesture = undefined;
          finishDrawing();
          const { held } = this;
          this.held = undefined;
          if (held) this.show(held, true);
          this.choose(id, strokes);
        })
      : shaping
        ? captureShape(down, element, ink, this.nib, this.shapeKind, (drawn) => {
            over = true;
            this.gesture = undefined;
            finishDrawing();
            this.lifted(id, ink, drawn, before);
          })
        : capture(
            down,
            element,
            ink,
            erasing ? undefined : this.nib,
            (drawn) => {
              over = true;
              this.gesture = undefined;
              finishDrawing();
              this.lifted(id, ink, drawn, before);
            },
            monoline,
          );
    if (!over) {
      this.gesture = {
        id,
        cancel: () => {
          finishDrawing();
          cancel();
        },
      };
    } else {
      finishDrawing();
    }
  }

  private abandon(): void {
    const { gesture } = this;
    if (!gesture) return;
    this.gesture = undefined;
    this.held = undefined;
    gesture.cancel();
    if (this.page.inks[gesture.id]?.strokes.length !== 0) return;
    const lines = this.page.lines.filter((line) => line.kind !== "ink" || line.text !== gesture.id);
    this.page = canonicalPage(lines, this.page.inks, this.page.files);
  }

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
    const merged = canonicalPage(
      lines,
      ink.strokes.length ? { ...held.inks, [id]: ink } : held.inks,
      held.files,
    );
    this.show(merged, true);
    if (unchanged(held, merged, id)) return;
    // Undo the gesture against the page we received while the pen was down.
    this.remember({ page: held, caret: undefined });
    this.hooks.changed();
  }

  private begin(): number {
    const id = crypto.randomUUID().slice(0, 8);
    const lines = [...this.page.lines, { kind: "ink", text: id } as const];
    const caret = this.typing();
    this.page = {
      lines,
      inks: {
        ...this.page.inks,
        [id]: {
          height: NEW_DRAWING,
          strokes: [],
          ...(this.paperKind ? { paper: this.paperKind } : {}),
        },
      },
      files: this.page.files,
    };
    this.render();
    if (caret) this.put(caret, false);
    return lines.length - 1;
  }

  private drew(id: string, drawn: Ink | undefined, before: Moment): void {
    const ink = drawn ?? this.page.inks[id];
    const line = this.page.lines.findIndex((other) => other.kind === "ink" && other.text === id);
    if (ink?.strokes.length) {
      this.page = {
        lines: this.page.lines,
        inks: { ...this.page.inks, [id]: ink },
        files: this.page.files,
      };
      const element = this.lineAt(line);
      if (element) this.fill(element);
      const svg = element?.querySelector<SVGSVGElement>(":scope > svg");
      if (svg) redraw(svg, ink);
      this.mark();
    } else if (line >= 0) {
      const lines = this.page.lines.toSpliced(line, 1);
      const caret = this.typing();
      this.page = canonicalPage(lines, this.page.inks, this.page.files);
      this.render();
      if (caret) this.put({ line: caret.line - (caret.line > line ? 1 : 0), at: caret.at }, false);
    }
    if (unchanged(before.page, this.page, id)) return;
    this.remember(before);
    this.hooks.changed();
  }

  private choose(id: string, strokes: readonly number[]): void {
    this.chosen = strokes.length ? { id, strokes: new Set(strokes) } : undefined;
    this.mark();
    if (!this.chosen) return;
    const line = this.page.lines.findIndex((other) => other.kind === "ink" && other.text === id);
    getSelection()?.removeAllRanges();
    this.lineAt(line)?.focus({ preventScroll: true });
  }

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

  private shift(dx: number, dy: number): void {
    const { chosen } = this;
    const ink = chosen && this.page.inks[chosen.id];
    if (!chosen || !ink) return;
    const bounds = boundsOf(ink.strokes.filter((stroke) => chosen.strokes.has(stroke.id)));
    if (!bounds) return;
    const x = Math.min(Math.max(dx, Math.min(0, -bounds.left)), Math.max(0, WIDE - bounds.right));
    const y = Math.max(dy, Math.min(0, -bounds.top));
    if (!Math.round(x) && !Math.round(y)) {
      this.mark();
      return;
    }
    const kept: number[] = [];
    const strokes = ink.strokes.map((stroke) => {
      if (!chosen.strokes.has(stroke.id)) return stroke;
      const moved = shifted(stroke, x, y, strokeId());
      kept.push(moved.id);
      return moved;
    });
    this.edit(chosen.id, strokes, kept);
  }

  private edit(id: string, strokes: readonly Stroke[], kept: readonly number[]): void {
    const ink = this.page.inks[id];
    if (!ink || !this.editable) return;
    const before = this.now();
    this.chosen = kept.length ? { id, strokes: new Set(kept) } : undefined;
    const height = Math.max(ink.height, tall(lowest(strokes)));
    this.drew(
      id,
      { height, ...(ink.paper ? { paper: ink.paper } : {}), strokes: [...strokes] },
      before,
    );
  }
}
