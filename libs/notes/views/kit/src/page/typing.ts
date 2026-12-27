import { composingKey } from "../dom";
import { hasMore, isBlockElement, type Selected } from "./caret";
import type { Editor } from "./editor";
import { retyped } from "./inline";
import {
  BLANK,
  type Change,
  continued,
  cut,
  ended,
  indentLine,
  insert,
  isListKind,
  isNonEditableBlock,
  isTextLine,
  joinBack,
  joinForward,
  type Line,
  type LineKind,
  split,
  typed,
} from "./lines";

export interface TypingHooks {
  typed(): void;
  attachFiles(files: readonly File[]): void;
  copied(line: number): void;
}

const PAUSE = 800;

function runOf(target: EventTarget | null): HTMLElement | null {
  return target instanceof Element ? target.closest<HTMLElement>(".text") : null;
}

/** The line that the browser made an element beside. The element is a copy of it. */
function likeness({ dataset: { kind, indent, ordinal } }: HTMLElement): Line {
  return {
    kind: (kind as LineKind) ?? "text",
    text: "",
    ...(indent && { indent: Number(indent) }),
    ...(kind === "ol" && { ordinal: Number(ordinal ?? 1) }),
  };
}

/** Whether an element holds nothing but its words, or the break of an empty line. */
export function tidy(element: HTMLElement): boolean {
  const only = element.childNodes.length === 1 ? element.firstChild : null;
  if (only instanceof Text) return only.data !== "" && !only.data.includes("\n");
  return only instanceof HTMLElement && only.tagName === "BR";
}

/** Whether one press takes this away: a divider, or the empty line above an answer. */
function goesAtOnce(line: Line | undefined): boolean {
  return line?.kind === "hr" || line?.kind === "space";
}

/** Handle typing, composition, paste and drag-and-drop on the page. */
export class Typing {
  private line: number | undefined;
  private at = 0;
  /** Where a word is being composed: a run of text, a cell or a block of code. Not while the hand rests. */
  private composing: HTMLElement | undefined;
  private armed = -1;
  private readonly editor: Editor;
  private readonly hooks: TypingHooks;

  constructor(editor: Editor, hooks: TypingHooks) {
    this.editor = editor;
    this.hooks = hooks;
    const { root } = editor;
    root.addEventListener("beforeinput", (event) => this.before(event));
    root.addEventListener("input", (event) => this.onInput(event as InputEvent));
    root.addEventListener("keydown", (event) => this.key(event));
    root.addEventListener("compositionstart", (event) => {
      this.compose(event);
      editor.remember();
    });
    root.addEventListener("compositionend", ({ target }) => this.composed(runOf(target)));
    root.addEventListener("focusin", () => this.pause());
    document.addEventListener("keydown", (event) => this.beside(event));
  }

  get composes(): boolean {
    return this.composing !== undefined;
  }

  /** The person writes a word that the keyboard composes. It can stay open for as long as they like. */
  private compose({ target }: Event): void {
    this.composing = target as HTMLElement;
    this.editor.hold();
    this.editor.free();
  }

  /** The page has every letter of an open word, so the word can stand as it is. It goes on with its next letter. */
  rest(): void {
    this.composing = undefined;
  }

  /** What comes next is a step of its own for undo. */
  pause(): void {
    this.at = 0;
  }

  /** Letters that come one after the other are one step for undo. */
  private step({ timeStamp }: Event): void {
    if (timeStamp - this.at > PAUSE) this.editor.remember();
    this.at = timeStamp;
  }

  private before(event: InputEvent): void {
    this.line = undefined;
    const type = event.inputType;
    if (type === "historyUndo" || type === "historyRedo") {
      event.preventDefault();
      // The keyboard can still compose the word at the caret.
      if (this.composing) this.composed();
      if (type === "historyUndo") this.editor.undo();
      else this.editor.redo();
      return;
    }
    if (this.composing || event.isComposing || type === "insertCompositionText") return;
    // A cell and code take their words themselves.
    if (!runOf(event.target)) {
      this.step(event);
      return;
    }
    this.editor.caret.clampCaretIntoLine();
    const selected = this.editor.caret.selected();
    if (!selected) return;
    if (
      type.startsWith("format") ||
      type === "insertOrderedList" ||
      type === "insertUnorderedList"
    ) {
      event.preventDefault();
      return;
    }
    const { lines } = this.editor.page;
    const whole = (): Change =>
      selected.collapsed
        ? { lines, caret: selected.to }
        : cut(lines, selected.from, ended(lines, selected.from, selected.to));
    if (type === "insertParagraph" || type === "insertLineBreak") {
      event.preventDefault();
      const cleared = whole();
      this.editor.apply(split(cleared.lines, cleared.caret));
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
      this.editor.apply(insert(cleared.lines, cleared.caret, pasted, this.editor.tasks));
      return;
    }
    if (!selected.collapsed && selected.from.line !== selected.to.line) {
      event.preventDefault();
      const cleared = whole();
      this.editor.apply(
        event.data ? insert(cleared.lines, cleared.caret, event.data, this.editor.tasks) : cleared,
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
        if (goesAtOnce(lines[line + 1])) {
          this.editor.apply({ lines: lines.toSpliced(line + 1, 1), caret: { line, at } });
          return;
        }
        const joined = joinForward(lines, line);
        if (joined) this.editor.apply(joined);
        return;
      }
    }
    this.step(event);
    if (
      selected.from.line === selected.to.line &&
      (type === "insertText" || type === "deleteContentBackward" || type === "deleteContentForward")
    ) {
      const at = selected.from.line;
      const node = this.editor.elements[at];
      const line = this.editor.lines[at];
      const ranges = event.getTargetRanges();
      if (
        node &&
        line &&
        isTextLine(line) &&
        ranges.length === 1 &&
        ranges.every((r) => node.contains(r.startContainer) && node.contains(r.endContainer))
      )
        this.line = at;
    }
  }

