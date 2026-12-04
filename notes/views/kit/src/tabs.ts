import { type Kind, MOST_PAGES, type PageEntry } from "@notes/contract";
import { say } from "@notes/words";
import { arrange, button, iconButton, make } from "./dom";

export const DAYS = "days";

interface Hooks {
  picked(tab: string): void;
  added(name: string, kind: Kind): void;
}

export class Tabs {
  readonly root = make("nav", "tabs");
  readonly menu = make("div", "menu");
  private readonly list = make("div", "tablist");
  private readonly add = iconButton("tab add", "plus", say("New page"));
  private readonly made = new Map<string, HTMLButtonElement>();
  private picked = "";
  private pages: readonly PageEntry[] = [];
  private suggestions: readonly string[] = [];

  private readonly hooks: Hooks;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.list.setAttribute("role", "tablist");
    this.menu.id = "new-page";
    this.menu.popover = "auto";
    this.menu.setAttribute("aria-label", say("New page"));
    this.add.setAttribute("popovertarget", this.menu.id);
    this.root.append(this.list, this.add);
    this.list.addEventListener("click", (event) => {
      const tab =
        event.target instanceof Element ? event.target.closest<HTMLElement>(".tab") : null;
      if (tab?.dataset.tab) this.hooks.picked(tab.dataset.tab);
    });
    this.list.addEventListener("keydown", (event) => this.step(event));
    this.menu.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") this.offer();
    });
  }

  draw(pages: readonly PageEntry[], picked: string, suggestions: readonly string[]): void {
    [this.pages, this.suggestions] = [pages, suggestions];
    const focused =
      document.activeElement instanceof HTMLElement
        ? document.activeElement.dataset.tab
        : undefined;
    const tabs = [
      this.tab(DAYS, say("Days"), false),
      ...pages.map((page, at) =>
        this.tab(
          page.id,
          page.name.trim() || say("New page"),
          page.kind === "copy" && pages[at - 1]?.kind !== "copy",
        ),
      ),
    ];
    const kept = new Set(tabs);
    for (const [id, tab] of this.made) {
      if (!kept.has(tab)) this.made.delete(id);
    }
    for (const tab of tabs) {
      const chosen = tab.dataset.tab === picked;
      tab.setAttribute("aria-selected", String(chosen));
      tab.tabIndex = chosen ? 0 : -1;
    }
    arrange(this.list, tabs);
    if (focused && document.activeElement !== this.made.get(focused))
      this.made.get(focused)?.focus();
    if (picked !== this.picked)
      this.made.get(picked)?.scrollIntoView({ block: "nearest", inline: "nearest" });
    this.picked = picked;
    if (this.menu.matches(":popover-open")) this.offer();
  }

  rename(id: string, name: string): void {
    this.pages = this.pages.map((page) => (page.id === id ? { ...page, name } : page));
    const tab = this.made.get(id);
    if (tab) tab.textContent = name.trim() || say("New page");
  }

  private tab(id: string, name: string, apart: boolean): HTMLButtonElement {
    let tab = this.made.get(id);
    if (!tab) {
      tab = button("tab");
      tab.dataset.tab = id;
      tab.setAttribute("role", "tab");
      this.made.set(id, tab);
    }
    if (tab.textContent !== name) tab.textContent = name;
    tab.classList.toggle("apart", apart);
    return tab;
  }

  private offer(): void {
    const { pages, suggestions } = this;
    if (pages.length >= MOST_PAGES) {
      this.menu.replaceChildren(
        make(
          "p",
          "note",
          say(
            "Your notebook has the most pages that it can have ({most}). Remove a page to make a new one.",
            { most: MOST_PAGES },
          ),
        ),
      );
      return;
    }
    const row = (text: string, name: string, kind: Kind) => {
      const element = button("row", text);
      element.addEventListener("click", () => {
        this.menu.hidePopover();
        this.hooks.added(name, kind);
      });
      return element;
    };
    const taken = new Set(pages.map((page) => page.name));
    const names = suggestions.filter((name) => !taken.has(name));
    const prompts = pages.some((page) => page.kind === "copy")
      ? []
      : [row(say("Prompts"), say("Prompts"), "copy")];
    this.menu.replaceChildren(
      ...names.map((name) => row(name, name, "notes")),
      ...(names.length ? [make("hr", "rule")] : []),
      row(say("An empty page"), "", "notes"),
      ...prompts,
    );
  }

  private step(event: KeyboardEvent): void {
    const by = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
    const tabs = [...this.list.children].filter(
      (tab): tab is HTMLElement => tab instanceof HTMLElement,
    );
    const at = tabs.indexOf(event.target as HTMLElement);
    const next = by && at >= 0 ? tabs[(at + by + tabs.length) % tabs.length] : undefined;
    if (!next?.dataset.tab) return;
    event.preventDefault();
    this.hooks.picked(next.dataset.tab);
    this.made.get(next.dataset.tab)?.focus();
  }
}
