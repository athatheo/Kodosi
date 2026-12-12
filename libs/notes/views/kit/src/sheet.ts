import {
  type FileMeta,
  type Kind,
  MOST_NAME_CHARS,
  MOST_PAGES,
  type PageEntry,
  type Reach,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { language, say } from "@notes/words";
import {
  base64ToBytes,
  type PickedFile,
  prepareBrowserFile,
  preparePickedFile,
} from "./attachments";
import { Book } from "./book";
import type { TextStep } from "./changes";
import { type ContextAction, ContextMenu } from "./contextmenu";
import { dateOf, dayOf, formatFullDateTime, formatShortTime, later, mondayOf } from "./dates";
import { button, make } from "./dom";
import { Editor } from "./editor";
import { Handover, type InkHost } from "./handover";
import { Head } from "./head";
import { blocks, countWords, parse, parseImportedMarkdown, plainTextOf } from "./lines";
import { Margin } from "./margin";
import { type SharePayload, SharePopover, type ShareTarget } from "./share";
import { type RailMode, Sidebar } from "./sidebar";
import { listenForTaps } from "./taps";
import {
  EditorChrome,
  type InlineFormat,
  type InsertAction,
  SelectionBubble,
  SlashMenu,
} from "./toolbar";
import { Toolbox } from "./toolbox";
import { Week } from "./week";

export interface ImportedMarkdown {
  readonly name: string;
  readonly text: string;
}

export interface Host {
  readonly close?: (() => void) | undefined;
  copy(text: string): Promise<void>;
  readonly ink?: InkHost | undefined;
  readonly send?:
    | ((targetId: string, payload: SharePayload) => Promise<boolean> | boolean | void)
    | undefined;
  readonly share?: ((payload: SharePayload) => void) | undefined;
  readonly pickFile?: (() => Promise<readonly PickedFile[] | undefined>) | undefined;
  readonly readClipboardImage?: (() => Promise<PickedFile | null | undefined>) | undefined;
  readonly importMarkdown?: (() => Promise<readonly ImportedMarkdown[] | undefined>) | undefined;
  readonly saveFile?: ((file: { name: string; mime: string; data: string }) => void) | undefined;
  readonly showFile?: ((path: string) => Promise<boolean> | boolean | void) | undefined;
  readonly openUrl?: ((url: string) => void) | undefined;
  readonly canAttach?: boolean | undefined;
  readonly canImport?: boolean | undefined;
  readonly canExport?: boolean | undefined;
}

const SAID_FOR = 2200;
const ACTS_FOR = 7000;
const COPIED_FOR = 1200;
const LOWERS_AFTER = 320;
const LATE_AFTER = 2500;
const SIDEBAR_REFRESH = 120;
const TURNS_FOR = 160;
const TURN: KeyframeAnimationOptions = {
  duration: TURNS_FOR,
  easing: "cubic-bezier(.23, 1, .32, 1)",
};

function narrowLayout(): boolean {
  // Leave the editor room for its header and controls at large text sizes.
  const em = Number.parseFloat(getComputedStyle(document.documentElement).fontSize);
  return window.innerWidth < Math.max(680, 37 * em);
}

function held(reach: Reach | undefined): string {
  switch (reach) {
    case "offline":
      return say("Saved on this device. Your notes sync when Kodosi has connected.");
    case "signIn":
      return say("Saved on this device. Sign in to sync your notes.");
    case "approval":
      return say("Saved on this device. Your notes sync when you approve this device.");
    case "update":
      return say("Saved on this device. Update Kodosi to sync your notes.");
    default:
      return "";
  }
}

export class Sheet {
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly margin: Margin;
  private readonly sidebar: Sidebar;
  private readonly chrome: EditorChrome;
  private readonly bubble: SelectionBubble;
  private readonly slash: SlashMenu;
  private readonly sharePopover: SharePopover;
  private readonly contextMenu = new ContextMenu(() => this.pen?.update());
  private readonly week: Week;
  private readonly toolbox: Toolbox;
  readonly pen: Handover | undefined;

  private readonly shell = make("div", "shell");
  private readonly paper = make("main", "paper");
  private readonly scroll = make("div", "scroll");
  private readonly head: Head;
  private readonly said = make("p", "said");
  private readonly dropOverlay = make("div", "drop-overlay");
  private readonly fileInput = document.createElement("input");
  private readonly mdInput = document.createElement("input");
  private readonly fine = matchMedia("(pointer: fine)");
  private readonly still = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly copied = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();

  private today = dayOf(new Date());
  private mode: RailMode = "notes";
  private activeLeaf = `day:${this.today}`;
  private lastNoteLeaf = "";
  private lastDayLeaf = `day:${this.today}`;
  private openedOnce = false;
  private shown = "";
  private turning: Animation | undefined;
  private turnedAt = -Infinity;
  private written = false;
  private wantsFocus = false;
  private late = false;
  private sidebarCollapsed = false;
  private userCollapsedSidebar = false;
  private narrow = narrowLayout();
  private formatOpen = false;
  private drawMode = false;
  private stylusSeen = false;
  private dragDepth = 0;
  private targets: readonly ShareTarget[] = [];
  private rightClickSelection = "";
  private remoteMatches: Set<string> | undefined;
  private remoteQuery = "";
  private silence: ReturnType<typeof setTimeout> | undefined;
  private lowering: ReturnType<typeof setTimeout> | undefined;
  private waiting: ReturnType<typeof setTimeout> | undefined;
  private midnight: ReturnType<typeof setTimeout> | undefined;
  private sidebarRefresh: ReturnType<typeof setTimeout> | undefined;

  private readonly host: Host;

  constructor(host: Host, post: (message: ToNotes) => void) {
    this.host = host;
    this.sidebarCollapsed = this.narrow;

    this.book = new Book(post, {
      listed: () => this.listed(),
      changed: (leaf) => this.changed(leaf),
      arrived: (monday) => {
        if (this.isDayLeaf() && mondayOf(this.activeDay()) === monday) this.showLeaf();
        this.drawSidebar();
      },
      full: () => this.tell(say("This page is full.")),
      missingFiles: () => this.tell(say("That attachment is no longer available to restore.")),
      unsaved: (leaf) => {
        if (leaf === this.activeLeaf) this.rest();
      },
      room: () => this.rest(),
      held: () => this.rest(),
      fileLoaded: (id) => this.editor.refreshFile(id),
      searched: (query, leaves) => {
        if (query !== this.remoteQuery) return;
        this.remoteMatches = new Set(leaves);
        this.drawSidebar();
      },
    });

    this.editor = new Editor({
      changed: (step) => this.wrote(step),
      copied: (line) => void this.copy(this.thing(line)),
      getFile: (id) => this.book.file(id),
      saveFile: (id, meta) => this.saveAttachment(id, meta),
      showFile: this.host.showFile ? (path) => void this.showAttachment(path) : undefined,
      attachFiles: (files) => void this.book.transfer(this.attachBrowserFiles(files)),
      pasteClipboardImage: this.host.readClipboardImage
        ? () => void this.book.transfer(this.pasteHostClipboardImage())
        : undefined,
      linkClicked: (url) => {
        if (this.host.openUrl) this.host.openUrl(url);
        else void this.copy(url);
      },
      selectionChanged: () => this.updateSelectionUI(),
      typed: () => this.chrome.noteTyping(),
      slashChanged: (query, anchor) => {
        if (query === undefined || !anchor) this.slash.hide();
        else this.slash.show(query, anchor, this.paper);
      },
    });

    this.margin = new Margin(this.editor, {
      toggled: (line) => this.editor.toggle(line),
      copied: (text, key) => void this.copy(text, key),
    });

    const canAttach = host.canAttach !== false;
    const canImport = host.canImport !== false;
    const canExport = host.canExport !== false;

    this.sidebar = new Sidebar({
      canImport,
      modeChanged: (mode) => this.switchMode(mode),
      picked: (leaf) => this.selectLeaf(leaf, this.fine.matches),
      created: (category) => this.createNote("notes", category),
      pinned: (id) => this.togglePin(id),
      removed: (id) => void this.removePage(id),
      addCategory: (name) => this.addCategory(name),
      removeCategory: (name) => this.removeCategory(name),
      importMarkdown: () => void this.book.transfer(this.triggerImportMarkdown()),
      droppedMarkdown: (files) => void this.book.transfer(this.importMarkdownFiles(files)),
      contextMenu: (leaf, x, y, source) => this.openSidebarContextMenu(leaf, x, y, source),
      searched: (query) => {
        this.remoteQuery = query;
        this.book.search(query);
      },
      queryChanged: (query) => {
        this.remoteQuery = query;
        this.remoteMatches = undefined;
        this.editor.setSearchQuery(query);
      },
    });

    this.chrome = new EditorChrome(
      {
        canAttach,
        canImport,
        canExport,
        toggleSidebar: () => this.setSidebarCollapsed(!this.sidebarCollapsed),
        newNote: () => this.createNote("notes", this.sidebar.activeCategory),
        toggleFormatBar: () => this.setFormatOpen(!this.formatOpen),
        toggleDrawMode: () => this.setDrawMode(!this.drawMode),
        attachFile: () => void this.book.transfer(this.triggerFilePick()),
        togglePin: () => {
          const page = this.activePage();
          if (page) this.togglePin(page.id);
        },
        togglePromptMode: () => this.togglePromptMode(),
        importMarkdown: () => void this.book.transfer(this.triggerImportMarkdown()),
        exportMarkdown: () => this.exportPayload(this.buildPayload("note")),
        deleteNote: () => {
          const page = this.activePage();
          if (page) void this.removePage(page.id);
        },
      },
      (action) => this.runBlockAction(action, false),
      (fmt) => this.runInlineFormat(fmt),
    );

    this.bubble = new SelectionBubble(
      (fmt) => {
        this.runInlineFormat(fmt);
        this.bubble.hide();
      },
      () => {
        const text = this.editor.selectedText();
        this.bubble.hide();
        if (text) void this.copy(text);
      },
      () => {
        this.bubble.hide();
        this.sharePopover.openForSelection();
      },
    );

    this.slash = new SlashMenu((action) => this.runBlockAction(action, true), canAttach);

    this.sharePopover = new SharePopover({
      getPayload: (scope) => this.buildPayload(scope),
      hasSelection: () => this.currentSelectedText().trim() !== "",
      canSend: Boolean(host.send),
      canExport,
      sendToTarget: (target, payload) => void this.sendToTarget(target, payload),
      copyMarkdown: (payload) => void this.copy(payload.text),
      copyPlain: (payload) => void this.copy(payload.plainText),
      exportMarkdown: (payload) => this.exportPayload(payload),
      ...(host.share ? { systemShare: (payload) => host.share?.(payload) } : {}),
    });

    this.week = new Week({ picked: (day) => this.selectLeaf(`day:${day}`, this.fine.matches) });

    this.toolbox = new Toolbox({
      changed: () => {
        this.editor.mode = this.toolbox.doing;
        this.editor.shapeKind = this.toolbox.shape;
        this.editor.nib = this.toolbox.pen;
        this.pen?.update();
      },
      painted: (color) => this.editor.paint(color),
      paperChanged: (paper) => this.editor.setPaper(paper),
      undo: () => this.editor.undo(),
      redo: () => this.editor.redo(),
    });

    this.head = new Head({
      renamed: (name) => this.rename(name),
      named: () => this.editor.focusStart(),
      setCategory: (category) => this.setActiveCategory(category),
      addCategory: (name) => this.addCategory(name),
    });

    this.build();
    this.pen = host.ink
      ? new Handover(host.ink, {
          editor: this.editor,
          scroll: this.scroll,
          said: this.said,
          popovers: [
            this.toolbox.choices,
            this.toolbox.shapePopover,
            this.toolbox.paperPopover,
            this.sidebar.filterPopover,
            this.sidebar.categoryPopover,
            this.sharePopover.root,
            this.chrome.morePopover,
            this.chrome.infoPopover,
            this.head.categoryPopover,
          ],
        })
      : undefined;
    if (this.pen) {
      this.stylusSeen = true;
      this.toolbox.show();
    }
    this.syncLayout();
    this.draw();
  }

  setTargets(targets: readonly ShareTarget[]): void {
    this.targets = targets;
    this.sharePopover.setTargets(targets);
  }

  take(message: ToView): void {
    this.book.take(message);
  }

  afterSaves(done: () => void): void {
    this.book.afterSaves(done);
  }

  show(): void {
    clearTimeout(this.lowering);
    const today = dayOf(new Date());
    if (today !== this.today) {
      if (this.activeLeaf === `day:${this.today}`) this.activeLeaf = `day:${today}`;
      this.today = today;
    }
    this.book.open(this.today);
    this.pen?.resume();
    this.shell.inert = false;
    document.documentElement.dataset.shown = "";
    this.wantsFocus = this.fine.matches;
    this.late = false;
    this.rest();
    this.draw();
    clearTimeout(this.waiting);
    this.waiting = setTimeout(() => {
      this.late = !this.book.ready;
      this.rest();
    }, LATE_AFTER);
    this.awaitMidnight();
  }

  reopen(): void {
    if (document.documentElement.dataset.shown !== undefined) this.book.reopen(this.today);
  }

  hide(): void {
    clearTimeout(this.waiting);
    clearTimeout(this.midnight);
    clearTimeout(this.sidebarRefresh);
    this.sidebarRefresh = undefined;
    if (this.sweep(this.activeLeaf)) this.activeLeaf = `day:${this.today}`;
    this.contextMenu.hide();
    this.book.close();
    this.shell.inert = true;
    delete document.documentElement.dataset.shown;
    this.pen?.update();
  }

  private build(): void {
    const column = make("div", "column");
    const sheetInner = make("div", "sheet-inner");
    this.said.setAttribute("role", "status");
    this.week.root.setAttribute("aria-label", say("Days"));
    column.append(this.editor.root, this.editor.rest, this.margin.root);
    sheetInner.append(this.head.root, column);
    this.scroll.append(sheetInner);
    this.editor.scroller = this.scroll;

    this.dropOverlay.hidden = true;
    this.dropOverlay.append(make("span", "drop-label", say("Drop files or images to attach")));

    this.fileInput.type = "file";
    this.fileInput.multiple = true;
    this.fileInput.hidden = true;
    this.fileInput.addEventListener("change", () => {
      const files = this.fileInput.files ? [...this.fileInput.files] : [];
      this.fileInput.value = "";
      if (files.length) void this.book.transfer(this.attachBrowserFiles(files));
    });

    this.mdInput.type = "file";
    this.mdInput.accept = ".md,.markdown,.txt,text/markdown,text/plain";
    this.mdInput.multiple = true;
    this.mdInput.hidden = true;
    this.mdInput.addEventListener("change", () => {
      const files = this.mdInput.files ? [...this.mdInput.files] : [];
      this.mdInput.value = "";
      if (files.length) void this.book.transfer(this.importMarkdownFiles(files));
    });

    this.paper.append(
      this.chrome.topBar,
      this.chrome.formatBar,
      this.toolbox.root,
      this.scroll,
      this.week.root,
      this.chrome.mobileDock,
      this.bubble.root,
      this.slash.root,
      this.dropOverlay,
      this.said,
    );

    this.shell.append(this.sidebar.root, this.paper);
    this.shell.inert = true;

    document.body.append(
      this.shell,
      this.fileInput,
      this.mdInput,
      this.sidebar.filterPopover,
      this.sidebar.categoryPopover,
      this.sharePopover.root,
      this.chrome.morePopover,
      this.chrome.infoPopover,
      this.head.categoryPopover,
      this.toolbox.choices,
      this.toolbox.shapePopover,
      this.toolbox.paperPopover,
      this.contextMenu.root,
    );

    this.scroll.addEventListener("scroll", () => this.contextMenu.hide(), { passive: true });
    this.scroll.addEventListener(
      "pointerdown",
      (event) => {
        if (event.button === 2) {
          this.rightClickSelection = this.currentSelectedText();
        }
      },
      true,
    );
    this.scroll.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      this.openEditorContextMenu(event.clientX, event.clientY);
    });
    document.addEventListener("paste", (event) => this.onDocumentPaste(event));
    document.addEventListener("visibilitychange", () => this.turnDay());
    addEventListener("focus", () => this.turnDay());
    addEventListener("resize", () => this.onResize());

    this.paper.addEventListener("dragenter", (event) => {
      if (this.host.canAttach === false || !event.dataTransfer?.types.includes("Files")) return;
      event.preventDefault();
      this.dragDepth += 1;
      this.dropOverlay.hidden = false;
    });
    this.paper.addEventListener("dragover", (event) => {
      if (this.host.canAttach === false || !event.dataTransfer?.types.includes("Files")) return;
      event.preventDefault();
    });
    this.paper.addEventListener("dragleave", () => {
      this.dragDepth = Math.max(0, this.dragDepth - 1);
      if (this.dragDepth === 0) this.dropOverlay.hidden = true;
    });
    this.paper.addEventListener("drop", (event) => {
      this.dragDepth = 0;
      this.dropOverlay.hidden = true;
      if (this.host.canAttach === false) return;
      const files = event.dataTransfer?.files ? [...event.dataTransfer.files] : [];
      if (!files.length) return;
      event.preventDefault();
      void this.book.transfer(this.attachBrowserFiles(files));
    });

    document.addEventListener("keydown", (event) => this.onGlobalKey(event));

    for (const sign of ["pointerover", "pointerdown"] as const) {
      document.addEventListener(
        sign,
        (event) => {
          const root = document.documentElement;
          if (event.pointerType === "pen") {
            root.dataset.pen = "";
            this.stylusSeen = true;
            this.toolbox.show();
          } else if (event.pointerType === "touch" && !this.drawMode) {
            delete root.dataset.pen;
          }
        },
        true,
      );
    }

    listenForTaps((fingers) => {
      if (this.toolbox.root.hidden || !this.editor.writable) return;
      if (fingers === 2) this.editor.undo();
      else if (fingers === 3) this.editor.redo();
    });

    new ResizeObserver(() => this.dress()).observe(this.editor.root);
    new ResizeObserver(() => this.editor.reveal()).observe(this.scroll);
  }

  private onGlobalKey(event: KeyboardEvent): void {
    if (event.isComposing || event.keyCode === 229) return;
    if (this.slash.handleKey(event)) return;

    const command = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();

    if (command && !event.altKey) {
      if (key === "n" && !event.shiftKey) {
        event.preventDefault();
        this.createNote("notes", this.sidebar.activeCategory);
        return;
      }
      if (key === "f" && !event.shiftKey) {
        event.preventDefault();
        if (this.mode !== "notes") this.switchMode("notes");
        if (this.sidebarCollapsed) this.setSidebarCollapsed(false);
        this.sidebar.focusSearch();
        return;
      }
      if (key === "f" && event.shiftKey) {
        event.preventDefault();
        this.setFormatOpen(!this.formatOpen);
        return;
      }
      if (event.key === "\\") {
        event.preventDefault();
        this.setSidebarCollapsed(!this.sidebarCollapsed);
        return;
      }
      if (key === "d" && event.shiftKey) {
        event.preventDefault();
        this.mode = "calendar";
        this.selectLeaf(`day:${this.today}`, true);
        return;
      }
    }

    if (event.key !== "Escape") return;
    const popovers = [
      this.sidebar.filterPopover,
      this.sidebar.categoryPopover,
      this.sharePopover.root,
      this.chrome.morePopover,
      this.chrome.infoPopover,
      this.head.categoryPopover,
      this.toolbox.choices,
      this.toolbox.shapePopover,
      this.toolbox.paperPopover,
    ];
    if (popovers.some((open) => open.matches(":popover-open"))) return;
    if (this.editor.unchoose()) {
      event.preventDefault();
    } else if (this.drawMode) {
      event.preventDefault();
      this.setDrawMode(false);
    } else if (this.formatOpen) {
      event.preventDefault();
      this.setFormatOpen(false);
    } else if (this.narrow && !this.sidebarCollapsed) {
      event.preventDefault();
      this.setSidebarCollapsed(true);
    } else if (this.host.close) {
      event.preventDefault();
      this.host.close();
    }
  }

  onResize(): void {
    const narrow = narrowLayout();
    if (narrow !== this.narrow) {
      if (!narrow) this.mode = this.isDayLeaf() ? "calendar" : "notes";
      this.narrow = narrow;
      this.sidebarCollapsed = narrow ? true : this.userCollapsedSidebar;
      this.shell.dataset.resizing = "true";
      requestAnimationFrame(() => {
        delete this.shell.dataset.resizing;
      });
    }
    this.syncLayout();
    this.pen?.update();
  }

  private syncLayout(): void {
    const narrow = this.narrow;
    this.shell.dataset.narrow = String(narrow);
    this.shell.dataset.sidebar = this.sidebarCollapsed ? "closed" : "open";
    this.sidebar.root.inert = this.sidebarCollapsed;
    this.paper.inert = narrow && !this.sidebarCollapsed;
    this.chrome.setSidebarCollapsed(this.sidebarCollapsed);
    this.chrome.setBackTitle(this.mode === "calendar" ? say("Calendar") : say("Notes"));
  }

  private setSidebarCollapsed(collapsed: boolean): void {
    this.sidebarCollapsed = collapsed;
    if (!this.narrow) this.userCollapsedSidebar = collapsed;
    this.syncLayout();
    this.pen?.update();
  }

  private setFormatOpen(open: boolean): void {
    this.formatOpen = open;
    this.chrome.setFormatOpen(open);
    if (open) this.chrome.setActiveKind(this.editor.activeKind());
  }

  private setDrawMode(on: boolean): void {
    this.drawMode = on;
    this.editor.drawWithPointer = on;
    this.chrome.setDrawMode(on);
    document.documentElement.toggleAttribute("data-draw", on);
    if (on) {
      this.toolbox.show();
      const hasInk = this.editor.lines.some((l) => l.kind === "ink");
      if (!hasInk) this.editor.insertSketch();
    } else if (!this.stylusSeen) {
      this.toolbox.hide();
    }
    this.pen?.update();
  }

  private isDayLeaf(): boolean {
    return this.activeLeaf.startsWith("day:");
  }

  private activeDay(): string {
    return this.isDayLeaf() ? this.activeLeaf.slice(4) : this.today;
  }

  private activePage(): PageEntry | undefined {
    if (this.isDayLeaf()) return undefined;
    const id = this.activeLeaf.slice(5);
    return this.book.pages.find((p) => p.id === id);
  }

  private kind(): Kind | "days" {
    return this.isDayLeaf() ? "days" : (this.activePage()?.kind ?? "notes");
  }

  private draw(): void {
    this.drawSidebar();
    this.drawHead();
    this.showLeaf();
  }

  private scheduleSidebar(): void {
    if (this.sidebarRefresh !== undefined) return;
    this.sidebarRefresh = setTimeout(() => {
      this.sidebarRefresh = undefined;
      this.drawSidebar();
    }, SIDEBAR_REFRESH);
  }

  private drawSidebar(): void {
    clearTimeout(this.sidebarRefresh);
    this.sidebarRefresh = undefined;
    this.sidebar.draw({
      mode: this.mode,
      today: this.today,
      activeLeaf: this.activeLeaf,
      pages: this.book.pages,
      categories: this.allCategories(),
      days: this.book.days,
      bodyOf: (leaf) => {
        const body = this.book.body(leaf);
        return {
          text: body.text,
          hasInk: Object.keys(body.ink).length > 0,
          hasFiles: Object.keys(body.files).length > 0,
        };
      },
      remoteMatches: this.remoteMatches,
    });
  }

  private allCategories(): string[] {
    const set = new Set<string>(this.book.categories);
    for (const p of this.book.pages) {
      if (p.category) set.add(p.category);
    }
    return [...set];
  }

  private switchMode(next: RailMode): void {
    if (next === this.mode) return;
    this.mode = next;
    if (this.narrow) {
      this.drawSidebar();
      return;
    }
    if (next === "calendar") {
      if (!this.isDayLeaf()) {
        const target = this.lastDayLeaf || `day:${this.today}`;
        this.selectLeaf(target, false);
        return;
      }
    } else if (this.isDayLeaf()) {
      const remembered =
        this.lastNoteLeaf && this.book.pages.some((p) => `page:${p.id}` === this.lastNoteLeaf)
          ? this.lastNoteLeaf
          : undefined;
      const first = this.book.pages[0] ? `page:${this.book.pages[0].id}` : undefined;
      const target = remembered ?? first;
      if (target) {
        this.selectLeaf(target, false);
        return;
      }
      this.createNote("notes", this.sidebar.activeCategory);
      return;
    }
    this.drawSidebar();
  }

  private listed(): void {
    this.late = false;
    this.rest();
    if (!this.openedOnce) {
      this.openedOnce = true;
      const first = this.book.pages[0];
      if (first) {
        this.activeLeaf = `page:${first.id}`;
        this.lastNoteLeaf = this.activeLeaf;
        this.mode = "notes";
      } else {
        this.activeLeaf = `day:${this.today}`;
        this.mode = "calendar";
      }
    } else if (!this.isDayLeaf() && !this.activePage()) {
      const first = this.book.pages[0];
      if (first) {
        this.activeLeaf = `page:${first.id}`;
        this.mode = "notes";
      } else {
        this.activeLeaf = `day:${this.today}`;
        this.mode = "calendar";
      }
    } else if (this.isDayLeaf() && !(this.narrow && !this.sidebarCollapsed)) {
      this.mode = "calendar";
    }
    if (this.isDayLeaf()) this.book.week(mondayOf(this.activeDay()));
    this.draw();
  }

  private changed(leaf: string): void {
    if (leaf === this.activeLeaf) this.showLeaf();
    else if (leaf.startsWith("day:")) this.drawWeek();
    this.drawSidebar();
  }

  private showLeaf(): void {
    const leaf = this.activeLeaf;
    const body = this.book.body(leaf);
    const kind = this.kind();
    const here = this.book.has(leaf);
    const { root } = this.editor;
    const hints = {
      days:
        this.activeDay() === this.today
          ? say("What is today for? Type / for formatting…")
          : say("What is this day for?"),
      copy: say("New prompt"),
      notes: say("Start writing, or type / for blocks…"),
    };
    root.dataset.kind = kind;
    root.style.setProperty("--hint", JSON.stringify(hints[kind]));
    this.editor.label = this.isDayLeaf() ? say("Days") : this.activePage()?.name || say("New note");
    this.editor.writable = here;
    this.editor.tasks = kind !== "copy";
    this.editor.show(
      { lines: parse(body.text, this.editor.tasks), inks: body.ink, files: body.files },
      leaf === this.shown,
    );
    if (leaf !== this.shown) {
      this.scroll.scrollTop = 0;
      this.bubble.hide();
      this.slash.hide();
      this.chrome.wake();
      const now = performance.now();
      const quick = now - this.turnedAt < TURNS_FOR;
      this.turnedAt = now;
      this.turning?.cancel();
      this.turning = undefined;
      if (
        this.shown &&
        !quick &&
        !this.still.matches &&
        document.documentElement.dataset.motion !== "reduce" &&
        document.documentElement.dataset.paper !== "on"
      ) {
        this.turning = this.scroll.animate(
          [
            { opacity: 0, translate: "0 4px" },
            { opacity: 1, translate: "0 0" },
          ],
          TURN,
        );
      }
    }
    this.shown = leaf;
    this.written = body.text.trim() !== "";
    this.toolbox.setPaper(this.editor.activePaper());
    this.chrome.setBackTitle(this.mode === "calendar" ? say("Calendar") : say("Notes"));
    this.updateMeta();
    this.dress();
    this.drawWeek();
    this.settled();
    this.rest();
    if (here && this.wantsFocus) this.focus();
  }

  private updateMeta(): void {
    const counts = countWords(this.editor.lines);
    const page = this.activePage();
    if (page) {
      const updatedTs = page.updatedAt || page.createdAt;
      const stamp = updatedTs ? formatShortTime(updatedTs, this.today) : say("Just now");
      this.chrome.updateMeta({
        isDay: false,
        isPrompt: page.kind === "copy",
        pinned: page.pinned,
        stamp,
        created: page.createdAt ? formatFullDateTime(page.createdAt) : "",
        updated: updatedTs ? formatFullDateTime(updatedTs) : "",
        words: counts.words,
        chars: counts.chars,
      });
    } else {
      const day = this.activeDay();
      this.chrome.updateMeta({
        isDay: true,
        isPrompt: false,
        pinned: false,
        stamp: day === this.today ? say("Today") : day,
        created: "",
        updated: "",
        words: counts.words,
        chars: counts.chars,
      });
    }
  }

  private focus(): void {
    this.wantsFocus = false;
    if (!this.head.focusEmptyName()) {
      const body = this.book.body(this.activeLeaf);
      if (!body.text.trim()) this.editor.focusStart();
    }
  }

  private wrote(step?: TextStep): void {
    const text = this.editor.markdown;
    if (!this.book.edited(this.activeLeaf, text, this.editor.inks, this.editor.files, step)) {
      this.showLeaf();
      return;
    }
    this.dress();
    this.settled();
    this.updateMeta();
    this.scheduleSidebar();
    const written = this.editor.lines.some((line) => line.text.trim() !== "");
    if (written !== this.written) {
      this.written = written;
      this.drawWeek();
    }
  }

  private settled(): void {
    this.toolbox.history(this.editor.canUndo, this.editor.canRedo);
    this.pen?.update();
  }

  private selectLeaf(leaf: string, focus: boolean): void {
    if (leaf === this.activeLeaf) {
      if (this.narrow && !this.sidebarCollapsed) this.setSidebarCollapsed(true);
      return;
    }
    const left = this.activeLeaf;
    this.book.flush(left);
    this.activeLeaf = leaf;
    if (leaf.startsWith("day:")) {
      this.mode = "calendar";
      this.lastDayLeaf = leaf;
      this.book.week(mondayOf(leaf.slice(4)));
    } else {
      this.mode = "notes";
      this.lastNoteLeaf = leaf;
    }
    this.sweep(left);
    this.wantsFocus = focus;
    if (this.narrow) this.setSidebarCollapsed(true);
    this.draw();
  }

  private createNote(kind: Kind, category = ""): void {
    const { pages } = this.book;
    if (pages.length >= MOST_PAGES) {
      this.tell(
        say(
          "Your notebook has the most pages that it can have ({most}). Remove a page to make a new one.",
          { most: MOST_PAGES },
        ),
      );
      return;
    }
    const now = Date.now();
    const id = crypto.randomUUID();
    const entry: PageEntry = {
      id,
      name: "",
      kind,
      createdAt: now,
      updatedAt: now,
      pinned: false,
      category,
    };
    this.mode = "notes";
    if (this.book.list([entry, ...pages])) {
      this.selectLeaf(`page:${id}`, true);
      requestAnimationFrame(() => this.head.focusName());
    }
  }

  private addCategory(raw: string): void {
    const clean = raw.trim().slice(0, 40);
    if (!clean) return;
    const cats = this.allCategories();
    if (cats.includes(clean)) return;
    if (this.book.list(this.book.pages, false, [...cats, clean])) {
      this.drawSidebar();
      this.drawHead();
    }
  }

  private removeCategory(name: string): void {
    const nextCats = this.allCategories().filter((c) => c !== name);
    const nextPages = this.book.pages.map((p) =>
      p.category === name ? { ...p, category: "" } : p,
    );
    if (this.book.list(nextPages, false, nextCats)) {
      this.drawSidebar();
      this.drawHead();
    }
  }

  private setActiveCategory(category: string): void {
    const page = this.activePage();
    if (!page) return;
    const nextPages = this.book.pages.map((p) => (p.id === page.id ? { ...p, category } : p));
    const nextCats =
      category && !this.allCategories().includes(category)
        ? [...this.allCategories(), category]
        : this.allCategories();
    if (this.book.list(nextPages, false, nextCats)) {
      this.drawSidebar();
      this.drawHead();
    }
  }

  private sweep(leaf: string): boolean {
    if (!leaf.startsWith("page:") || !this.book.isLoaded(leaf)) return false;
    const id = leaf.slice(5);
    const page = this.book.pages.find((other) => other.id === id);
    const body = this.book.body(leaf);
    if (
      !page ||
      page.name.trim() ||
      body.text.trim() ||
      Object.keys(body.ink).length > 0 ||
      Object.keys(body.files).length > 0
    ) {
      return false;
    }
    return this.book.list(this.book.pages.filter((other) => other.id !== id));
  }

  private togglePin(id: string): void {
    const pages = this.book.pages.map((p) => (p.id === id ? { ...p, pinned: !p.pinned } : p));
    if (!this.book.list(pages)) return;
    this.drawSidebar();
    this.updateMeta();
  }

  private togglePromptMode(): void {
    const page = this.activePage();
    if (!page) return;
    const nextKind: Kind = page.kind === "copy" ? "notes" : "copy";
    const pages = this.book.pages.map((p) => (p.id === page.id ? { ...p, kind: nextKind } : p));
    if (!this.book.list(pages)) return;
    this.draw();
  }

  private turnDay(): void {
    if (document.documentElement.dataset.shown === undefined) return;
    const today = dayOf(new Date());
    if (today !== this.today) {
      const onToday = this.activeLeaf === `day:${this.today}`;
      this.book.flush(this.activeLeaf);
      this.today = today;
      this.book.open(today);
      if (onToday) {
        this.wantsFocus = this.fine.matches && this.editor.root.contains(document.activeElement);
        this.activeLeaf = `day:${today}`;
        this.draw();
      } else {
        this.drawSidebar();
      }
    }
    this.awaitMidnight();
  }

  private awaitMidnight(): void {
    clearTimeout(this.midnight);
    const now = new Date();
    const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1);
    this.midnight = setTimeout(() => this.turnDay(), tomorrow.getTime() - now.getTime());
  }

  private drawHead(): void {
    if (this.isDayLeaf()) {
      const day = this.activeDay();
      this.head.date(day, day === this.today);
    } else {
      const page = this.activePage();
      this.head.page(page?.id ?? "", page?.name ?? "", page?.category ?? "", this.allCategories());
    }
  }

  private rename(written: string): void {
    const page = this.activePage();
    if (!page) return;
    const name = [...written].slice(0, MOST_NAME_CHARS).join("");
    const now = Date.now();
    const pages = this.book.pages.map((p) =>
      p.id === page.id ? { ...p, name, updatedAt: now, createdAt: p.createdAt || now } : p,
    );
    if (!this.book.list(pages, true)) return;
    this.editor.label = name || say("New note");
    this.drawSidebar();
  }

  private async removePage(id: string): Promise<void> {
    const page = this.book.pages.find((p) => p.id === id);
    if (!page) return;
    const leaf = `page:${page.id}`;
    const loaded = await this.book.ensureLoaded(leaf);
    const current = this.book.pages.find((p) => p.id === id);
    if (!current || this.shell.inert) return;
    if (!loaded || !this.book.isLoaded(leaf)) {
      this.tell(say("Could not load the note. Try again."));
      return;
    }
    const at = this.book.pages.indexOf(current);
    const body = this.book.body(leaf);
    const remaining = this.book.pages.filter((other) => other.id !== id);
    if (!this.book.list(remaining)) return;
    if (this.activeLeaf === leaf) {
      const next = remaining[Math.min(at, remaining.length - 1)];
      this.activeLeaf = next ? `page:${next.id}` : `day:${this.today}`;
    }
    this.draw();
    this.tell(say("Note removed"), {
      label: say("Undo"),
      run: () => {
        const restoredId = crypto.randomUUID();
        const restored: PageEntry = { ...current, id: restoredId };
        if (!this.book.list(this.book.pages.toSpliced(at, 0, restored))) return;
        this.book.edited(`page:${restoredId}`, body.text, body.ink, body.files);
        this.selectLeaf(`page:${restoredId}`, false);
      },
    });
  }

  private runBlockAction(action: InsertAction, stripSlash: boolean): void {
    if (action === "file") {
      if (stripSlash) this.editor.clearSlash();
      void this.book.transfer(this.triggerFilePick());
      return;
    }
    if (action === "ink") {
      this.setDrawMode(true);
      if (stripSlash) this.editor.applyBlock("ink", true);
      return;
    }
    this.editor.applyBlock(action, stripSlash);
    this.chrome.setActiveKind(this.editor.activeKind());
  }

  private runInlineFormat(fmt: InlineFormat): void {
    this.editor.applyInline(fmt);
  }

  private updateSelectionUI(): void {
    this.chrome.setActiveKind(this.editor.activeKind());
    const rect = this.editor.selectionRect();
    if (rect && this.editor.selectedText().trim()) {
      this.bubble.position(rect, this.paper);
    } else {
      this.bubble.hide();
    }
  }

  private async triggerImportMarkdown(): Promise<void> {
    if (this.host.canImport === false) return;
    if (this.host.importMarkdown) {
      const docs = await this.host.importMarkdown();
      if (docs?.length) await this.importMarkdownDocs(docs);
      return;
    }
    this.mdInput.click();
  }

  private async importMarkdownFiles(files: readonly File[]): Promise<void> {
    if (this.host.canImport === false) return;
    const MAX_MD_BYTES = 256 * 1024;
    let budget = 2 * 1024 * 1024;
    const docs: ImportedMarkdown[] = [];
    for (const file of files.slice(0, 20)) {
      if (file.size > MAX_MD_BYTES || file.size > budget) {
        this.tell(say("Could not import {name}", { name: file.name }));
        continue;
      }
      try {
        const text = await file.text();
        budget -= file.size;
        docs.push({ name: file.name, text });
      } catch {
        this.tell(say("Could not import {name}", { name: file.name }));
      }
    }
    if (docs.length) await this.importMarkdownDocs(docs);
  }

  private async importMarkdownDocs(docs: readonly ImportedMarkdown[]): Promise<void> {
    const category = this.sidebar.activeCategory;
    const now = Date.now();
    const added: { entry: PageEntry; body: string }[] = [];
    let failed = 0;
    for (const doc of docs) {
      if (this.book.pages.length + added.length >= MOST_PAGES) {
        this.tell(
          say(
            "Your notebook has the most pages that it can have ({most}). Remove a page to make a new one.",
            { most: MOST_PAGES },
          ),
        );
        break;
      }
      const parsed = parseImportedMarkdown(doc.name, doc.text);
      const id = crypto.randomUUID();
      if (!this.book.canFitText(`page:${id}`, parsed.body)) {
        failed += 1;
        this.tell(say("Could not import {name}", { name: doc.name }));
        continue;
      }
      added.push({
        entry: {
          id,
          name: [...parsed.title].slice(0, MOST_NAME_CHARS).join(""),
          kind: "notes",
          createdAt: now,
          updatedAt: now,
          pinned: false,
          category,
        },
        body: parsed.body,
      });
    }
    if (!added.length) return;
    const nextPages = [...added.map((a) => a.entry), ...this.book.pages];
    if (!this.book.list(nextPages)) return;
    // Publish all the bodies in the same turn as their titles. A background
    // transition while waiting for the first receipt must not leave blank pages.
    const selected = this.activeLeaf;
    const results = await Promise.all(
      added.map(({ entry, body }) => this.book.saveAndWait(`page:${entry.id}`, body, {}, {})),
    );
    const succeeded = added.filter((_, index) => results[index] === "saved");
    const rejectedIds = new Set<string>();
    for (const [index, item] of added.entries()) {
      if (results[index] === "saved") continue;
      failed += 1;
      const name = item.entry.name || say("Note");
      if (results[index] === "pending") {
        this.tell(say("Still saving {name}…", { name }));
      } else {
        rejectedIds.add(item.entry.id);
        this.tell(say("Could not import {name}", { name }));
      }
    }
    if (rejectedIds.size > 0) {
      this.book.list(this.book.pages.filter((p) => !rejectedIds.has(p.id)));
      this.drawSidebar();
    }
    const first = succeeded[0];
    if (
      first &&
      selected === this.activeLeaf &&
      !this.shell.inert &&
      this.book.pages.some((page) => page.id === first.entry.id)
    ) {
      this.selectLeaf(`page:${first.entry.id}`, false);
    }
    if (succeeded.length > 0 && failed === 0) {
      this.tell(
        succeeded.length === 1
          ? say("Imported {name}", { name: first?.entry.name || say("Note") })
          : say("Imported {count} notes", { count: succeeded.length }),
      );
    }
  }

  private async triggerFilePick(): Promise<void> {
    if (this.host.canAttach === false) return;
    const targetLeaf = this.activeLeaf;
    if (this.host.pickFile) {
      const picked = await this.host.pickFile();
      if (!picked?.length) return;
      for (const item of picked.slice(0, 20)) {
        const prepared = await preparePickedFile(item);
        await this.commitAttachment(targetLeaf, prepared);
      }
      return;
    }
    this.fileInput.click();
  }

  private async attachBrowserFiles(files: readonly File[]): Promise<void> {
    if (this.host.canAttach === false) return;
    let budget = 30 * 1024 * 1024;
    const targetLeaf = this.activeLeaf;
    for (const file of files.slice(0, 20)) {
      const isImage = file.type.startsWith("image/");
      const maxRead = isImage ? 25 * 1024 * 1024 : 22 * 1024;
      if (file.size > maxRead || file.size > budget) {
        this.tell(say("Could not attach {name}", { name: file.name }));
        continue;
      }
      budget -= file.size;
      const prepared = await prepareBrowserFile(file);
      await this.commitAttachment(targetLeaf, prepared);
    }
  }

  private async pasteHostClipboardImage(): Promise<void> {
    if (this.host.canAttach === false || !this.host.readClipboardImage) return;
    const targetLeaf = this.activeLeaf;
    const picked = await this.host.readClipboardImage();
    if (!picked) return;
    const prepared = await preparePickedFile(picked);
    await this.commitAttachment(targetLeaf, prepared);
  }

  private onDocumentPaste(event: ClipboardEvent): void {
    if (event.defaultPrevented || !this.editor.writable || this.host.canAttach === false) return;
    const target = event.target;
    if (
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      (target instanceof Element && this.editor.root.contains(target))
    ) {
      return;
    }
    const files: File[] = [];
    const seen = new Set<string>();
    const add = (file: File | null) => {
      if (!file) return;
      const key = `${file.name}:${file.size}:${file.type}`;
      if (seen.has(key)) return;
      seen.add(key);
      files.push(file);
    };
    if (event.clipboardData?.files?.length) {
      for (const f of event.clipboardData.files) add(f);
    }
    if (event.clipboardData?.items?.length) {
      for (const item of event.clipboardData.items) {
        if (item.kind === "file") add(item.getAsFile());
      }
    }
    if (files.length) {
      event.preventDefault();
      void this.book.transfer(this.attachBrowserFiles(files));
      return;
    }
    const text = event.clipboardData?.getData("text/plain") ?? "";
    if (!text && this.host.readClipboardImage) {
      event.preventDefault();
      void this.book.transfer(this.pasteHostClipboardImage());
    }
  }

  private async commitAttachment(
    targetLeaf: string,
    prepared: Awaited<ReturnType<typeof prepareBrowserFile>>,
  ): Promise<void> {
    if (!prepared.synced && !prepared.meta.localPath) {
      this.tell(say("Could not attach {name}", { name: prepared.meta.name }));
      return;
    }
    const leafAlive = () =>
      !targetLeaf.startsWith("page:") || this.book.pages.some((p) => `page:${p.id}` === targetLeaf);
    if (!leafAlive()) return;
    const existingBefore = this.book.body(targetLeaf);
    const previewNextText = existingBefore.text.trim()
      ? `${existingBefore.text}\n![](file:${prepared.id})`
      : `![](file:${prepared.id})`;
    if (!this.book.canFitText(targetLeaf, previewNextText)) {
      this.tell(say("This page is full."));
      return;
    }
    if (prepared.synced) {
      const ok = await this.book.putFile(
        prepared.id,
        prepared.meta.name,
        prepared.meta.mime,
        prepared.meta.size,
        prepared.data,
      );
      if (!ok) {
        this.tell(say("Could not attach {name}", { name: prepared.meta.name }));
        return;
      }
    }
    if (!leafAlive()) {
      if (prepared.synced) this.book.dropFile(prepared.id);
      return;
    }
    if (this.activeLeaf === targetLeaf) {
      this.editor.insertAttachment(prepared.id, prepared.meta);
      const saved = await this.book.saveAndWait(
        targetLeaf,
        this.editor.markdown,
        this.editor.inks,
        this.editor.files,
      );
      if (saved === "rejected" && prepared.synced) this.book.dropFile(prepared.id);
      return;
    }
    // User switched notes while the attachment was preparing: write safely into the original leaf.
    const existing = this.book.body(targetLeaf);
    const nextText = existing.text.trim()
      ? `${existing.text}\n![](file:${prepared.id})`
      : `![](file:${prepared.id})`;
    const saved = await this.book.saveAndWait(targetLeaf, nextText, existing.ink, {
      ...existing.files,
      [prepared.id]: prepared.meta,
    });
    if (saved === "rejected" && prepared.synced) this.book.dropFile(prepared.id);
  }

  private async showAttachment(path: string): Promise<void> {
    if ((await this.host.showFile?.(path)) === false) {
      this.tell(say("This file is not on this computer."));
    }
  }

  private saveAttachment(id: string, meta: FileMeta): void {
    if (this.host.canExport === false) return;
    const loaded = this.book.file(id);
    if (!loaded?.data) return;
    if (this.host.saveFile) {
      this.host.saveFile({ name: meta.name, mime: meta.mime, data: loaded.data });
      return;
    }
    const blob = new Blob([base64ToBytes(loaded.data) as unknown as BlobPart], { type: meta.mime });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = meta.name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  private currentSelectedText(): string {
    const editorSel = this.editor.selectedText();
    if (editorSel.trim()) return editorSel;
    const native = getSelection();
    if (
      native &&
      !native.isCollapsed &&
      native.anchorNode &&
      this.scroll.contains(native.anchorNode)
    ) {
      return native.toString();
    }
    return "";
  }

  private openEditorContextMenu(x: number, y: number): void {
    const selected = (this.currentSelectedText() || this.rightClickSelection).trim();
    this.rightClickSelection = "";
    this.bubble.hide();
    if (selected) {
      const payload: SharePayload = {
        title: this.activePage()?.name.trim() || say("Selection"),
        text: selected,
        plainText: plainTextOf(selected),
      };
      this.contextMenu.show({
        x,
        y,
        heading: say("Send selection to agent"),
        payload,
        targets: this.targets,
        canSend: Boolean(this.host.send),
        onSend: (target, sent) => void this.sendToTarget(target, sent),
        actions: [
          { icon: "copy", label: say("Copy"), run: () => void this.copy(selected) },
          { icon: "format", label: say("Bold"), run: () => this.runInlineFormat("bold") },
          { icon: "format", label: say("Italic"), run: () => this.runInlineFormat("italic") },
          { icon: "code", label: say("Inline code"), run: () => this.runInlineFormat("code") },
        ],
      });
      return;
    }

    const payload = this.buildPayload("note");
    const actions: ContextAction[] = [
      { icon: "copy", label: say("Copy as Markdown"), run: () => void this.copy(payload.text) },
      { icon: "checklist", label: say("Checklist"), run: () => this.runBlockAction("open", false) },
      { icon: "table", label: say("Table"), run: () => this.runBlockAction("table", false) },
      { icon: "terminal", label: say("Code block"), run: () => this.runBlockAction("code", false) },
      { icon: "pen", label: say("Sketch"), run: () => this.runBlockAction("ink", false) },
    ];
    if (this.host.canAttach !== false) {
      actions.push({
        icon: "paperclip",
        label: say("Attach file"),
        run: () => void this.book.transfer(this.triggerFilePick()),
      });
    }
    this.contextMenu.show({
      x,
      y,
      heading: say("Send note to agent"),
      payload,
      targets: this.targets,
      canSend: Boolean(this.host.send),
      onSend: (target, sent) => void this.sendToTarget(target, sent),
      actions,
    });
  }

  private async buildLeafPayload(leaf: string): Promise<SharePayload | undefined> {
    const loaded = await this.book.ensureLoaded(leaf);
    if (!loaded) return undefined;
    const isDay = leaf.startsWith("day:");
    const page = isDay ? undefined : this.book.pages.find((p) => p.id === leaf.slice(5));
    const title = page
      ? page.name.trim() || say("Note")
      : `${say("Daily note")} (${leaf.slice(4)})`;
    const bodyText = this.book.body(leaf).text.trim();
    const fullMarkdown = page?.name.trim() ? `# ${title}\n\n${bodyText}` : bodyText;
    return {
      title,
      text: fullMarkdown.trim(),
      plainText: plainTextOf(fullMarkdown),
    };
  }

  private openSidebarContextMenu(leaf: string, x: number, y: number, source?: HTMLElement): void {
    const isDay = leaf.startsWith("day:");
    const page = isDay ? undefined : this.book.pages.find((p) => p.id === leaf.slice(5));
    void this.book.ensureLoaded(leaf);
    const placeholder: SharePayload = {
      title: page ? page.name.trim() || say("Note") : `${say("Daily note")} (${leaf.slice(4)})`,
      text: "",
      plainText: "",
    };
    const actions: ContextAction[] = [
      {
        icon: "copy",
        label: say("Copy as Markdown"),
        run: () => {
          void (async () => {
            const loaded = await this.buildLeafPayload(leaf);
            if (!loaded?.text.trim()) {
              this.tell(say("Nothing to send"));
              return;
            }
            await this.copy(loaded.text);
          })();
        },
      },
    ];
    if (page) {
      actions.push(
        {
          icon: "pin",
          label: page.pinned ? say("Unpin note") : say("Pin note"),
          run: () => this.togglePin(page.id),
        },
        {
          icon: "trash",
          label: say("Remove note"),
          danger: true,
          run: () => void this.removePage(page.id),
        },
      );
    }
    this.contextMenu.show({
      x,
      y,
      heading: say("Send note to agent"),
      source,
      payload: placeholder,
      targets: this.targets,
      canSend: Boolean(this.host.send),
      onSend: (target, sent) => {
        void (async () => {
          const loaded = await this.buildLeafPayload(leaf);
          if (!loaded?.text.trim()) {
            this.tell(say("Nothing to send"));
            return;
          }
          await this.sendToTarget(target, { ...loaded, immediate: sent.immediate });
        })();
      },
      actions,
    });
  }

  private buildPayload(scope: "note" | "selection"): SharePayload {
    const page = this.activePage();
    const title = page
      ? page.name.trim() || say("Note")
      : `${say("Daily note")} (${this.activeDay()})`;
    const bodyText =
      scope === "selection"
        ? this.currentSelectedText().trim()
        : this.book.body(this.activeLeaf).text.trim();
    const fullMarkdown =
      scope === "selection" ? bodyText : page?.name.trim() ? `# ${title}\n\n${bodyText}` : bodyText;
    return {
      title,
      text: fullMarkdown.trim(),
      plainText: plainTextOf(fullMarkdown),
    };
  }

  private async sendToTarget(target: ShareTarget, payload: SharePayload): Promise<void> {
    if (!payload.text.trim()) {
      this.tell(say("Nothing to send"));
      return;
    }
    if (!this.host.send) {
      await this.copy(payload.text);
      return;
    }
    try {
      const ok = await this.host.send(target.id, payload);
      if (ok === false) {
        this.tell(say("Could not send to {name}", { name: target.name }));
      } else {
        this.tell(say("Sent to {name}", { name: target.name }));
      }
    } catch {
      this.tell(say("Could not send to {name}", { name: target.name }));
    }
  }

  private exportPayload(payload: SharePayload): void {
    if (this.host.canExport === false) return;
    const safeName =
      payload.title
        .replace(/[^a-zA-Z0-9._ -]+/g, "")
        .trim()
        .slice(0, 60) || "note";
    const filename = safeName.endsWith(".md") ? safeName : `${safeName}.md`;
    const bytes = new TextEncoder().encode(payload.text);
    let binary = "";
    for (const b of bytes) binary += String.fromCharCode(b);
    const base64 = btoa(binary);
    if (this.host.saveFile) {
      this.host.saveFile({ name: filename, mime: "text/markdown", data: base64 });
      return;
    }
    const blob = new Blob([payload.text], { type: "text/markdown;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    this.tell(say("Exported {name}", { name: filename }));
  }

  private drawWeek(): void {
    this.week.root.hidden = !this.isDayLeaf();
    if (!this.isDayLeaf()) return;
    this.week.draw(this.activeDay(), this.today, (day) => {
      const body = this.book.body(`day:${day}`);
      if (!body.text.trim()) return undefined;
      return (
        parse(body.text).find(
          (line) => line.kind !== "ink" && line.kind !== "file" && line.text.trim(),
        )?.text ?? ""
      );
    });
  }

  private dress(): void {
    this.margin.draw(this.kind() === "copy");
  }

  private thing(line: number): string {
    if (this.kind() !== "copy") return this.editor.wordsOf(line);
    return blocks(this.editor.lines).findLast((block) => block.name <= line)?.text ?? "";
  }

  private async copy(text: string, key?: HTMLElement): Promise<void> {
    if (!(await this.toClipboard(text, key))) return;
    const { close } = this.host;
    if (close) {
      clearTimeout(this.lowering);
      this.lowering = setTimeout(close, LOWERS_AFTER);
    }
  }

  private async toClipboard(text: string, key?: HTMLElement): Promise<boolean> {
    if (!text.trim()) return false;
    try {
      await this.host.copy(text);
    } catch {
      this.tell(say("Could not copy"));
      return false;
    }
    this.tell(say("Copied"));
    if (key) {
      key.dataset.copied = "";
      clearTimeout(this.copied.get(key));
      this.copied.set(
        key,
        setTimeout(() => delete key.dataset.copied, COPIED_FOR),
      );
    }
    return true;
  }

  private tell(words: string, action?: { label: string; run(): void }): void {
    clearTimeout(this.silence);
    delete this.said.dataset.quiet;
    this.said.replaceChildren(words);
    if (action) {
      const key = button("act", action.label);
      key.addEventListener("click", () => {
        this.quiet();
        action.run();
      });
      this.said.append(key);
    }
    this.silence = setTimeout(() => this.quiet(), action ? ACTS_FOR : SAID_FOR);
    this.pen?.update();
  }

  private quiet(): void {
    clearTimeout(this.silence);
    this.silence = undefined;
    this.rest();
    this.pen?.update();
  }

  private rest(): void {
    if (this.silence !== undefined) return;
    if (this.book.hasFailed(this.activeLeaf)) {
      delete this.said.dataset.quiet;
      const copyKey = button("act", say("Copy"));
      copyKey.addEventListener("click", () => {
        void this.toClipboard(this.buildPayload("note").text);
      });
      const discardKey = button("act", say("Discard edits"));
      discardKey.addEventListener("click", () => {
        this.book.discardDraft(this.activeLeaf);
        this.showLeaf();
      });
      this.said.replaceChildren(say("This note could not be saved."), copyKey, discardKey);
      this.pen?.update();
      return;
    }
    const asks = this.late
      ? say("Your notes open when Kodosi has connected.")
      : this.book.full
        ? say("Your notes are full and no longer sync. Remove pages that you do not need.")
        : this.oversizedNote();
    const words = asks || held(this.book.held);
    this.said.toggleAttribute("data-quiet", asks === "");
    if (this.said.textContent !== words) this.said.replaceChildren(words);
  }

  private oversizedNote(): string {
    const unit = this.book.oversized;
    if (!unit) return "";
    let name = say("All notes");
    if (unit.startsWith("week:")) {
      const monday = unit.slice(5);
      name = new Intl.DateTimeFormat(language(), { dateStyle: "medium" }).formatRange(
        dateOf(monday),
        dateOf(later(monday, 6)),
      );
    } else if (unit.startsWith("page:")) {
      name = this.book.pages.find((page) => page.id === unit.slice(5))?.name || say("Note");
    } else if (unit.startsWith("file:")) {
      name = say("Attachment");
    }
    return say("Saved only on this device: {name}. Make it smaller to sync.", { name });
  }
}