  private onInput(event: InputEvent): void {
    const at = this.line;
    this.line = undefined;
    if (event.isComposing) this.compose(event);
    const run = runOf(event.target);
    if (!run) return;
    this.disarm();
    if (at === undefined || !this.readTypedLine(at)) this.read(run);
    this.hooks.typed();
  }

  private readTypedLine(at: number): boolean {
    const node = this.editor.elements[at];
    const line = this.editor.lines[at];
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
    const next = { ...line, text: node.textContent ?? "" };
    if (typed(next, this.editor.tasks) !== next) return false;
    this.editor.page = { ...this.editor.page, lines: this.editor.lines.with(at, next) };
    this.editor.changed();
    this.editor.checkSlash(this.editor.caret.selected());
    return true;
  }

  /** Takes over what the browser made of a run of lines. */
  private read(run: HTMLElement): void {
    const { previousElementSibling: above, nextElementSibling: below } = run;
    const from = above ? this.editor.elements.lastIndexOf(above as HTMLElement) + 1 : 0;
    const until = below ? this.editor.lineOf(below) : this.editor.lines.length;
    const nodes = [...run.childNodes];
    const kept =
      nodes.length === until - from && nodes.every((n, i) => n === this.editor.lineAt(from + i));
    const { rows, owners } = this.rowsOf(run, kept);
    this.editor.elements.splice(from, until - from, ...owners);
    const before = this.editor.lines;
    const caret = this.editor.caret.selected(before.toSpliced(from, until - from, ...rows))?.to;
    this.disarm();

    let moved = caret;
    const line = caret && rows[caret.line - from];
    const converted = line && !this.composing ? typed(line, this.editor.tasks) : line;
    if (caret && line && converted && converted !== line) {
      const lost = line.text.length - converted.text.length;
      rows[caret.line - from] = converted;
      moved = { line: caret.line, at: Math.max(0, caret.at - lost) };
      if (converted.kind === "hr") {
        rows.splice(caret.line - from + 1, 0, BLANK);
        moved = { line: caret.line + 1, at: 0 };
      }
    }
    this.editor.replaceLines(before.toSpliced(from, until - from, ...rows));
    const stays = (e: HTMLElement, i: number) =>
      e.dataset.preview ? rows[i] === before[from + i] : tidy(e);
    const clean = kept && moved === caret && owners.every(stays);
    // Until a word is composed, its line belongs to the browser.
    if (!clean && !this.composing) {
      this.editor.activeLine = moved?.line ?? -1;
      this.editor.render();
      if (moved) this.editor.caret.put(moved);
    }
    this.editor.changed();
    this.editor.checkSlash(this.editor.caret.selected());
  }

  /** The lines that stand in a run of text now, and the element that shows each of them. */
  private rowsOf(run: HTMLElement, kept: boolean): { rows: Line[]; owners: HTMLElement[] } {
    const rows: Line[] = [];
    const owners: HTMLElement[] = [];
    const add = (owner: HTMLElement, line: Line, text: string) => {
      rows.push(text === line.text ? line : { ...line, text });
      owners.push(owner);
    };
    let loose = "";
    for (const node of run.childNodes) {
      const text = loose + (node.textContent ?? "");
      const joined = text.replaceAll("\n", "");
      loose = "";
      const line = this.editor.lines[this.editor.lineOf(node)];
      if (!(node instanceof HTMLElement)) {
        // Words beside the lines belong to the line before them, or to the one after.
        const last = rows.pop();
        if (last) rows.push({ ...last, text: last.text + joined });
        else loose = joined;
      } else if (line && node.dataset.preview) add(node, line, retyped(line.text, joined));
      else {
        const [first = "", ...more] = kept ? [joined] : text.split("\n");
        let own = line ?? continued(likeness(node), first);
        if (!line) this.editor.mark(node, own);
        add(node, own, first);
        for (const part of more) {
          own = continued(own, part);
          add(node, own, part);
        }
      }
    }
    if (loose || !rows.length) add(run, BLANK, loose);
    return { rows, owners };
  }

