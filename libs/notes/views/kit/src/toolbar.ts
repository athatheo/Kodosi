import { say } from "@notes/words";
import { button, type IconName, icon, iconButton, label, make } from "./dom";
import type { LineKind } from "./lines";

export type InlineFormat = "bold" | "italic" | "strike" | "code";
export type InsertAction =
  | "h1"
  | "h2"
  | "h3"
  | "ul"
  | "ol"
  | "open"
  | "quote"
  | "code"
  | "table"
  | "hr"
  | "ink"
  | "file"
  | "timestamp";

interface TopBarHooks {
  toggleSidebar(): void;
  newNote(): void;
  toggleFormatBar(): void;
  toggleDrawMode(): void;
  toolsAtBottom(): boolean | undefined;
  moveTools(): void;
  attachFile(): void;
  togglePin(): void;
  togglePromptMode(): void;
  importMarkdown(): void;
  exportMarkdown(): void;
  inkOnly(): boolean;
  saveInk(): void;
  deleteNote(): void;
}

export interface NoteMetaInfo {
  readonly isDay: boolean;
  readonly isPrompt: boolean;
  readonly pinned: boolean;
  readonly stamp: string;
  readonly created: string;
  readonly updated: string;
  readonly words: number;
  readonly chars: number;
}

export class EditorChrome {
  readonly topBar = make("header", "topbar");
  readonly formatBar = make("div", "format-bar");
  readonly mobileDock = make("div", "mobile-dock");
  readonly morePopover = make("div", "popover more-popover");
  readonly infoPopover = make("div", "popover info-popover");

  private readonly sidebarBtn = iconButton(
    "bar-btn desktop-only",
    "sidebar",
    say("Toggle sidebar"),
  );
  private readonly backBtn = button("bar-btn back-btn mobile-only");
  private readonly backLabel = make("span", "", say("Notes"));
  private readonly quickNewBtn = iconButton("bar-btn desktop-only", "plus", say("New note"));
  private readonly stampBtn = button("stamp-btn");
  private readonly formatBtn = iconButton("bar-btn desktop-only", "format", say("Format"));
  private readonly penBtn = iconButton("bar-btn desktop-only", "pen", say("Draw"));
  private readonly attachBtn = iconButton("bar-btn desktop-only", "attach", say("Attach file"));
  private readonly shareBtn = button("bar-btn share-btn");
  private readonly moreBtn = iconButton("bar-btn", "more", say("More"));
  private readonly mobileFmtBtn: HTMLButtonElement;
  private readonly mobilePenBtn: HTMLButtonElement;

  private readonly formatKeys = new Map<string, HTMLButtonElement>();
  private readonly hooks: TopBarHooks;
  private meta: NoteMetaInfo = {
    isDay: false,
    isPrompt: false,
    pinned: false,
    stamp: "",
    created: "",
    updated: "",
    words: 0,
    chars: 0,
  };
  private writingTimer: ReturnType<typeof setTimeout> | undefined;
  private formatOpen = false;
  private drawingOn = false;

