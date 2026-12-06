import { MOST_NAME_CHARS } from "@notes/contract";
import { language, say } from "@notes/words";
import { dateOf } from "./dates";
import { iconButton, make } from "./dom";

interface Hooks {
  renamed(name: string): void;
  named(): void;
  removed(): void;
}

export class Head {
  readonly root = make("header", "head");
  private readonly hooks: Hooks;
  private readonly weekday = new Intl.DateTimeFormat(language(), { weekday: "long" });
  private readonly month = new Intl.DateTimeFormat(language(), { month: "long", year: "numeric" });
  private readonly name = make("div", "name");
  private readonly remove = iconButton("remove", "trash", say("Remove page"));
  private shows = "";

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.name.contentEditable = "plaintext-only";
    this.name.setAttribute("role", "textbox");
    this.name.setAttribute("aria-label", say("Name"));
    this.name.dataset.hint = say("Name");
    this.name.addEventListener("beforeinput", (event) => {
      if (event.isComposing) return;
      if (event.inputType !== "insertParagraph" && event.inputType !== "insertLineBreak") return;
      event.preventDefault();
      this.hooks.named();
    });
    this.name.addEventListener("input", (event) => {
      if (!event.isComposing) this.rename();
    });
    this.name.addEventListener("compositionend", () => this.rename());
    this.remove.addEventListener("click", () => this.hooks.removed());
  }

  private rename(): void {
    const raw = this.name.textContent ?? "";
    const clean = (text: string) => text.replaceAll("\n", " ").replace(/\p{Cc}/gu, "");
    let name = clean(raw);
    const letters = [...name];
    const excess = Math.max(0, letters.length - MOST_NAME_CHARS);
    if (excess || name !== raw) {
      const selection = document.getSelection();
      const node = selection?.focusNode;
      let end = letters.length;
      if (selection && node && this.name.contains(node)) {
        const before = document.createRange();
        before.selectNodeContents(this.name);
        before.setEnd(node, selection.focusOffset);
        end = [...clean(before.toString())].length;
      }
      const at = Math.max(0, end - excess);
      letters.splice(at, excess);
      name = letters.join("");
      this.name.textContent = name;
      if (document.activeElement === this.name && this.name.firstChild) {
        selection?.collapse(this.name.firstChild, letters.slice(0, at).join("").length);
      }
    }
    this.hooks.renamed(name);
  }

  date(day: string): void {
    if (this.shows === day) return;
    this.shows = day;
    const date = dateOf(day);
    const words = make("span", "words");
    words.append(make("b", "", this.weekday.format(date)), make("i", "", this.month.format(date)));
    this.root.replaceChildren(make("span", "number", String(date.getDate())), words);
  }

  page(id: string, name: string): void {
    if (this.shows !== id) {
      this.shows = id;
      this.name.textContent = name;
      this.root.replaceChildren(this.name, this.remove);
    } else if (document.activeElement !== this.name && this.name.textContent !== name) {
      this.name.textContent = name;
    }
  }

  focusEmptyName(): boolean {
    if (!this.name.isConnected || this.name.textContent) return false;
    this.name.focus();
    return true;
  }
}
