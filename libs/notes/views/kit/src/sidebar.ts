import type { DayEntry, PageEntry } from "@notes/contract";
import { say } from "@notes/words";
import { samePage } from "./book";
import {
  bucketLabel,
  type DateRange,
  dateBucket,
  dateOf,
  formatDayHeading,
  formatShortTime,
  matchesDateRange,
  monthGrid,
  monthLabel,
  weekdayLetters,
} from "./dates";
import { arrange, button, composingKey, icon, iconButton, label, make, moveFocus } from "./dom";
import { extractPreview } from "./lines";

export type RailMode = "notes" | "calendar";
export type ContentFilter = "all" | "notes" | "prompts" | "tasks" | "ink" | "files";
export type SortMode = "updated" | "created" | "title";

export interface NoteItem {
  readonly leaf: string;
  readonly kind: "note" | "prompt";
  readonly id: string;
  readonly title: string;
  readonly summary: string;
  readonly category: string;
  readonly timestamp: number;
  readonly createdAt: number;
  readonly pinned: boolean;
  readonly openTasks: number;
  readonly hasInk: boolean;
  readonly hasFiles: boolean;
}

interface NoteRow {
  readonly root: HTMLElement;
  readonly main: HTMLButtonElement;
  readonly pin: HTMLButtonElement;
  readonly more: HTMLButtonElement;
  item?: NoteItem;
  today?: string;
  query?: string;
  sort?: SortMode;
  category?: string;
}

export const UNCATEGORIZED = "__uncategorized__";

export interface SidebarFilter {
  query: string;
  date: DateRange;
  content: ContentFilter;
  category: string;
  sort: SortMode;
}

interface Hooks {
  canImport: boolean;
  modeChanged(mode: RailMode): void;
  picked(leaf: string): void;
  created(category: string): void;
  pinned(pageId: string): void;
  removed(pageId: string): void;
  addCategory(name: string): void;
  removeCategory(name: string): void;
  importMarkdown(): void;
  droppedMarkdown(files: readonly File[]): void;
  contextMenu(leaf: string, x: number, y: number, source?: HTMLElement): void;
  searched(query: string): void;
  queryChanged(query: string): void;
}

export interface SidebarData {
  readonly mode: RailMode;
  readonly today: string;
  readonly activeLeaf: string;
  readonly pages: readonly PageEntry[];
  readonly categories: readonly string[];
  readonly days: readonly DayEntry[];
  readonly bodyOf: (leaf: string) => {
    text: string;
    hasInk: boolean;
    hasFiles: boolean;
  };
}

const DATE_RANGES: readonly DateRange[] = ["all", "today", "week", "month", "older"];
const CONTENT_FILTERS: readonly ContentFilter[] = [
  "all",
  "notes",
  "prompts",
  "tasks",
  "ink",
  "files",
];
const SORTS: readonly SortMode[] = ["updated", "created", "title"];

function dateRangeName(range: DateRange): string {
  switch (range) {
    case "all":
      return say("Any date");
    case "today":
      return say("Today");
    case "week":
      return say("Last 7 days");
    case "month":
      return say("Last 30 days");
    case "older":
      return say("Older");
  }
}

function contentFilterName(cat: ContentFilter): string {
  switch (cat) {
    case "all":
      return say("All");
    case "notes":
      return say("Notes");
    case "prompts":
      return say("Prompts");
    case "tasks":
      return say("Tasks");
    case "ink":
      return say("Sketches");
    case "files":
      return say("Files");
  }
}

function sortName(sort: SortMode): string {
  switch (sort) {
    case "updated":
      return say("Last edited");
    case "created":
      return say("Date created");
    case "title":
      return say("Title");
  }
}

function appendMarked(parent: HTMLElement, text: string, query: string): void {
  if (!query) {
    parent.textContent = text;
    return;
  }
  const lower = text.toLowerCase();
  const needle = query.toLowerCase();
  let at = 0;
  parent.replaceChildren();
  while (at < text.length) {
    const found = lower.indexOf(needle, at);
    if (found < 0) {
      parent.append(document.createTextNode(text.slice(at)));
      break;
    }
    if (found > at) parent.append(document.createTextNode(text.slice(at, found)));
    const mark = document.createElement("mark");
    mark.className = "match";
    mark.textContent = text.slice(found, found + needle.length);
    parent.append(mark);
    at = found + needle.length;
  }
}

export class Sidebar {
  readonly root = make("aside", "sidebar");
  readonly filterPopover = make("div", "popover filter-popover");
  readonly categoryPopover = make("div", "popover cat-menu-popover");
  readonly filter: SidebarFilter = {
    query: "",
    date: "all",
    content: "all",
    category: "",
    sort: "updated",
  };

  private readonly headRow = make("div", "rail-head");
  private readonly modeTrack = make("div", "seg-track");
  private readonly notesTabBtn = button("rail-tab");
  private readonly calTabBtn = button("rail-tab");
  private readonly searchToggleBtn = iconButton(
    "rail-btn search-toggle",
    "search",
    say("Search notes"),
  );