  constructor(
    hooks: TopBarHooks,
    onBlock: (action: InsertAction) => void,
    onInline: (fmt: InlineFormat) => void,
  ) {
    this.hooks = hooks;

    this.infoPopover.id = "notes-info";
    this.infoPopover.popover = "auto";
    this.infoPopover.setAttribute("role", "dialog");
    this.infoPopover.setAttribute("aria-label", say("Note info"));
    this.stampBtn.setAttribute("popovertarget", this.infoPopover.id);
    this.infoPopover.addEventListener("beforetoggle", (e) => {
      if (e.newState === "open") this.renderInfoPopover();
    });

    this.morePopover.id = "notes-more";
    this.morePopover.popover = "auto";
    this.morePopover.setAttribute("role", "menu");
    this.morePopover.setAttribute("aria-label", say("More"));
    this.moreBtn.setAttribute("popovertarget", this.morePopover.id);
    this.morePopover.addEventListener("beforetoggle", (e) => {
      if (e.newState === "open") this.renderMorePopover();
    });

    this.shareBtn.setAttribute("popovertarget", "notes-share");
    this.shareBtn.append(icon("share"), make("span", "share-label", say("Share")));
    label(this.shareBtn, say("Share or send to agent"));

    this.backBtn.append(icon("before"), this.backLabel);
    this.backBtn.addEventListener("click", () => this.hooks.toggleSidebar());

    const left = make("div", "topbar-left");
    left.append(this.backBtn, this.sidebarBtn, this.quickNewBtn, this.stampBtn);

    const right = make("div", "topbar-right");
    right.append(this.formatBtn, this.penBtn, this.attachBtn, this.shareBtn, this.moreBtn);

    this.topBar.append(left, right);

    this.mobileDock.setAttribute("role", "toolbar");
    this.mobileDock.setAttribute("aria-label", say("Formatting"));
    const dockKey = (glyph: IconName, title: string, run: () => void) => {
      const btn = iconButton("dock-btn", glyph, title);
      btn.addEventListener("mousedown", (e) => e.preventDefault());
      btn.addEventListener("click", run);
      return btn;
    };
    this.mobileFmtBtn = dockKey("format", say("Format"), hooks.toggleFormatBar);
    this.mobilePenBtn = dockKey("pen", say("Draw"), hooks.toggleDrawMode);
    this.mobileDock.append(
      this.mobileFmtBtn,
      dockKey("checklist", say("Checklist"), () => onBlock("open")),
      dockKey("bullet", say("Bullet list"), () => onBlock("ul")),
      dockKey("table", say("Table"), () => onBlock("table")),
      dockKey("attach", say("Attach file"), () => this.hooks.attachFile()),
      this.mobilePenBtn,
    );

    this.sidebarBtn.addEventListener("click", () => this.hooks.toggleSidebar());
    this.quickNewBtn.addEventListener("click", () => this.hooks.newNote());
    this.formatBtn.addEventListener("click", () => this.hooks.toggleFormatBar());
    this.penBtn.addEventListener("click", () => this.hooks.toggleDrawMode());
    this.attachBtn.addEventListener("click", () => this.hooks.attachFile());

    this.topBar.addEventListener("pointerenter", () => this.wake());
    this.topBar.addEventListener("focusin", () => this.wake());

    this.buildFormatBar(onBlock, onInline);
  }

  private buildFormatBar(
    onBlock: (action: InsertAction) => void,
    onInline: (fmt: InlineFormat) => void,
  ): void {
    this.formatBar.setAttribute("role", "toolbar");
    this.formatBar.setAttribute("aria-label", say("Formatting"));
    this.formatBar.hidden = true;

    const addTextKey = (id: string, text: string, title: string, run: () => void, cls = "") => {
      const btn = button(`fmt-btn ${cls}`.trim(), text);
      label(btn, title);
      btn.addEventListener("mousedown", (e) => e.preventDefault());
      btn.addEventListener("click", run);
      this.formatKeys.set(id, btn);
      this.formatBar.append(btn);
    };

    const addIconKey = (id: string, glyph: IconName, title: string, run: () => void) => {
      const btn = iconButton("fmt-btn", glyph, title);
      btn.addEventListener("mousedown", (e) => e.preventDefault());
      btn.addEventListener("click", run);
      this.formatKeys.set(id, btn);
      this.formatBar.append(btn);
    };

    const sep = () => this.formatBar.append(make("span", "fmt-sep"));

    addTextKey("h1", "H1", say("Heading 1"), () => onBlock("h1"));
    addTextKey("h2", "H2", say("Heading 2"), () => onBlock("h2"));
    addTextKey("h3", "H3", say("Heading 3"), () => onBlock("h3"));
    sep();
    addTextKey("bold", "B", say("Bold"), () => onInline("bold"), "fmt-bold");
    addTextKey("italic", "I", say("Italic"), () => onInline("italic"), "fmt-italic");
    addTextKey("strike", "S", say("Strikethrough"), () => onInline("strike"), "fmt-strike");
    addIconKey("inlineCode", "code", say("Inline code"), () => onInline("code"));
    sep();
    addIconKey("ul", "bullet", say("Bullet list"), () => onBlock("ul"));
    addIconKey("ol", "numbered", say("Numbered list"), () => onBlock("ol"));
    addIconKey("open", "checklist", say("Checklist"), () => onBlock("open"));
    sep();
    addIconKey("quote", "quote", say("Quote"), () => onBlock("quote"));
    addIconKey("table", "table", say("Table"), () => onBlock("table"));
    addIconKey("code", "codeBlock", say("Code block"), () => onBlock("code"));
    addIconKey("hr", "divider", say("Divider"), () => onBlock("hr"));
    sep();
    addIconKey("ink", "pen", say("Sketch"), () => onBlock("ink"));
    addIconKey("file", "attach", say("Attach file"), () => onBlock("file"));
  }

