import { say } from "@notes/words";
import { button, icon, iconButton, label, make } from "./dom";
import type { Editor } from "./editor";
import type { Options } from "./index";
import { blocks } from "./lines";

interface Hooks {
  toggled(line: number): void;
  copied(text: string, key: HTMLButtonElement): void;
  readonly sendPrompt?: Options["sendPrompt"];
  /** The line that gets the faint checkbox, if any. */
  offered(): number | undefined;
}

type Sort = "box" | "copy";

interface Wanted {
  readonly line: number;
  readonly name: string;
  readonly done: boolean;
}

export class Margin {
  readonly root = make("div", "gutter");
  private readonly offered = this.key("box");
  private keys: HTMLButtonElement[] = [];
  private sends: HTMLButtonElement[] = [];
  private sort: Sort = "box";
  private texts: string[] = [];
  private copy = false;
  private stale = false;
  private frame = 0;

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
      if (key.dataset.sort === "send") {
        const text = this.texts[this.sends.indexOf(key)];
        if (text) this.hooks.sendPrompt?.choose(text);
      } else if (key.dataset.sort === "copy")
        this.hooks.copied(this.texts[this.keys.indexOf(key)] ?? "", key);
      else this.hooks.toggled(at);
    });
    this.root.addEventListener("pointerdown", (event) => {
      if (event.target instanceof Element && event.target.closest("[data-sort='box']"))
        event.preventDefault();
    });
    this.root.addEventListener("dragstart", (event) => {
      const key =
        event.target instanceof Element
          ? event.target.closest<HTMLButtonElement>("[data-sort='copy']")
          : null;
      const text = key ? this.texts[this.keys.indexOf(key)] : undefined;
      if (!key || !text?.trim() || !event.dataTransfer) {
        event.preventDefault();
        return;
      }
      event.dataTransfer.setData("text/plain", text);
      event.dataTransfer.effectAllowed = "copy";
      const name = this.editor.lineAt(Number(key.dataset.line));
      if (name) event.dataTransfer.setDragImage(name, 0, name.offsetHeight / 2);
    });
  }

  draw(copy: boolean): void {
    this.copy = copy;
    this.stale = true;
    this.soon();
  }

  /** Shows the faint checkbox beside the line that it is offered for, or hides it. */
  offer(): void {
    this.soon();
  }

  /** The controls move with the lines in the next frame, which lays the page out once however often they change. */
  private soon(): void {
    this.frame ||= requestAnimationFrame(() => {
      this.frame = 0;
      this.lay();
    });
  }

  /** Writes, then reads, then writes again, so that the whole margin costs a single layout pass. */
  private lay(): void {
    const wanted = this.stale ? this.mark() : undefined;
    this.stale = false;
    const tops = wanted?.map((want) => this.top(want.line)) ?? [];
    const line = this.hooks.offered();
    const top = line === undefined ? "" : this.top(line);
    if (wanted) this.put(wanted, tops);
    this.offered.hidden = line === undefined;
    if (line === undefined) return;
    this.offered.dataset.line = String(line);
    this.offered.style.top = top;
  }

  /** Finds the lines that get a control, and marks the names of a copy page's blocks. */
  private mark(): Wanted[] {
    const { lines } = this.editor;
    const wanted: Wanted[] = [];
    const named = new Set<number>();
    this.texts = [];
    if (this.copy) {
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
    lines.forEach((_, at) => this.editor.lineAt(at)?.classList.toggle("named", named.has(at)));
    return wanted;
  }

  private put(wanted: readonly Wanted[], tops: readonly string[]): void {
    const sort: Sort = this.copy ? "copy" : "box";
    const resorted = sort !== this.sort;
    if (resorted) {
      this.keys = [];
      this.sends = [];
    }
    this.sort = sort;
    const count = this.keys.length;
    while (this.keys.length < wanted.length) this.keys.push(this.key(sort));
    this.keys.length = wanted.length;
    const send = sort === "copy" && this.hooks.sendPrompt;
    if (send) {
      while (this.sends.length < wanted.length) {
        const key = iconButton("copy send-prompt", "send", send.label);
        key.dataset.sort = "send";
        this.sends.push(key);
      }
      this.sends.length = wanted.length;
    }
    wanted.forEach((want, at) => {
      const key = this.keys[at];
      if (!key) return;
      key.dataset.line = String(want.line);
      key.style.top = tops[at] ?? "0";
      const offer = this.sends[at];
      if (offer) {
        offer.dataset.line = key.dataset.line;
        offer.style.top = key.style.top;
        offer.ariaDescription = want.name;
      }
      if (sort === "copy") {
        label(key, want.name ? say("Copy {name}", { name: want.name }) : say("Copy"));
      } else {
        key.setAttribute("aria-checked", String(want.done));
        key.setAttribute("aria-label", want.name);
      }
    });
    if (resorted || count !== wanted.length || this.offered.parentElement !== this.root) {
      this.root.replaceChildren(
        ...this.keys.flatMap((key, at) => (this.sends[at] ? [key, this.sends[at]] : [key])),
        this.offered,
      );
    }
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
      key.draggable = true;
      key.append(icon("copy"), icon("check"));
    }
    return key;
  }
}