  private readonly notesPane = make("div", "rail-pane");
  private readonly actionRow = make("div", "rail-action-row");
  private readonly newBtn = button("new-wide desktop-only");
  private readonly catPickerBtn = button("cat-compact");
  private readonly searchRow = make("div", "rail-search-row");
  private readonly searchInput = document.createElement("input");
  private readonly clearSearchBtn = iconButton("search-clear", "close", say("Clear search"));
  private readonly activeChips = make("div", "active-chips");
  private readonly list = make("div", "note-list");
  private readonly countEl = make("span", "rail-count");
  private readonly footFilterBtn = iconButton("rail-foot-btn", "filter", say("Filter notes"));
  private readonly importBtn = button("rail-import-btn");
  private readonly mobileNewBtn = button("mobile-new-btn mobile-only");

  private readonly calPane = make("div", "rail-pane");
  private readonly todayBanner = button("cal-today-banner");
  private readonly calCard = make("div", "cal-card");
  private readonly calList = make("div", "note-list");
  private readonly calCountEl = make("span", "rail-count");

  private readonly hooks: Hooks;
  private allCategories: string[] = [];
  private categoryCounts = new Map<string, number>();
  private totalNotesCount = 0;
  private uncategorizedCount = 0;
  private searchOpen = false;
  private calYear = new Date().getFullYear();
  private calMonth = new Date().getMonth();
  private syncedCalDay = "";
  private dragDepth = 0;
  private lastData: SidebarData | undefined;
  private lastCalTabDay = "";
  private readonly rows = new Map<string, NoteRow>();
  private readonly previewCache = new Map<
    string,
    { page: PageEntry; text: string; item: NoteItem }
  >();
  private remoteMatches: ReadonlySet<string> | undefined;
  private searchTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.setAttribute("aria-label", say("Notes"));

    this.modeTrack.setAttribute("role", "tablist");
    this.modeTrack.setAttribute("aria-label", say("Notes"));
    for (const [name, tab, panel] of [
      ["notes", this.notesTabBtn, this.notesPane],
      ["calendar", this.calTabBtn, this.calPane],
    ] as const) {
      tab.id = `tab-${name}`;
      panel.id = `panel-${name}`;
      tab.setAttribute("aria-controls", panel.id);
      panel.setAttribute("role", "tabpanel");
      panel.setAttribute("aria-labelledby", tab.id);
    }
    this.modeTrack.addEventListener("keydown", (event) => {
      if (event.metaKey || event.ctrlKey || event.altKey || composingKey(event)) return;
      const next = event.target === this.notesTabBtn ? this.calTabBtn : this.notesTabBtn;
      const target =
        event.key === "Home"
          ? this.notesTabBtn
          : event.key === "End"
            ? this.calTabBtn
            : event.key === "ArrowLeft" || event.key === "ArrowRight"
              ? next
              : undefined;
      if (!target) return;
      event.preventDefault();
      target.focus();
    });
    this.notesTabBtn.setAttribute("role", "tab");
    this.notesTabBtn.append(make("span", "", say("Notes")));
    this.notesTabBtn.addEventListener("click", () => this.hooks.modeChanged("notes"));

    this.calTabBtn.setAttribute("role", "tab");
    this.calTabBtn.addEventListener("click", () => this.hooks.modeChanged("calendar"));

    this.modeTrack.append(this.notesTabBtn, this.calTabBtn);

    this.searchToggleBtn.addEventListener("click", () => {
      if (this.lastData?.mode === "calendar") {
        this.hooks.modeChanged("notes");
      }
      this.searchOpen = !this.searchOpen || this.filter.query !== "";
      this.syncSearchVisibility();
      if (this.searchOpen) {
        requestAnimationFrame(() => this.searchInput.focus());
      }
    });

    this.headRow.append(this.modeTrack, this.searchToggleBtn);

    this.categoryPopover.id = "notes-categories";
    this.categoryPopover.popover = "auto";
    this.categoryPopover.setAttribute("role", "dialog");
    this.categoryPopover.setAttribute("aria-label", say("Categories"));
    this.catPickerBtn.setAttribute("popovertarget", this.categoryPopover.id);

    const newLhs = make("span", "new-wide-lhs");
    newLhs.append(icon("plus"), make("span", "", say("New note")));
    const kbd = document.createElement("kbd");
    kbd.textContent = /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘N" : "Ctrl+N";
    this.newBtn.append(newLhs, kbd);
    label(this.newBtn, say("New note"));

    this.actionRow.append(this.newBtn, this.catPickerBtn);