  setSidebarCollapsed(collapsed: boolean): void {
    this.sidebarBtn.setAttribute("aria-expanded", String(!collapsed));
    this.quickNewBtn.hidden = !collapsed;
  }

  inlineHeading(heading: HTMLElement): void {
    this.stampBtn.before(heading);
  }

  inlineToggle(toggle: HTMLButtonElement): void {
    if (toggle.nextElementSibling !== this.formatBtn) this.formatBtn.before(toggle);
  }

  useFingerTool(): void {
    for (const key of [this.penBtn, this.mobilePenBtn]) {
      key.replaceChildren(icon("finger"));
      label(key, say("Draw with finger"));
    }
  }

  useKeyboard(enabled: boolean): void {
    for (const key of [this.formatBtn, this.mobileFmtBtn]) {
      key.replaceChildren(icon(enabled ? "keyboard" : "format"));
      label(key, enabled ? say("Keyboard") : say("Format"));
      key.setAttribute("aria-pressed", String(this.formatOpen));
    }
  }

  setFormatOpen(open: boolean): void {
    this.formatOpen = open;
    this.formatBar.hidden = !open;
    this.formatBtn.setAttribute("aria-pressed", String(open));
    this.mobileFmtBtn.setAttribute("aria-pressed", String(open));
    if (open) this.wake();
  }

  setDrawMode(on: boolean): void {
    this.drawingOn = on;
    this.penBtn.setAttribute("aria-pressed", String(on));
    this.mobilePenBtn.setAttribute("aria-pressed", String(on));
    if (on) this.wake();
  }

  setBackTitle(title: string): void {
    this.backLabel.textContent = title;
  }

  setActiveKind(kind: LineKind | undefined): void {
    const active = kind === "done" ? "open" : kind;
    for (const [id, btn] of this.formatKeys) {
      btn.setAttribute("aria-pressed", String(id === active));
    }
  }

  updateMeta(meta: NoteMetaInfo): void {
    this.meta = meta;
    this.stampBtn.textContent = meta.stamp;
    this.stampBtn.hidden = !meta.stamp;
    if (this.infoPopover.matches(":popover-open")) this.renderInfoPopover();
    if (this.morePopover.matches(":popover-open")) this.renderMorePopover();
  }

  noteTyping(): void {
    if (this.formatOpen || this.drawingOn) return;
    clearTimeout(this.writingTimer);
    this.topBar.dataset.writing = "true";
    this.writingTimer = setTimeout(() => this.wake(), 4500);
  }

  wake(): void {
    clearTimeout(this.writingTimer);
    delete this.topBar.dataset.writing;
  }

  private renderInfoPopover(): void {
    const rows: HTMLElement[] = [];
    const addRow = (k: string, v: string) => {
      const r = make("div", "info-row");
      r.append(make("span", "info-key", k), make("span", "info-val", v));
      rows.push(r);
    };
    if (this.meta.updated) addRow(say("Updated"), this.meta.updated);
    if (this.meta.created) addRow(say("Created"), this.meta.created);
    addRow(say("Words"), String(this.meta.words));
    addRow(say("Characters"), String(this.meta.chars));
    this.infoPopover.replaceChildren(...rows);
  }

