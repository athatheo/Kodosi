// The page header: a day's date, or a page's editable name beside the button that removes the page.

import { language, say } from "@notes/words";
import { dateOf } from "./dates";
import { iconButton, make } from "./dom";

interface Hooks {
  renamed(name: string): void;
  /** The person pressed Return in the name. */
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
      if (event.inputType !== "insertParagraph" && event.inputType !== "insertLineBreak") return;
      event.preventDefault();
      this.hooks.named();
    });
    this.name.addEventListener("input", () =>
      this.hooks.renamed((this.name.textContent ?? "").replaceAll("\n", " ")),
    );
    this.remove.addEventListener("click", () => this.hooks.removed());
  }

  date(day: string): void {
    if (this.shows === day) return;
    this.shows = day;
    const date = dateOf(day);
    const words = make("span", "words");
    words.append(make("b", "", this.weekday.format(date)), make("i", "", this.month.format(date)));
    this.root.replaceChildren(make("span", "number", String(date.getDate())), words);
  }

  /** Shows a page's name, leaving the field alone while the person is typing in it. */
  page(id: string, name: string): void {
    if (this.shows !== id) {
      this.shows = id;
      this.name.textContent = name;
      this.root.replaceChildren(this.name, this.remove);
    } else if (document.activeElement !== this.name && this.name.textContent !== name) {
      this.name.textContent = name;
    }
  }

  /** Puts the caret in a page's name while it is still empty, and says whether it did. */
  focusEmptyName(): boolean {
    if (!this.name.isConnected || this.name.textContent) return false;
    this.name.focus();
    return true;
  }
}