    const searchWrap = make("div", "search-well");
    const searchIcon = icon("search");
    searchIcon.classList.add("search-icon");
    this.searchInput.type = "search";
    this.searchInput.className = "search-input";
    this.searchInput.placeholder = say("Search notes…");
    this.searchInput.setAttribute("aria-label", say("Search notes"));
    this.clearSearchBtn.hidden = true;
    searchWrap.append(searchIcon, this.searchInput, this.clearSearchBtn);

    this.filterPopover.id = "notes-filter";
    this.filterPopover.popover = "auto";
    this.filterPopover.setAttribute("role", "dialog");
    this.filterPopover.setAttribute("aria-label", say("Filter notes"));
    this.footFilterBtn.setAttribute("popovertarget", this.filterPopover.id);

    this.searchRow.append(searchWrap);
    this.searchRow.hidden = true;

    this.list.setAttribute("role", "group");
    this.list.setAttribute("aria-label", say("Notes"));

    const notesFoot = make("div", "rail-foot");
    const footLeft = make("div", "rail-foot-left");
    footLeft.append(this.countEl, this.footFilterBtn);
    this.importBtn.append(icon("download"), make("span", "", say("Import .md")));
    label(this.importBtn, say("Import Markdown (.md)"));
    this.importBtn.addEventListener("click", () => this.hooks.importMarkdown());

    this.mobileNewBtn.append(icon("plus"), make("span", "", say("New note")));
    this.mobileNewBtn.addEventListener("click", () => this.hooks.created(this.activeCategory));

    const footRight = make("div", "rail-foot-right");
    if (hooks.canImport) footRight.append(this.importBtn);
    footRight.append(this.mobileNewBtn);
    notesFoot.append(footLeft, footRight);

    this.notesPane.append(this.actionRow, this.searchRow, this.activeChips, this.list, notesFoot);

    const calTop = make("div", "cal-pane-top");
    calTop.append(this.todayBanner, this.calCard);
    const calFoot = make("div", "rail-foot");
    calFoot.append(this.calCountEl);
    this.calPane.append(calTop, this.calList, calFoot);

    this.root.append(this.headRow, this.notesPane, this.calPane);

    this.root.addEventListener("dragenter", (event) => {
      if (!hooks.canImport || !event.dataTransfer?.types.includes("Files")) return;
      event.preventDefault();
      this.dragDepth += 1;
      this.root.classList.add("drop-target");
    });
    this.root.addEventListener("dragover", (event) => {
      if (!hooks.canImport || !event.dataTransfer?.types.includes("Files")) return;
      event.preventDefault();
    });
    this.root.addEventListener("dragleave", () => {
      this.dragDepth = Math.max(0, this.dragDepth - 1);
      if (this.dragDepth === 0) this.root.classList.remove("drop-target");
    });
    this.root.addEventListener("drop", (event) => {
      this.dragDepth = 0;
      this.root.classList.remove("drop-target");
      if (!hooks.canImport) return;
      const files = event.dataTransfer?.files ? [...event.dataTransfer.files] : [];
      const mdFiles = files.filter(
        (f) => /\.(md|markdown|txt)$/i.test(f.name) || f.type.startsWith("text/"),
      );
      if (!mdFiles.length) return;
      event.preventDefault();
      event.stopPropagation();
      this.hooks.droppedMarkdown(mdFiles);
    });

    const commitSearch = () => {
      if (this.filter.query !== this.searchInput.value) this.setQuery(this.searchInput.value);
    };
    this.searchInput.addEventListener("input", (event) => {
      if (!(event instanceof InputEvent && event.isComposing)) commitSearch();
    });
    this.searchInput.addEventListener("compositionend", commitSearch);