  private renderMorePopover(): void {
    const item = (glyph: IconName, text: string, run: () => void, cls = "") => {
      const btn = button(`share-action ${cls}`.trim());
      btn.setAttribute("role", "menuitem");
      btn.append(icon(glyph), make("span", "", text));
      btn.addEventListener("click", () => {
        this.morePopover.hidePopover();
        run();
      });
      return btn;
    };

    const items: HTMLElement[] = [];
    const bottom = this.hooks.toolsAtBottom();
    if (bottom !== undefined) {
      items.push(
        item(
          bottom ? "toolsTop" : "toolsBottom",
          bottom ? say("Move tools to top") : say("Move tools to bottom"),
          this.hooks.moveTools,
        ),
      );
    }
    if (!this.meta.isDay) {
      items.push(
        item("pin", this.meta.pinned ? say("Unpin note") : say("Pin note"), () =>
          this.hooks.togglePin(),
        ),
        item(
          "prompts",
          this.meta.isPrompt ? say("Switch to normal note") : say("Use as prompts page"),
          () => this.hooks.togglePromptMode(),
        ),
      );
    }
    items.push(
      item("file", say("Import Markdown (.md)"), () => this.hooks.importMarkdown()),
      this.hooks.inkOnly()
        ? item("save", say("Save ink as PNG"), this.hooks.saveInk)
        : item("save", say("Export Markdown (.md)"), this.hooks.exportMarkdown),
    );
    if (!this.meta.isDay) {
      items.push(
        make("hr", "rule"),
        item("trash", say("Remove note"), () => this.hooks.deleteNote(), "danger"),
      );
    }
    this.morePopover.replaceChildren(...items);
  }
}

export class SelectionBubble {
  readonly root = make("div", "bubble");

  constructor(onInline: (fmt: InlineFormat) => void, onCopy: () => void, onSend: () => void) {
    this.root.hidden = true;
    this.root.setAttribute("role", "toolbar");
    this.root.setAttribute("aria-label", say("Formatting"));

    const addText = (text: string, title: string, run: () => void, cls = "") => {
      const btn = button(`bubble-btn ${cls}`.trim(), text);
      label(btn, title);
      btn.addEventListener("mousedown", (e) => e.preventDefault());
      btn.addEventListener("click", run);
      this.root.append(btn);
    };

    const addIcon = (glyph: IconName, title: string, run: () => void) => {
      const btn = iconButton("bubble-btn", glyph, title);
      btn.addEventListener("mousedown", (e) => e.preventDefault());
      btn.addEventListener("click", run);
      this.root.append(btn);
    };

    addText("B", say("Bold"), () => onInline("bold"), "fmt-bold");
    addText("I", say("Italic"), () => onInline("italic"), "fmt-italic");
    addText("S", say("Strikethrough"), () => onInline("strike"), "fmt-strike");
    addIcon("code", say("Inline code"), () => onInline("code"));
    this.root.append(make("span", "bubble-sep"));
    addIcon("copy", say("Copy"), onCopy);
    addIcon("send", say("Send to agent"), onSend);
  }

  position(rect: DOMRect | undefined, container: HTMLElement): void {
    if (!rect || (rect.width === 0 && rect.height === 0)) {
      this.root.hidden = true;
      return;
    }
    const hostRect = container.getBoundingClientRect();
    this.root.hidden = false;
    const width = this.root.offsetWidth;
    const left = Math.max(
      12,
      Math.min(hostRect.width - width - 12, rect.left - hostRect.left + rect.width / 2 - width / 2),
    );
    const top = Math.max(8, rect.top - hostRect.top - this.root.offsetHeight - 6);
    this.root.style.left = `${left}px`;
    this.root.style.top = `${top}px`;
  }

  hide(): void {
    this.root.hidden = true;
  }
}

interface SlashItem {
  readonly id: InsertAction;
  readonly icon: IconName;
  readonly title: () => string;
  readonly keywords: string;
}