  composed(run = runOf(this.composing ?? null)): void {
    this.composing = undefined;
    if (run) this.read(run);
    this.editor.free();
  }

  key(event: KeyboardEvent): void {
    if (composingKey(event) || !(event.target instanceof HTMLElement)) return;
    const command = event.metaKey || event.ctrlKey;
    // A cell and code take their keys themselves, but undo is for the whole page.
    if (event.target.closest(".table-wrap, .code-block")) {
      if (command && !event.altKey) this.command(event);
      return;
    }
    if (isBlockElement(event.target)) {
      this.keyOnBlock(event, event.target);
      return;
    }
    const selected = this.editor.caret.selected();
    const caret = selected?.collapsed ? selected.to : undefined;
    if (caret && this.editor.writable) {
      if (event.key === "Tab" && isListKind(this.editor.lines[caret.line]!.kind)) {
        event.preventDefault();
        const changed = indentLine(this.editor.lines, caret.line, event.shiftKey ? -1 : 1);
        if (changed) this.editor.apply(changed);
        return;
      }
      if (event.key === "Backspace" && caret.at === 0) {
        event.preventDefault();
        this.back(caret.line);
        return;
      }
    }
    if (command && !event.altKey) this.command(event, selected);
    else if (caret && !command && !event.altKey && !event.shiftKey) this.leave(event, caret.line);
  }

  /** Ink takes no keyboard. The keys for undo and Delete are for it while nothing that one can write in has them. */
  private beside(event: KeyboardEvent): void {
    const { key, target } = event;
    if (event.defaultPrevented || composingKey(event) || !(target instanceof HTMLElement)) return;
    if (target.isContentEditable || target.matches("input, textarea")) return;
    if (key === "Delete" || key === "Backspace") {
      if (this.editor.lasso.discard()) event.preventDefault();
    } else if ((event.metaKey || event.ctrlKey) && !event.altKey) this.command(event);
  }

  /** What a key does while the command key is down. */
  private command(event: KeyboardEvent, selected?: Selected): void {
    const { shiftKey: shift } = event;
    const does = (): (() => void) | undefined => {
      switch (event.key.toLowerCase()) {
        case "b":
          return () => this.editor.inserts.format("bold");
        case "i":
          return () => this.editor.inserts.format("italic");
        case "e":
          return () => this.editor.inserts.format("code");
        case "x":
          return shift ? () => this.editor.inserts.format("strike") : undefined;
        case "z":
          return () => (shift ? this.editor.redo() : this.editor.undo());
        case "y":
          return event.metaKey ? undefined : () => this.editor.redo();
        case "enter":
          return selected && this.editor.tasks
            ? () => this.editor.toggle(selected.to.line)
            : undefined;
        case "c":
          return selected?.collapsed ? () => this.hooks.copied(selected.to.line) : undefined;
      }
      return undefined;
    };
    const run = does();
    if (!run) return;
    event.preventDefault();
    run();
  }

  private leave(event: KeyboardEvent, line: number): void {
    const by = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    const { lines } = this.editor;
    const next = lines[line + by];
    if (!by || !next || isTextLine(next) || hasMore(this.editor.elements[line]!, by)) return;
    event.preventDefault();
    this.editor.goBeside(line, by);
  }

  private keyOnBlock(event: KeyboardEvent, block: HTMLElement): void {
    const line = this.editor.lineOf(block);
    if (line < 0 || !this.editor.writable) return;
    if (event.metaKey || event.ctrlKey) {
      this.command(event);
      return;
    }
    const by = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (event.altKey || (by && !this.editor.lines[line + by])) return;
    if (by) this.editor.leaveBlock(block, by);
    else if (event.key === "Enter") this.editor.apply(split(this.editor.lines, { line, at: 0 }));
    else if (event.key !== "Backspace" && event.key !== "Delete") return;
    else if (this.editor.lasso.holds(block.dataset.ink)) this.editor.lasso.discard();
    else this.editor.remove(block);
    event.preventDefault();
  }

  private back(line: number): void {
    const { lines } = this.editor.page;
    const joined = joinBack(lines, line);
    if (joined) {
      this.editor.apply(joined);
    } else if (
      goesAtOnce(lines[line - 1]) ||
      (isNonEditableBlock(lines[line - 1]) && this.armed === line - 1)
    ) {
      this.editor.apply({ lines: lines.toSpliced(line - 1, 1), caret: { line: line - 1, at: 0 } });
    } else if (isNonEditableBlock(lines[line - 1])) {
      this.armed = line - 1;
      this.editor.lineAt(line - 1)?.classList.add("armed");
    }
  }

  disarm(): void {
    if (this.armed < 0) return;
    this.editor.lineAt(this.armed)?.classList.remove("armed");
    this.armed = -1;
  }
}