    this.searchInput.addEventListener("keydown", (event) => {
      if (composingKey(event)) return;
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        if (this.filter.query) {
          this.clearQuery();
        } else {
          this.searchOpen = false;
          this.syncSearchVisibility();
        }
      } else if (event.key === "ArrowDown") {
        const first = this.list.querySelector<HTMLButtonElement>(".note-row-main");
        if (!first) return;
        event.preventDefault();
        first.focus();
      }
    });

    this.clearSearchBtn.addEventListener("click", () => {
      this.clearQuery();
      this.searchInput.focus();
    });

    this.newBtn.addEventListener("click", () =>
      this.hooks.created(this.filter.category === UNCATEGORIZED ? "" : this.filter.category),
    );

    this.categoryPopover.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") this.drawCategoryPopover();
    });

    this.todayBanner.addEventListener("click", () => {
      if (!this.lastData) return;
      const d = dateOf(this.lastData.today);
      this.calYear = d.getFullYear();
      this.calMonth = d.getMonth();
      this.hooks.picked(`day:${this.lastData.today}`);
    });
    this.todayBanner.addEventListener("contextmenu", (event) => {
      if (!this.lastData) return;
      event.preventDefault();
      this.hooks.contextMenu(`day:${this.lastData.today}`, event.clientX, event.clientY);
    });

    this.filterPopover.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") this.drawFilterPopover();
    });

    this.list.addEventListener("keydown", (event) => {
      const row = event.target instanceof HTMLElement ? event.target.closest(".note-row") : null;
      moveFocus(event, this.list, ".note-row-main", row?.querySelector(".note-row-main") ?? null);
    });
  }

  get activeCategory(): string {
    return this.filter.category === UNCATEGORIZED ? "" : this.filter.category;
  }

  focusSearch(): void {
    this.searchOpen = true;
    this.syncSearchVisibility();
    requestAnimationFrame(() => {
      this.searchInput.focus();
      this.searchInput.select();
    });
  }

  private syncSearchVisibility(): void {
    const show = this.searchOpen || this.filter.query !== "";
    this.searchRow.hidden = !show;
    this.searchToggleBtn.setAttribute("aria-pressed", String(show));
  }

  private clearQuery(): void {
    this.searchInput.value = "";
    this.setQuery("");
  }

  private setQuery(value: string): void {
    clearTimeout(this.searchTimer);
    this.filter.query = value;
    this.remoteMatches = undefined;
    this.clearSearchBtn.hidden = value === "";
    const query = value.trim();
    this.hooks.queryChanged(query);
    if (this.lastData) this.draw(this.lastData);
    if (query.length >= 2) {
      this.searchTimer = setTimeout(() => this.hooks.searched(query), 120);
    }
  }

  searchResult(query: string, leaves: readonly string[]): void {
    if (query !== this.filter.query.trim()) return;
    this.remoteMatches = new Set(leaves);
    if (this.lastData) this.draw(this.lastData);
  }

  private hasActiveFilter(): boolean {
    return (
      this.filter.date !== "all" || this.filter.content !== "all" || this.filter.sort !== "updated"
    );
  }

  draw(data: SidebarData): void {
    this.lastData = data;
    const isCal = data.mode === "calendar";
    this.modeTrack.dataset.mode = data.mode;
    this.notesTabBtn.tabIndex = isCal ? -1 : 0;
    this.calTabBtn.tabIndex = isCal ? 0 : -1;
    this.notesTabBtn.setAttribute("aria-selected", String(!isCal));
    this.calTabBtn.setAttribute("aria-selected", String(isCal));
    this.notesPane.hidden = isCal;
    this.calPane.hidden = !isCal;

    if (data.today !== this.lastCalTabDay) {
      this.lastCalTabDay = data.today;
      const todayInfo = formatDayHeading(data.today);
      const tinyLeaf = make("span", "cal-tiny");
      tinyLeaf.append(
        make("span", "cal-tiny-month", todayInfo.monthShort),
        make("span", "cal-tiny-day", todayInfo.number),
      );
      this.calTabBtn.replaceChildren(tinyLeaf, make("span", "", say("Calendar")));
    }

    if (isCal) {
      if (data.activeLeaf.startsWith("day:")) {
        const day = data.activeLeaf.slice(4);
        if (day !== this.syncedCalDay) {
          this.syncedCalDay = day;
          const d = dateOf(day);
          this.calYear = d.getFullYear();
          this.calMonth = d.getMonth();
        }
      }
      this.drawCalendarPane(data);
    } else {
      this.syncSearchVisibility();
      this.drawNotesPane(data);
    }
  }

  private drawNotesPane(data: SidebarData): void {
    const items = this.collectNoteItems(data);
    const catSet = new Set<string>(data.categories);
    const counts = new Map<string, number>();
    let uncat = 0;
    for (const item of items) {
      if (item.category) {
        catSet.add(item.category);
        counts.set(item.category, (counts.get(item.category) ?? 0) + 1);
      } else {
        uncat += 1;
      }
    }
    this.allCategories = [...catSet];
    this.categoryCounts = counts;
    this.totalNotesCount = items.length;
    this.uncategorizedCount = uncat;

    if (
      this.filter.category &&
      this.filter.category !== UNCATEGORIZED &&
      !catSet.has(this.filter.category)
    ) {
      this.filter.category = "";
    }

    this.drawCategoryPickerButton();

    const filtered = this.applyNoteFilters(items, data);
    this.sortNoteItems(filtered);

    this.footFilterBtn.classList.toggle("active", this.hasActiveFilter());
    this.drawActiveChips();
    this.drawNoteList(filtered, data);

    const countText =
      filtered.length === 1 ? say("1 note") : say("{count} notes", { count: filtered.length });
    this.countEl.textContent = countText;

    if (this.filterPopover.matches(":popover-open")) this.drawFilterPopover();
    if (this.categoryPopover.matches(":popover-open")) this.drawCategoryPopover();
  }

  private drawCategoryPickerButton(): void {
    const labelText =
      this.filter.category === ""
        ? say("All")
        : this.filter.category === UNCATEGORIZED
          ? say("Uncategorized")
          : this.filter.category;
    this.catPickerBtn.classList.toggle("scoped", this.filter.category !== "");
    this.catPickerBtn.replaceChildren(
      make("span", "cat-compact-label", labelText),
      icon("chevronDown"),
    );
  }

  private drawCategoryPopover(): void {
    const parts: HTMLElement[] = [make("div", "pop-heading", say("Categories"))];
    const list = make("div", "cat-pop-list");

    const addRow = (text: string, value: string, count: number, removable: boolean) => {
      const row = make("div", "cat-menu-row");
      const main = button("cat-menu-main");
      const selected = this.filter.category === value;
      main.classList.toggle("is-chosen", selected);
      main.setAttribute("aria-current", selected ? "true" : "false");
      main.append(
        icon(selected ? "check" : "tag"),
        make("span", "cat-menu-name", text),
        make("span", "cat-menu-count", String(count)),
      );
      main.addEventListener("click", () => {
        this.filter.category = value;
        this.categoryPopover.hidePopover();
        if (this.lastData) this.draw(this.lastData);
      });
      row.append(main);
      if (removable) {
        const del = iconButton("cat-menu-del", "trash", say("Remove category"));
        del.addEventListener("click", (e) => {
          e.stopPropagation();
          if (this.filter.category === value) this.filter.category = "";
          this.hooks.removeCategory(value);
        });
        row.append(del);
      }
      list.append(row);
    };

    addRow(say("All notes"), "", this.totalNotesCount, false);
    for (const cat of this.allCategories) {
      addRow(cat, cat, this.categoryCounts.get(cat) ?? 0, true);
    }
    if (this.allCategories.length > 0 && this.uncategorizedCount > 0) {
      addRow(say("Uncategorized"), UNCATEGORIZED, this.uncategorizedCount, false);
    }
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
      this.hooks.addCategory(clean);
      this.filter.category = clean;
      this.categoryPopover.hidePopover();
      if (this.lastData) this.draw(this.lastData);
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

  private collectNoteItems(data: SidebarData): NoteItem[] {
    const active = new Set<string>();
    const items = data.pages.map((page) => {
      const leaf = `page:${page.id}`;
      active.add(leaf);
      const body = data.bodyOf(leaf);
      const cached = this.previewCache.get(leaf);
      if (
        cached &&
        samePage(page, cached.page) &&
        cached.text === body.text &&
        cached.item.hasInk === body.hasInk &&
        cached.item.hasFiles === body.hasFiles
      ) {
        return cached.item;
      }
      const info =
        cached && cached.text === body.text && cached.page.name === page.name
          ? cached.item
          : extractPreview(body.text, page.name);
      const ts = page.updatedAt || page.createdAt;
      const item: NoteItem = {
        leaf,
        kind: page.kind === "copy" ? "prompt" : "note",
        id: page.id,
        title: info.title || say("New note"),
        summary: info.summary,
        category: page.category ?? "",
        timestamp: ts,
        createdAt: page.createdAt || ts,
        pinned: page.pinned,
        openTasks: info.openTasks,
        hasInk: body.hasInk,
        hasFiles: body.hasFiles,
      };
      this.previewCache.set(leaf, { page, text: body.text, item });
      return item;
    });
    if (this.previewCache.size > active.size) {
      for (const leaf of this.previewCache.keys()) {
        if (!active.has(leaf)) {
          this.previewCache.delete(leaf);
          this.rows.delete(leaf);
        }
      }
    }
    return items;
  }

  private applyNoteFilters(items: NoteItem[], data: SidebarData): NoteItem[] {
    const q = this.filter.query.trim().toLowerCase();
    return items.filter((item) => {
      if (this.filter.category === UNCATEGORIZED) {
        if (item.category !== "") return false;
      } else if (this.filter.category && item.category !== this.filter.category) {
        return false;
      }
      if (!matchesDateRange(item.timestamp, this.filter.date, data.today)) return false;
      switch (this.filter.content) {
        case "notes":
          if (item.kind !== "note") return false;
          break;
        case "prompts":
          if (item.kind !== "prompt") return false;
          break;
        case "tasks":
          if (item.openTasks === 0) return false;
          break;
        case "ink":
          if (!item.hasInk) return false;
          break;
        case "files":
          if (!item.hasFiles) return false;
          break;
      }
      if (q) {
        if (this.remoteMatches?.has(item.leaf)) return true;
        const body = data.bodyOf(item.leaf).text.toLowerCase();
        const hay = `${item.title} ${item.summary} ${item.category} ${body}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }

  private sortNoteItems(items: NoteItem[]): void {
    items.sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      if (this.filter.sort === "title") return a.title.localeCompare(b.title);
      if (this.filter.sort === "created") return b.createdAt - a.createdAt;
      return b.timestamp - a.timestamp;
    });
  }

  private drawActiveChips(): void {
    const chips: HTMLElement[] = [];
    const makeChip = (text: string, onRemove: () => void) => {
      const chip = button("filter-chip");
      chip.append(make("span", "", text), icon("close"));
      chip.addEventListener("click", () => {
        onRemove();
        if (this.lastData) this.draw(this.lastData);
      });
      return chip;
    };
    if (this.filter.date !== "all") {
      chips.push(makeChip(dateRangeName(this.filter.date), () => (this.filter.date = "all")));
    }
    if (this.filter.content !== "all") {
      chips.push(
        makeChip(contentFilterName(this.filter.content), () => (this.filter.content = "all")),
      );
    }
    if (this.filter.sort !== "updated") {
      chips.push(makeChip(sortName(this.filter.sort), () => (this.filter.sort = "updated")));
    }
    this.activeChips.hidden = chips.length === 0;
    this.activeChips.replaceChildren(...chips);
  }

  private drawNoteList(items: readonly NoteItem[], data: SidebarData): void {
    const q = this.filter.query.trim();
    const matchingDays = q
      ? data.days.filter((d) => {
          const leaf = `day:${d.day}`;
          if (this.remoteMatches?.has(leaf)) return true;
          return `${d.day} ${d.title} ${d.preview}`.toLowerCase().includes(q.toLowerCase());
        })
      : [];
    if (!items.length && !matchingDays.length) {
      const empty = make("div", "list-empty");
      empty.append(
        make(
          "p",
          "list-empty-title",
          q || this.hasActiveFilter() || this.filter.category
            ? say("No matching notes")
            : say("No notes yet"),
        ),
      );
      if (q || this.hasActiveFilter()) {
        const reset = button("list-empty-btn", say("Clear filters"));
        reset.addEventListener("click", () => {
          this.filter.date = "all";
          this.filter.content = "all";
          this.filter.sort = "updated";
          this.clearQuery();
        });
        empty.append(reset);
      } else {
        const create = button("list-empty-btn", say("New note"));
        create.addEventListener("click", () => this.hooks.created(this.activeCategory));
        empty.append(create);
      }
      this.list.replaceChildren(empty);
      return;
    }

    const groups = new Map<string, NoteItem[]>();
    for (const item of items) {
      const bucket = item.pinned
        ? "pinned"
        : this.filter.sort === "title"
          ? "all"
          : dateBucket(
              this.filter.sort === "created" ? item.createdAt : item.timestamp,
              data.today,
            );
      const list = groups.get(bucket) ?? [];
      list.push(item);
      groups.set(bucket, list);
    }

    const children: HTMLElement[] = [];
    for (const [bucket, groupItems] of groups) {
      if (bucket !== "all") {
        children.push(make("div", "group-label", bucketLabel(bucket)));
      }
      for (const item of groupItems) {
        children.push(this.renderNoteRow(item, data, q));
      }
    }
    if (matchingDays.length) {
      children.push(make("div", "group-label", say("Calendar")));
      for (const d of matchingDays) {
        const h = formatDayHeading(d.day);
        const row = make("div", "note-row cal-entry-row");
        const main = button("note-row-main cal-entry-main");
        main.addEventListener("click", () => this.hooks.picked(`day:${d.day}`));
        const topLine = make("div", "note-row-top");
        topLine.append(
          make("span", "cal-entry-date", `${h.weekdayShort} ${h.number}`),
          make("span", "note-row-title", d.title || h.month),
        );
        const subLine = make("div", "note-row-sub");
        subLine.append(make("span", "note-row-snippet", d.preview || h.month));
        main.append(topLine, subLine);
        row.append(main);
        children.push(row);
      }
    }
    const focused = document.activeElement;
    arrange(this.list, children);
    if (
      focused instanceof HTMLButtonElement &&
      this.list.contains(focused) &&
      focused !== document.activeElement
    ) {
      focused.focus({ preventScroll: true });
    }
  }

  private createNoteRow(leaf: string, id: string): NoteRow {
    const root = make("div", "note-row");
    const main = button("note-row-main");
    main.addEventListener("click", () => this.hooks.picked(leaf));
    root.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      this.hooks.contextMenu(leaf, event.clientX, event.clientY);
    });
    const actions = make("div", "note-row-actions");
    const pin = iconButton("row-act", "pin", say("Pin"));
    pin.addEventListener("click", () => this.hooks.pinned(id));
    const remove = iconButton("row-act danger", "trash", say("Remove note"));
    remove.addEventListener("click", () => this.hooks.removed(id));
    actions.append(pin, remove);
    const more = iconButton("row-more", "more", say("More"));
    more.setAttribute("aria-haspopup", "menu");
    more.addEventListener("click", () => {
      const rect = more.getBoundingClientRect();
      this.hooks.contextMenu(leaf, rect.right, rect.bottom, more);
    });
    root.append(main, actions, more);
    const row = { root, main, pin, more };
    this.rows.set(leaf, row);
    return row;
  }

  private renderNoteRow(item: NoteItem, data: SidebarData, query: string): HTMLElement {
    const row = this.rows.get(item.leaf) ?? this.createNoteRow(item.leaf, item.id);
    const selected = item.leaf === data.activeLeaf;
    if (selected !== row.root.classList.contains("selected")) {
      row.root.classList.toggle("selected", selected);
      if (selected) row.main.setAttribute("aria-current", "page");
      else row.main.removeAttribute("aria-current");
    }
    const { sort, category } = this.filter;
    if (
      row.item === item &&
      row.query === query &&
      row.today === data.today &&
      row.sort === sort &&
      row.category === category
    )
      return row.root;
    row.item = item;
    row.query = query;
    row.today = data.today;
    row.sort = sort;
    row.category = category;
    row.pin.classList.toggle("active", item.pinned);
    label(row.pin, item.pinned ? say("Unpin") : say("Pin"));
    label(row.more, `${say("More")} · ${item.title}`);

    const topLine = make("div", "note-row-top");
    const titleEl = make("span", "note-row-title");
    appendMarked(titleEl, item.title, query);
    topLine.append(titleEl);

    const badges = make("span", "note-row-signs");
    if (item.pinned) badges.append(icon("pin"));
    if (item.kind === "prompt") badges.append(icon("prompts"));
    if (item.openTasks > 0) badges.append(make("span", "row-task-count", String(item.openTasks)));
    if (item.hasInk) badges.append(icon("pen"));
    if (item.hasFiles) badges.append(icon("paperclip"));
    if (badges.childElementCount) topLine.append(badges);

    const subLine = make("div", "note-row-sub");
    const timeText = formatShortTime(
      this.filter.sort === "created" ? item.createdAt : item.timestamp,
      data.today,
      false,
    );
    if (timeText) subLine.append(make("span", "note-row-time", timeText));
    if (item.category && !this.filter.category) {
      subLine.append(make("span", "note-row-cat", item.category));
    }
    const snippetEl = make("span", "note-row-snippet");
    appendMarked(snippetEl, item.summary || say("No additional text"), query);
    subLine.append(snippetEl);

    row.main.replaceChildren(topLine, subLine);
    return row.root;
  }

  /* ── Dedicated Calendar Pane (Never Mixed with Notes) ──────────────────── */

  private drawCalendarPane(data: SidebarData): void {
    const selectedDay = data.activeLeaf.startsWith("day:") ? data.activeLeaf.slice(4) : data.today;

    const todayInfo = formatDayHeading(data.today);
    const todayBody = data.bodyOf(`day:${data.today}`);
    const todayPreview = extractPreview(todayBody.text);
    this.todayBanner.classList.toggle("selected", selectedDay === data.today);

    const leaf = make("div", "cal-leaf");
    leaf.append(
      make("span", "cal-leaf-month", todayInfo.monthShort),
      make("span", "cal-leaf-day", todayInfo.number),
    );
    const meta = make("div", "cal-today-meta");
    meta.append(
      make("span", "cal-today-title", `${say("Today")} · ${todayInfo.weekday}`),
      make("span", "cal-today-sub", todayPreview.title || todayInfo.month),
    );
    const right = make("div", "today-right");
    if (todayPreview.openTasks > 0) {
      right.append(make("span", "task-pill", String(todayPreview.openTasks)));
    }
    this.todayBanner.replaceChildren(leaf, meta, right);

    const writtenDays = new Map<string, { title: string; preview: string; openTasks: number }>();
    for (const d of data.days) {
      writtenDays.set(d.day, { title: d.title, preview: d.preview, openTasks: d.openTasks });
    }
    const todayLive = data.bodyOf(`day:${data.today}`);
    if (todayLive.text.trim() || todayLive.hasInk || todayLive.hasFiles) {
      writtenDays.set(data.today, {
        title: todayPreview.title,
        preview: todayPreview.summary,
        openTasks: todayPreview.openTasks,
      });
    } else {
      writtenDays.delete(data.today);
    }
    if (selectedDay !== data.today) {
      const selLive = data.bodyOf(`day:${selectedDay}`);
      if (selLive.text.trim() || selLive.hasInk || selLive.hasFiles) {
        const p = extractPreview(selLive.text);
        writtenDays.set(selectedDay, {
          title: p.title,
          preview: p.summary,
          openTasks: p.openTasks,
        });
      } else {
        writtenDays.delete(selectedDay);
      }
    }

    const head = make("div", "cal-nav");
    const prev = iconButton("cal-nav-btn", "before", say("Previous month"));
    const next = iconButton("cal-nav-btn", "after", say("Next month"));
    const title = make("span", "cal-month-title", monthLabel(this.calYear, this.calMonth));
    prev.addEventListener("click", () => {
      this.calMonth -= 1;
      if (this.calMonth < 0) {
        this.calMonth = 11;
        this.calYear -= 1;
      }
      this.drawCalendarPane(data);
    });
    next.addEventListener("click", () => {
      this.calMonth += 1;
      if (this.calMonth > 11) {
        this.calMonth = 0;
        this.calYear += 1;
      }
      this.drawCalendarPane(data);
    });
    head.append(prev, title, next);

    const weekdays = make("div", "cal-weekdays");
    for (const letter of weekdayLetters()) {
      weekdays.append(make("span", "cal-wd", letter));
    }

    const grid = make("div", "cal-grid");
    for (const cell of monthGrid(this.calYear, this.calMonth)) {
      const btn = button("cal-cell");
      btn.classList.toggle("outside", !cell.inMonth);
      btn.classList.toggle("is-today", cell.day === data.today);
      btn.classList.toggle("is-selected", cell.day === selectedDay);
      btn.classList.toggle("has-entry", writtenDays.has(cell.day));
      btn.setAttribute("aria-pressed", String(cell.day === selectedDay));
      btn.append(make("span", "cal-cell-num", String(cell.num)));
      if (writtenDays.has(cell.day)) {
        btn.append(make("span", "cal-cell-dot"));
      }
      btn.addEventListener("click", () => this.hooks.picked(`day:${cell.day}`));
      grid.append(btn);
    }

    this.calCard.replaceChildren(head, weekdays, grid);

    const monthPrefix = `${this.calYear}-${String(this.calMonth + 1).padStart(2, "0")}-`;
    const allDays = [...writtenDays.entries()].sort(([a], [b]) => b.localeCompare(a));
    const inMonth = allDays.filter(([day]) => day.startsWith(monthPrefix));
    const shown = inMonth.length ? inMonth : allDays.slice(0, 12);

    const rows: HTMLElement[] = [];
    if (shown.length) {
      rows.push(
        make(
          "div",
          "group-label",
          inMonth.length ? say("Daily entries") : say("Recent daily entries"),
        ),
      );
      for (const [day, info] of shown) {
        const selected = day === selectedDay;
        const h = formatDayHeading(day);
        const row = make("div", "note-row cal-entry-row");
        row.classList.toggle("selected", selected);
        const main = button("note-row-main cal-entry-main");
        main.addEventListener("click", () => this.hooks.picked(`day:${day}`));
        row.addEventListener("contextmenu", (event) => {
          event.preventDefault();
          this.hooks.contextMenu(`day:${day}`, event.clientX, event.clientY);
        });

        const topLine = make("div", "note-row-top");
        const dayTag = day === data.today ? say("Today") : `${h.weekdayShort} ${h.number}`;
        topLine.append(
          make("span", "cal-entry-date", dayTag),
          make("span", "note-row-title", info.title || h.month),
        );
        if (info.openTasks > 0) {
          topLine.append(make("span", "row-task-count", String(info.openTasks)));
        }

        const subLine = make("div", "note-row-sub");
        subLine.append(make("span", "note-row-snippet", info.preview || h.month));
        main.append(topLine, subLine);
        row.append(main);
        rows.push(row);
      }
    } else {
      const empty = make("div", "list-empty");
      empty.append(make("p", "list-empty-title", say("Pick any day on the calendar to write.")));
      rows.push(empty);
    }

    this.calList.replaceChildren(...rows);
    this.calCountEl.textContent =
      allDays.length === 1
        ? say("1 day written")
        : say("{count} days written", { count: allDays.length });
  }

  private drawFilterPopover(): void {
    const section = (heading: string, pills: HTMLElement[]) => {
      const box = make("div", "pop-section");
      box.append(make("div", "pop-heading", heading));
      const grid = make("div", "pill-grid");
      grid.append(...pills);
      box.append(grid);
      return box;
    };

    const pill = (text: string, active: boolean, onClick: () => void) => {
      const btn = button("pill", text);
      btn.setAttribute("aria-pressed", String(active));
      btn.addEventListener("click", () => {
        onClick();
        if (this.lastData) this.draw(this.lastData);
      });
      return btn;
    };

    const parts: HTMLElement[] = [
      section(
        say("Date"),
        DATE_RANGES.map((range) =>
          pill(dateRangeName(range), this.filter.date === range, () => {
            this.filter.date = range;
          }),
        ),
      ),
      section(
        say("Show"),
        CONTENT_FILTERS.map((cat) =>
          pill(contentFilterName(cat), this.filter.content === cat, () => {
            this.filter.content = cat;
          }),
        ),
      ),
      section(
        say("Sort by"),
        SORTS.map((sort) =>
          pill(sortName(sort), this.filter.sort === sort, () => {
            this.filter.sort = sort;
          }),
        ),
      ),
    ];

    if (this.hasActiveFilter()) {
      const clear = button("pop-reset", say("Reset filters"));
      clear.addEventListener("click", () => {
        this.filter.date = "all";
        this.filter.content = "all";
        this.filter.sort = "updated";
        if (this.lastData) this.draw(this.lastData);
      });
      parts.push(clear);
    }

    this.filterPopover.replaceChildren(...parts);
  }
}