const SLASH_ITEMS: readonly SlashItem[] = [
  { id: "h1", icon: "format", title: () => say("Heading 1"), keywords: "h1 heading title" },
  { id: "h2", icon: "format", title: () => say("Heading 2"), keywords: "h2 heading subtitle" },
  { id: "h3", icon: "format", title: () => say("Heading 3"), keywords: "h3 heading section" },
  { id: "ul", icon: "bullet", title: () => say("Bullet list"), keywords: "bullet list ul" },
  { id: "ol", icon: "numbered", title: () => say("Numbered list"), keywords: "numbered list ol" },
  { id: "open", icon: "checklist", title: () => say("Checklist"), keywords: "todo task check" },
  { id: "table", icon: "table", title: () => say("Table"), keywords: "table grid columns" },
  { id: "quote", icon: "quote", title: () => say("Quote"), keywords: "quote callout" },
  { id: "code", icon: "codeBlock", title: () => say("Code block"), keywords: "code snippet block" },
  { id: "hr", icon: "divider", title: () => say("Divider"), keywords: "divider rule line hr" },
  { id: "ink", icon: "pen", title: () => say("Sketch"), keywords: "draw sketch pen ink" },
  { id: "file", icon: "attach", title: () => say("Attach file"), keywords: "file image attach" },
  {
    id: "timestamp",
    icon: "clock",
    title: () => say("Date & time"),
    keywords: "date time now stamp",
  },
];

export class SlashMenu {
  readonly root = make("div", "slash-menu");
  private items: SlashItem[] = [];
  private index = 0;
  private readonly onPick: (action: InsertAction) => void;

  constructor(onPick: (action: InsertAction) => void) {
    this.onPick = onPick;
    this.root.hidden = true;
    this.root.setAttribute("role", "listbox");
    this.root.setAttribute("aria-label", say("Insert"));
  }

  show(query: string, anchor: DOMRect, container: HTMLElement): void {
    const q = query.trim().toLowerCase();
    this.items = SLASH_ITEMS.filter((item) => {
      if (!q) return true;
      return item.title().toLowerCase().includes(q) || item.keywords.includes(q);
    });
    if (!this.items.length) {
      this.hide();
      return;
    }
    this.index = Math.min(this.index, this.items.length - 1);
    this.render();
    this.root.hidden = false;
    const hostRect = container.getBoundingClientRect();
    const left = Math.max(12, Math.min(hostRect.width - 230, anchor.left - hostRect.left));
    const below = anchor.bottom - hostRect.top + 6;
    const menuHeight = this.root.offsetHeight || 220;
    const top =
      below + menuHeight > hostRect.height - 12
        ? Math.max(8, anchor.top - hostRect.top - menuHeight - 6)
        : below;
    this.root.style.left = `${left}px`;
    this.root.style.top = `${top}px`;
  }

  hide(): void {
    this.root.hidden = true;
    this.index = 0;
  }

  handleKey(event: KeyboardEvent): boolean {
    if (this.root.hidden || !this.items.length) return false;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      this.index = (this.index + 1) % this.items.length;
      this.render();
      return true;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      this.index = (this.index - 1 + this.items.length) % this.items.length;
      this.render();
      return true;
    }
    if (event.key === "Enter" || event.key === "Tab") {
      event.preventDefault();
      const chosen = this.items[this.index];
      this.hide();
      if (chosen) this.onPick(chosen.id);
      return true;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      this.hide();
      return true;
    }
    return false;
  }

  private render(): void {
    this.root.replaceChildren(
      ...this.items.map((item, at) => {
        const row = button("slash-row");
        row.setAttribute("role", "option");
        row.setAttribute("aria-selected", String(at === this.index));
        row.classList.toggle("active", at === this.index);
        row.append(icon(item.icon), make("span", "", item.title()));
        row.addEventListener("mousedown", (e) => e.preventDefault());
        row.addEventListener("click", () => {
          this.hide();
          this.onPick(item.id);
        });
        return row;
      }),
    );
  }
}
