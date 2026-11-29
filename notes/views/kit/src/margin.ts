// Margin controls beside the lines: a checkbox per task, a copy button per block on a copy page, and a faint
// checkbox that turns the hovered or focused plain line into a task.

import { say } from "@notes/words";
import { button, icon, label, make } from "./dom";
import type { Editor } from "./editor";
import { blocks } from "./lines";

interface Hooks {
  toggled(line: number): void;
  copied(text: string, key: HTMLButtonElement): void;
}

type Sort = "box" | "copy";

export class Margin {
  readonly root = make("div", "gutter");
  private readonly offered = this.key("box");
  private keys: HTMLButtonElement[] = [];
  private sort: Sort = "box";
  private texts: string[] = [];

  private readonly editor: Editor;
  private readonly hooks: Hooks;

  constructor(editor: Editor, hooks: Hooks) {
    this.editor = editor;
    this.hooks = hooks;
    this.offered.classList.add("offered");
    this.offered.hidden = true;
    label(this.offered, say("Make this line a task"));
    this.root.addEventListener("click", (event) => {
      const key =
        event.target instanceof Element ? event.target.closest<HTMLButtonElement>("button") : null;
      const at = Number(key?.dataset.line ?? -1);
      if (!key || at < 0) return;
      if (key.dataset.sort === "copy")
        this.hooks.copied(this.texts[this.keys.indexOf(key)] ?? "", key);
      else this.hooks.toggled(at);
    });
    // Keeps the caret, and a phone's on-screen keyboard, where they are when a checkbox is pressed.
    this.root.addEventListener("pointerdown", (event) => {
      if (event.target instanceof Element && event.target.closest("[data-sort='box']"))
        event.preventDefault();
    });
  }

  /** Lays out one control beside each task line, or beside each block when `copy` is set. */
  draw(copy: boolean): void {
    const { lines } = this.editor;
    const sort: Sort = copy ? "copy" : "box";
    const wanted: { line: number; name: string; done: boolean }[] = [];
    const named = new Set<number>();
    this.texts = [];
    if (copy) {
      for (const block of blocks(lines)) {
        named.add(block.name);
        this.texts.push(block.text);
        wanted.push({ line: block.name, name: lines[block.name]?.text ?? "", done: false });
      }
    } else {
      lines.forEach((line, at) => {
        if (line.kind === "open" || line.kind === "done")
          wanted.push({ line: at, name: line.text, done: line.kind === "done" });
      });
    }
    const resorted = sort !== this.sort;
    if (resorted) this.keys = [];
    this.sort = sort;
    const count = this.keys.length;
    while (this.keys.length < wanted.length) this.keys.push(this.key(sort));
    this.keys.length = wanted.length;
    // Writes, then reads, then writes again, so the whole margin costs a single layout pass.
    lines.forEach((_, at) => this.editor.lineAt(at)?.classList.toggle("named", named.has(at)));
    const tops = wanted.map((want) => this.top(want.line));
    wanted.forEach((want, at) => {
      const key = this.keys[at];
      if (!key) return;
      key.dataset.line = String(want.line);
      key.style.top = tops[at] ?? "0";
      if (sort === "copy") {
        label(key, want.name ? say("Copy {name}", { name: want.name }) : say("Copy"));
      } else {
        key.setAttribute("aria-checked", String(want.done));
        key.setAttribute("aria-label", want.name);
      }
    });
    if (resorted || count !== wanted.length || this.offered.parentElement !== this.root) {
      this.root.replaceChildren(...this.keys, this.offered);
    }
  }

  /** Shows the faint checkbox beside `line`, or hides it. */
  offer(line: number | undefined): void {
    this.offered.hidden = line === undefined;
    if (line === undefined) return;
    this.offered.dataset.line = String(line);
    this.offered.style.top = this.top(line);
  }

  private top(line: number): string {
    return `${this.editor.lineAt(line)?.offsetTop ?? 0}px`;
  }

  private key(sort: Sort): HTMLButtonElement {
    const key = button(sort);
    key.dataset.sort = sort;
    if (sort === "box") {
      key.setAttribute("role", "checkbox");
      key.setAttribute("aria-checked", "false");
      key.tabIndex = -1;
      key.append(icon("check"));
    } else {
      key.append(icon("copy"), icon("check"));
    }
    return key;
  }
}
