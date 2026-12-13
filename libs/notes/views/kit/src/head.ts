import { MOST_NAME_CHARS } from "@notes/contract";
import { say } from "@notes/words";
import { formatDayHeading } from "./dates";
import { button, composingKey, icon, make } from "./dom";

interface Hooks {
  renamed(name: string): void;
  named(): void;
  setCategory(category: string): void;
  addCategory(name: string): void;
}

export class Head {
  readonly root = make("header", "head");
  readonly categoryPopover = make("div", "popover cat-popover");
  private readonly hooks: Hooks;
  private readonly name = make("div", "name");
  private readonly catBtn = button("head-cat");
  private shows = "";
  private currentCategory = "";
  private categories: readonly string[] = [];

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.name.contentEditable = "plaintext-only";
    this.name.setAttribute("role", "textbox");
    this.name.setAttribute("aria-label", say("Title"));
    this.name.dataset.hint = say("Title");
    this.name.addEventListener("beforeinput", (event) => {
      if (event.isComposing) return;
      if (event.inputType !== "insertParagraph" && event.inputType !== "insertLineBreak") return;
      event.preventDefault();
      this.hooks.named();
    });
    this.name.addEventListener("keydown", (event) => {
      if (composingKey(event)) return;
      if (event.key === "ArrowDown") {
        event.preventDefault();
        this.hooks.named();
      }
    });
    this.name.addEventListener("input", (event) => {
      if (!event.isComposing) this.rename();
    });
    this.name.addEventListener("compositionend", () => this.rename());

    this.categoryPopover.id = "note-category";
    this.categoryPopover.popover = "auto";
    this.categoryPopover.setAttribute("role", "dialog");
    this.categoryPopover.setAttribute("aria-label", say("Category"));
    this.catBtn.setAttribute("popovertarget", this.categoryPopover.id);
    this.categoryPopover.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") this.renderCategoryPopover();
    });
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

  date(day: string, isToday: boolean): void {
    const key = `day:${day}:${isToday}`;
    if (this.shows === key) return;
    this.shows = key;
    this.root.classList.add("is-day");
    const { number, monthShort, weekday, month } = formatDayHeading(day);

    const leaf = make("div", "cal-leaf lg");
    leaf.append(make("span", "cal-leaf-month", monthShort), make("span", "cal-leaf-day", number));

    const words = make("span", "words");
    const primary = make("b", "", isToday ? `${say("Today")} · ${weekday}` : weekday);
    const secondary = make("i", "", month);
    words.append(primary, secondary);
    this.root.replaceChildren(leaf, words);
  }

  page(id: string, name: string, category: string, categories: readonly string[]): void {
    this.currentCategory = category;
    this.categories = categories;
    this.root.classList.remove("is-day");
    const key = `page:${id}`;
    if (this.shows !== key) {
      this.shows = key;
      this.name.textContent = name;
      const stack = make("div", "head-page");
      stack.append(this.name, this.catBtn);
      this.root.replaceChildren(stack);
    } else if (document.activeElement !== this.name && this.name.textContent !== name) {
      this.name.textContent = name;
    }
    this.updateCategoryButton();
    if (this.categoryPopover.matches(":popover-open")) this.renderCategoryPopover();
  }

  private updateCategoryButton(): void {
    this.catBtn.classList.toggle("assigned", this.currentCategory !== "");
    if (this.currentCategory) {
      this.catBtn.replaceChildren(icon("tag"), make("span", "", this.currentCategory));
    } else {
      this.catBtn.replaceChildren(icon("plus"), make("span", "", say("Add category")));
    }
  }

  private renderCategoryPopover(): void {
    const parts: HTMLElement[] = [make("div", "pop-heading", say("Category"))];
    const list = make("div", "cat-pop-list");

    const addOpt = (labelText: string, value: string) => {
      const btn = button("share-action");
      const selected = this.currentCategory === value;
      btn.setAttribute("aria-current", selected ? "true" : "false");
      btn.classList.toggle("is-chosen", selected);
      btn.append(icon(selected ? "check" : "tag"), make("span", "", labelText));
      btn.addEventListener("click", () => {
        this.categoryPopover.hidePopover();
        this.hooks.setCategory(value);
      });
      list.append(btn);
    };

    if (this.currentCategory) addOpt(say("No category"), "");
    for (const cat of this.categories) addOpt(cat, cat);
    parts.push(list);

    const form = make("div", "cat-add-row");
    const input = document.createElement("input");
    input.type = "text";
    input.className = "cat-add-input";
    input.placeholder = say("New category…");
    input.maxLength = 40;
    const submit = () => {
      const clean = input.value.trim();
      if (!clean) return;
      this.categoryPopover.hidePopover();
      this.hooks.addCategory(clean);
      this.hooks.setCategory(clean);
    };
    input.addEventListener("keydown", (event) => {
      if (composingKey(event)) return;
      if (event.key === "Enter") {
        event.preventDefault();
        submit();
      }
    });
    const addBtn = button("cat-add-submit", say("Add"));
    addBtn.addEventListener("click", submit);
    form.append(input, addBtn);
    parts.push(make("hr", "rule"), form);

    this.categoryPopover.replaceChildren(...parts);
  }

  focusEmptyName(): boolean {
    if (!this.name.isConnected || this.name.textContent) return false;
    this.name.focus();
    return true;
  }

  focusName(): void {
    if (this.name.isConnected) this.name.focus();
  }
}
