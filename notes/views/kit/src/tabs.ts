// The index tabs on the page's edge: Days, the person's own pages, and a plus button that offers new pages.

import { type Kind, MOST_PAGES, type PageEntry } from "@notes/contract";
import { say } from "@notes/words";
import { button, iconButton, make } from "./dom";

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
  private picked = "";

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
  }

  draw(pages: readonly PageEntry[], picked: string, suggestions: readonly string[]): void {
    const focused =
      document.activeElement instanceof HTMLElement
        ? document.activeElement.dataset.tab
        : undefined;
    const tab = (id: string, name: string, apart: boolean) => {
      const element = button("tab", name);
      element.dataset.tab = id;
      element.setAttribute("role", "tab");
      element.setAttribute("aria-selected", String(id === picked));
      element.tabIndex = id === picked ? 0 : -1;
      element.classList.toggle("apart", apart);
      return element;
    };
    this.list.replaceChildren(
      tab(DAYS, say("Days"), false),
      ...pages.map((page, at) =>
        tab(
          page.id,
          page.name.trim() || say("New page"),
          page.kind === "copy" && pages[at - 1]?.kind !== "copy",
        ),
      ),
    );
    if (focused) this.tab(focused)?.focus();
    // With many pages the tabs scroll, and a page that the person just made may be out of sight.
    if (picked !== this.picked)
      this.tab(picked)?.scrollIntoView({ block: "nearest", inline: "nearest" });
    this.picked = picked;
    this.offer(pages, suggestions);
  }

  private tab(id: string): HTMLElement | undefined {
    return [...this.list.children].find(
      (tab): tab is HTMLElement => tab instanceof HTMLElement && tab.dataset.tab === id,
    );
  }

  /** Fills the plus menu: pages named after the person's projects, an empty page, and a Prompts page. */
  private offer(pages: readonly PageEntry[], suggestions: readonly string[]): void {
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
    this.tab(next.dataset.tab)?.focus();
  }
}
