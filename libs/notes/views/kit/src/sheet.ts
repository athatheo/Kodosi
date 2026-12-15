import {
  type Artwork,
  type FileMeta,
  type Kind,
  MOST_FILE_BYTES,
  MOST_NAME_CHARS,
  MOST_PAGES,
  type PageEntry,
  type Reach,
  type Stroke,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { language, say } from "@notes/words";
import {
  base64ToBytes,
  bytesToBase64,
  type PickedFile,
  type PreparedAttachment,
  prepareAttachment,
} from "./attachments";
import { Book } from "./book";
import type { TextStep } from "./changes";
import { type ContextAction, ContextMenu } from "./contextmenu";
import { dateOf, dayOf, formatFullDateTime, formatShortTime, later, mondayOf } from "./dates";
import { button, composingKey, make } from "./dom";
import { Editor } from "./editor";
import { Gallery, isSketch } from "./gallery";
import { Handover, type InkHost } from "./handover";
import { Head } from "./head";
import { inkImage } from "./ink-image";
import { blocks, countWords, parse, parseImportedMarkdown, plainTextOf } from "./lines";
import { Margin } from "./margin";
import { readSketch } from "./pencil";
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

interface ImportedMarkdown {
  readonly name: string;
  readonly text: string;
}

export interface Host {
  readonly close?: (() => void) | undefined;
  readonly overlay?: ((open: boolean) => void) | undefined;
  copy(text: string): Promise<void>;
  readonly ink?: InkHost | undefined;
  readonly send?:
    | ((targetId: string, payload: SharePayload) => Promise<boolean> | boolean | void)
    | undefined;
  readonly newSession?: (() => void) | undefined;
  readonly share?: ((payload: SharePayload) => void) | undefined;
  readonly pickFile?: (() => Promise<readonly PickedFile[] | undefined>) | undefined;
  readonly readClipboardImage?: (() => Promise<PickedFile | null | undefined>) | undefined;
  readonly importMarkdown?: (() => Promise<readonly ImportedMarkdown[] | undefined>) | undefined;
  readonly saveFile?: ((file: { name: string; mime: string; data: string }) => void) | undefined;
  readonly showFile?: ((path: string) => Promise<boolean> | boolean | void) | undefined;
  readonly openUrl?: ((url: string) => void) | undefined;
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

function download(name: string, blob: Blob): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function narrowLayout(penPaper: boolean): boolean {
  const em = Number.parseFloat(getComputedStyle(document.documentElement).fontSize);
  return window.innerWidth < Math.max(680, (penPaper ? 33 : 37) * em);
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
  private readonly gallery: Gallery;
  private readonly contextMenu = new ContextMenu(() => this.overlayChanged());
  private readonly popovers: readonly HTMLElement[];
  private covered = false;
  private readonly week: Week;
  private readonly toolbox: Toolbox;
  readonly pen: Handover | undefined;

  private readonly shell = make("div", "shell");
  private readonly dismissSidebar = button("dismiss-sidebar");
  private readonly paper = make("main", "paper");
  private readonly scroll = make("div", "scroll");
  private readonly sheetInner = make("div", "sheet-inner");
  private readonly head: Head;
  private readonly said = make("p", "said");
  private readonly dropOverlay = make("div", "drop-overlay");
  private readonly fileInput = document.createElement("input");
  private readonly mdInput = document.createElement("input");
  private readonly fine = matchMedia("(pointer: fine)");
  private readonly touch = matchMedia("(pointer: coarse)");
  private readonly still = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly copied = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();

  private today = dayOf(new Date());
  private mode: RailMode = "notes";
  private activeLeaf = `day:${this.today}`;
  private lastNoteLeaf = "";
  private lastDayLeaf = `day:${this.today}`;
  private openedOnce = false;
  private shown = "";
  private readonly positions = new Map<string, number>();
  private turning: Animation | undefined;
  private turnedAt = -Infinity;
  private written = false;
  private wantsFocus = false;
  private late = false;
  private sidebarCollapsed = false;
  private userCollapsedSidebar = false;
  private narrow: boolean;
  private formatOpen = false;
  private drawMode = false;
  private toolsAtBottom = false;
  private savingInk = false;
  private stylusSeen = false;
  private dragDepth = 0;
  private targets: readonly ShareTarget[] | undefined;
  private rightClickSelection = "";
  private silence: ReturnType<typeof setTimeout> | undefined;
  private lowering: ReturnType<typeof setTimeout> | undefined;
  private waiting: ReturnType<typeof setTimeout> | undefined;
  private midnight: ReturnType<typeof setTimeout> | undefined;
  private sidebarRefresh: ReturnType<typeof setTimeout> | undefined;

  private readonly host: Host;

  constructor(host: Host, post: (message: ToNotes) => void) {
    this.host = host;
    this.targets = host.send ? [] : undefined;
    this.narrow = narrowLayout(this.penPaper);
    this.sidebarCollapsed = this.overlaySidebar;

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
      artwork: (message) => this.gallery.take(message),
      searched: (query, leaves) => this.sidebar.searchResult(query, leaves),
    });

    this.editor = new Editor({
      changed: (step) => this.wrote(step),
      erased: () => this.toolbox.erased(),
      saveInk: (strokes) => void this.saveInk(strokes),
      copied: (line) => void this.copy(this.thing(line)),
      getFile: (id) => this.book.file(id),
      saveFile: (id, meta) => this.saveAttachment(id, meta),
      showFile: this.host.showFile ? (path) => void this.showAttachment(path) : undefined,
      attachFiles: (files) => void this.book.transfer(this.attachBrowserFiles(files)),
      linkClicked: (url) => {
        if (this.host.openUrl) this.host.openUrl(url);
        else void this.copy(url);
      },
      surfacesChanged: () => this.overlayChanged(),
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

    this.sidebar = new Sidebar({
      close: () => this.setSidebarCollapsed(true),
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
      searched: (query) => this.book.search(query),
      queryChanged: (query) => this.editor.setSearchQuery(query),
    });

    this.chrome = new EditorChrome(
      {
        toggleSidebar: () => this.setSidebarCollapsed(!this.sidebarCollapsed),
        newNote: () => this.createNote("notes", this.sidebar.activeCategory),
        toggleFormatBar: () => this.setFormatOpen(!this.formatOpen),
        toggleDrawMode: () => this.setDrawMode(!this.drawMode),
        toolsAtBottom: () =>
          this.penPaper && !this.narrow && !this.formatOpen ? this.toolsAtBottom : undefined,
        moveTools: () => {
          this.toolsAtBottom = !this.toolsAtBottom;
          this.syncLayout();
        },
        attachFile: () => void this.book.transfer(this.triggerFilePick()),
        togglePin: () => {
          const page = this.activePage();
          if (page) this.togglePin(page.id);
        },
        togglePromptMode: () => this.togglePromptMode(),
        importMarkdown: () => void this.book.transfer(this.triggerImportMarkdown()),
        exportMarkdown: () => this.exportPayload(this.buildPayload("note")),
        inkOnly: () => this.inkOnly,
        saveInk: () => void this.saveInk(this.editor.writing.ink.strokes),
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

    this.slash = new SlashMenu((action) => this.runBlockAction(action, true));

    this.sharePopover = new SharePopover({
      getPayload: (scope) => this.buildPayload(scope),
      hasSelection: () => this.currentSelectedText().trim() !== "",
      targets: () => this.targets,
      newSession: host.newSession,
      hasInk: () => this.editor.writing.ink.strokes.length > 0,
      inkOnly: () => this.inkOnly,
      saveInk: () => void this.saveInk(this.editor.writing.ink.strokes),
      sendToTarget: (target, payload) => void this.sendToTarget(target, payload),
      copyMarkdown: (payload) => void this.copy(payload.text),
      copyPlain: (payload) => void this.copy(payload.plainText),
      exportMarkdown: (payload) => this.exportPayload(payload),
      ...(host.share ? { systemShare: (payload) => host.share?.(payload) } : {}),
    });

    this.week = new Week({ picked: (day) => this.selectLeaf(`day:${day}`, this.fine.matches) });

    this.gallery = new Gallery({
      target: () => {
        const surface = this.editor.artworkTarget();
        return { surface, replace: !!(surface && this.editor.inks[surface]?.sketch) };
      },
      request: (number, id) => this.book.artwork(number, id),
      place: (surface, item, data) => this.fromCanvas(surface, item, data),
      remove: (surface) => this.editor.illustrate(surface, undefined),
      selectedText: () => this.currentSelectedText().trim(),
      noteText: () => this.buildPayload("note").plainText,
      targets: () => this.targets ?? [],
      newSession: host.newSession,
      reference: () => {
        const selection = this.editor.selectedStrokes();
        const strokes = selection.length ? selection : this.editor.writing.ink.strokes;
        if (!strokes.length) return;
        return { selected: selection.length > 0, load: () => this.inkData(strokes) };
      },
      draft: host.send
        ? async (target, payload) => {
            if (!this.targets?.some((candidate) => candidate.id === target.id)) return false;
            try {
              return (await host.send!(target.id, payload)) === true;
            } catch {
              return false;
            }
          }
        : undefined,
    });
    this.toolbox = new Toolbox({
      artwork: this.gallery.trigger,
      changed: () => {
        this.editor.mode = this.toolbox.doing;
        this.editor.shapeKind = this.toolbox.shape;
        this.editor.nib = this.toolbox.pen;
        this.editor.eraserRadius = this.toolbox.eraserRadius;
        this.pen?.update();
      },
      selection: () => this.editor.selectedStrokes(),
      painted: (color) => this.editor.paint(color),
      paperChanged: (paper) => this.editor.setPaper(paper),
      undo: () => this.editor.undo(),
      redo: () => this.editor.redo(),
    });

    this.head = new Head({
      renamed: (name) => this.rename(name),
      named: () => this.editor.focusStart(),
      setCategory: (category) => this.setActiveCategory(category),
    });

    this.popovers = [
      this.sidebar.filterPopover,
      this.sidebar.categoryPopover,
      this.sharePopover.root,
      this.gallery.root,
      this.chrome.morePopover,
      this.chrome.infoPopover,
      this.head.categoryPopover,
      this.toolbox.choices,
      this.toolbox.shapePopover,
      this.toolbox.paperPopover,
    ];
    this.build();
    this.pen = host.ink
      ? new Handover(host.ink, {
          editor: this.editor,
          scroll: this.scroll,
          said: this.said,
          covered: () => this.covered,
        })
      : undefined;
    if (this.pen || this.touch.matches) this.chrome.useFingerTool();
    if (this.pen) {
      this.stylusSeen = true;
      this.toolbox.show();
    }
    this.syncLayout();
    this.draw();
  }

  setTargets(targets: readonly ShareTarget[]): void {
    this.targets = this.host.send || targets.length ? targets : undefined;
    this.sharePopover.refresh();
    this.gallery.refresh();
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
    this.overlayChanged();
    this.wantsFocus = this.fine.matches && !this.penFirst;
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

  cancelPen(): void {
    this.editor.penCancel();
  }

  hide(): void {
    this.cancelPen();
    clearTimeout(this.waiting);
    clearTimeout(this.midnight);
    clearTimeout(this.sidebarRefresh);
    this.sidebarRefresh = undefined;
    if (this.penFirst && this.formatOpen) this.setFormatOpen(false);
    if (this.sweep(this.activeLeaf)) this.activeLeaf = `day:${this.today}`;
    this.contextMenu.hide();
    this.openPicker?.hidePopover();
    this.book.close();
    this.shell.inert = true;
    delete document.documentElement.dataset.shown;
    this.overlayChanged();
  }

  private get openPicker(): HTMLElement | undefined {
    return this.popovers.find((popover) => popover.matches(":popover-open"));
  }

  private overlayChanged(): void {
    const picker = this.openPicker;
    this.scroll.inert = this.penPaper && !!picker;
    const covered =
      !this.shell.inert &&
      !!(
        picker ||
        this.contextMenu.open ||
        this.paper.inert ||
        document.querySelector(".lightbox")
      );
    if (covered !== this.covered) {
      this.covered = covered;
      this.host.overlay?.(covered);
    }
    this.pen?.update();
  }

  dismiss(): void {
    const picker = this.openPicker;
    const picture = document.querySelector<HTMLElement>(".lightbox");
    if (picker) picker.hidePopover();
    else if (this.contextMenu.open) this.contextMenu.hide();
    else if (picture) picture.click();
    else if (this.paper.inert) this.setSidebarCollapsed(true);
  }

  private build(): void {
    const column = make("div", "column");
    this.said.setAttribute("role", "status");
    this.week.root.setAttribute("aria-label", say("Days"));
    column.append(
      this.editor.writing.background,
      this.editor.root,
      this.editor.rest,
      this.editor.writing.layer,
      this.margin.root,
    );
    this.sheetInner.append(this.head.root, column);
    this.scroll.append(this.sheetInner);
    this.editor.scroller = this.scroll;
    this.editor.writing.watch(this.scroll);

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

    this.dismissSidebar.setAttribute("aria-label", say("Close"));
    this.dismissSidebar.addEventListener("click", () => this.setSidebarCollapsed(true));
    this.shell.append(this.sidebar.root, this.dismissSidebar, this.paper);
    this.shell.inert = true;

    for (const popover of this.popovers)
      popover.addEventListener("toggle", () => this.overlayChanged());
    document.body.append(
      this.shell,
      this.fileInput,
      this.mdInput,
      ...this.popovers,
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
      if (this.editor.input === "handwriting" && event.pointerType === "touch") return;
      this.openEditorContextMenu(event.clientX, event.clientY);
    });
    document.addEventListener("paste", (event) => this.onDocumentPaste(event));
    document.addEventListener("visibilitychange", () => this.turnDay());
    addEventListener("focus", () => this.turnDay());
    addEventListener("resize", () => {
      this.cancelPen();
      this.onResize();
      this.pen?.resume();
    });

    this.paper.addEventListener("dragenter", (event) => {
      if (!event.dataTransfer?.types.includes("Files")) return;
      event.preventDefault();
      this.dragDepth += 1;
      this.dropOverlay.hidden = false;
    });
    this.paper.addEventListener("dragover", (event) => {
      if (!event.dataTransfer?.types.includes("Files")) return;
      event.preventDefault();
    });
    this.paper.addEventListener("dragleave", () => {
      this.dragDepth = Math.max(0, this.dragDepth - 1);
      if (this.dragDepth === 0) this.dropOverlay.hidden = true;
    });
    this.paper.addEventListener("drop", (event) => {
      this.dragDepth = 0;
      this.dropOverlay.hidden = true;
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
            if (this.editor.input !== "keyboard" && !(this.touch.matches && this.formatOpen))
              this.toolbox.show();
          } else if (event.pointerType === "touch" && !this.drawMode) {
            delete root.dataset.pen;
          }
        },
        true,
      );
    }

    listenForTaps((fingers) => {
      if (
        this.penFirst ||
        this.paper.inert ||
        this.scroll.inert ||
        this.toolbox.root.hidden ||
        !this.editor.writable
      )
        return;
      if (fingers === 2) this.editor.undo();
      else if (fingers === 3) this.editor.redo();
    });

    new ResizeObserver(() => this.dress()).observe(this.editor.root);
    new ResizeObserver(() => {
      if (this.isDayLeaf()) this.placeWeekArrows();
      const active = document.activeElement;
      if (active && this.head.root.contains(active)) active.scrollIntoView({ block: "nearest" });
      else this.editor.reveal();
    }).observe(this.scroll);
  }

  private onGlobalKey(event: KeyboardEvent): void {
    if (composingKey(event)) return;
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
    if (this.openPicker || document.querySelector(".lightbox")) return;
    if (this.overlaySidebar && !this.sidebarCollapsed) {
      event.preventDefault();
      this.setSidebarCollapsed(true);
    } else if (this.editor.unchoose()) {
      event.preventDefault();
    } else if (this.drawMode) {
      event.preventDefault();
      this.setDrawMode(false);
    } else if (this.formatOpen) {
      event.preventDefault();
      this.setFormatOpen(false);
    } else if (this.host.close) {
      event.preventDefault();
      this.host.close();
    }
  }

  private get penPaper(): boolean {
    return !!this.host.ink && document.documentElement.dataset.paper === "on";
  }

  private get penFirst(): boolean {
    return this.penPaper || this.host.ink?.penFirst === true;
  }

  private get overlaySidebar(): boolean {
    return this.narrow || this.penPaper;
  }

  onResize(): void {
    const narrow = narrowLayout(this.penPaper);
    if (narrow !== this.narrow) {
      if (!narrow) this.mode = this.isDayLeaf() ? "calendar" : "notes";
      this.narrow = narrow;
      this.sidebarCollapsed = this.overlaySidebar || this.userCollapsedSidebar;
      this.shell.dataset.resizing = "true";
      requestAnimationFrame(() => {
        delete this.shell.dataset.resizing;
      });
    }
    this.syncLayout();
  }

  private syncLayout(): void {
    this.syncInput();
    const narrow = this.narrow;
    const tablet = !narrow && this.penPaper;
    this.shell.toggleAttribute("data-pen-tablet", tablet);
    if (tablet && this.head.root.parentElement === this.sheetInner) {
      this.chrome.inlineHeading(this.head.root);
    } else if (!tablet && this.head.root.parentElement !== this.sheetInner) {
      this.sheetInner.prepend(this.head.root);
    }
    if (tablet || narrow || this.touch.matches) this.chrome.inlineToggle(this.toolbox.toggle);
    else if (this.toolbox.toggle.parentElement !== this.toolbox.root)
      this.toolbox.root.append(this.toolbox.toggle);
    const bottom = tablet && this.toolsAtBottom;
    const anchor = bottom ? this.week.root : this.scroll;
    if (this.toolbox.root.nextElementSibling !== anchor) anchor.before(this.toolbox.root);
    this.toolbox.root.toggleAttribute("data-bottom", bottom);
    this.shell.dataset.narrow = String(narrow);
    this.shell.dataset.sidebar = this.sidebarCollapsed ? "closed" : "open";
    if (!this.sidebarCollapsed && this.sidebar.root.inert) this.drawSidebar();
    this.sidebar.root.inert = this.sidebarCollapsed;
    this.dismissSidebar.hidden = !tablet || this.sidebarCollapsed;
    this.paper.inert = this.overlaySidebar && !this.sidebarCollapsed;
    this.chrome.setSidebarCollapsed(this.sidebarCollapsed);
    this.chrome.setBackTitle(this.mode === "calendar" ? say("Calendar") : say("Notes"));
    this.overlayChanged();
  }

  private setSidebarCollapsed(collapsed: boolean): void {
    this.sidebarCollapsed = collapsed;
    if (!this.overlaySidebar) this.userCollapsedSidebar = collapsed;
    this.syncLayout();
  }

  private setFormatOpen(open: boolean): void {
    if (open && (this.penFirst || this.touch.matches) && this.drawMode) this.setDrawMode(false);
    this.formatOpen = open;
    this.chrome.setFormatOpen(open);
    this.syncInput();
    if (!this.penFirst && this.touch.matches) {
      if (open) this.toolbox.hide();
      else if (this.stylusSeen) this.toolbox.show();
    }
    if (open && this.penFirst) this.editor.focusEnd();
    if (open) this.chrome.setActiveKind(this.editor.activeKind());
  }

  private syncInput(): void {
    const input = this.penFirst ? (this.formatOpen ? "keyboard" : "handwriting") : "mixed";
    if (input === this.editor.input) return;
    this.shell.toggleAttribute("data-handwriting", input === "handwriting");
    this.chrome.useKeyboard(this.penFirst);
    this.head.editable = input !== "handwriting";
    this.editor.input = input;
    if (input === "keyboard") this.toolbox.hide();
    else this.toolbox.show();
    this.pen?.update();
  }

  private setDrawMode(on: boolean): void {
    if (on && (this.penFirst || this.touch.matches) && this.formatOpen) this.setFormatOpen(false);
    this.drawMode = on;
    this.editor.drawWithPointer = on;
    this.chrome.setDrawMode(on);
    document.documentElement.toggleAttribute("data-draw", on);
    if (on) {
      if (
        this.touch.matches &&
        document.activeElement instanceof HTMLElement &&
        document.activeElement.isContentEditable
      ) {
        document.activeElement.blur();
      }
      this.toolbox.expand();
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
    if (this.sidebarCollapsed || this.sidebarRefresh !== undefined) return;
    this.sidebarRefresh = setTimeout(() => {
      this.sidebarRefresh = undefined;
      this.drawSidebar();
    }, SIDEBAR_REFRESH);
  }

  private drawSidebar(): void {
    clearTimeout(this.sidebarRefresh);
    this.sidebarRefresh = undefined;
    if (this.sidebarCollapsed) return;
    this.sidebar.draw({
      mode: this.mode,
      today: this.today,
      activeLeaf: this.activeLeaf,
      pages: this.book.pages,
      categories: this.allCategories(),
      days: this.book.days,
      bodyOf: (leaf) => {
        const preview = this.book.preview(leaf);
        if (preview) return { ...preview, text: `${preview.title}\n${preview.preview}` };
        const body = this.book.body(leaf);
        return {
          text: body.text,
          hasInk: Object.keys(body.ink).length > 0,
          hasFiles: Object.keys(body.files).length > 0,
        };
      },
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
    if (this.overlaySidebar) {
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
    } else if (this.isDayLeaf() && !(this.overlaySidebar && !this.sidebarCollapsed)) {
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
    if (this.penFirst && this.formatOpen && leaf !== this.shown) this.setFormatOpen(false);
    if (this.penPaper && this.shown && leaf !== this.shown && this.scroll.scrollTop > 0) {
      this.positions.set(this.shown, this.scroll.scrollTop);
      if (this.positions.size > 32) this.positions.delete(this.positions.keys().next().value!);
    }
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
    const created = this.activePage()?.createdAt;
    this.editor.paperDay = created ? dayOf(new Date(created)) : this.activeDay();
    this.editor.show(
      { lines: parse(body.text, this.editor.tasks), inks: body.ink, files: body.files },
      leaf === this.shown,
    );
    if (leaf !== this.shown) {
      this.gallery.root.hidePopover();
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
    if (here && this.positions.has(leaf)) {
      this.scroll.scrollTop = this.positions.get(leaf)!;
      this.positions.delete(leaf);
    }
    this.shown = leaf;
    this.written = !!body.text.trim() || Object.keys(body.ink).length > 0;
    this.chrome.setBackTitle(this.mode === "calendar" ? say("Calendar") : say("Notes"));
    this.updateMeta();
    this.dress();
    this.drawWeek();
    this.settled();
    this.pen?.update();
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
      if (!body.text.trim() && !Object.keys(body.ink).length) this.editor.focusStart();
    }
  }

  private wrote(step?: TextStep): void {
    const text = this.editor.markdown;
    const typing = this.book.body(this.activeLeaf).text !== text;
    if (!this.book.edited(this.activeLeaf, text, this.editor.inks, this.editor.files, step)) {
      this.showLeaf();
      return;
    }
    if (typing) {
      this.dress();
      this.updateMeta();
      this.pen?.update();
    }
    this.settled();
    this.scheduleSidebar();
    const written = !!text.trim() || Object.keys(this.editor.inks).length > 0;
    if (written !== this.written) {
      this.written = written;
      this.drawWeek();
    }
  }

  private settled(): void {
    this.toolbox.setPaper(this.editor.activePaper());
    this.toolbox.history(this.editor.canUndo, this.editor.canRedo);
  }

  private selectLeaf(leaf: string, focus: boolean): void {
    if (leaf === this.activeLeaf) {
      if (this.overlaySidebar && !this.sidebarCollapsed) this.setSidebarCollapsed(true);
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
    this.wantsFocus = focus && !this.penFirst;
    if (this.overlaySidebar) this.setSidebarCollapsed(true);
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
      if (!this.penFirst) requestAnimationFrame(() => this.head.focusName());
    }
  }

  private addCategory(name: string): void {
    const cats = this.allCategories();
    if (cats.includes(name)) return;
    if (this.book.list(this.book.pages, false, [...cats, name])) {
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
    const nextCats = this.allCategories();
    if (category && !nextCats.includes(category)) nextCats.push(category);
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
      this.placeWeekArrows();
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
      if (stripSlash) this.editor.applyBlock("ink", true);
      this.setDrawMode(true);
      return;
    }
    if (this.editor.input === "handwriting") this.setFormatOpen(true);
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
    if (this.host.importMarkdown) {
      const docs = await this.host.importMarkdown();
      if (docs?.length) await this.importMarkdownDocs(docs);
      return;
    }
    this.mdInput.click();
  }

  private async importMarkdownFiles(files: readonly File[]): Promise<void> {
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

  private putSketch(name: string, source: string, surface?: string): void {
    const sketch = readSketch(source);
    if (!sketch) this.tell(say("Could not import {name}", { name }));
    else if (surface) this.editor.illustrate(surface, sketch);
    else this.editor.insertSketch(sketch);
  }

  private fromCanvas(surface: string | undefined, item: Artwork, data: string | null): void {
    if (!this.editor.writable || (surface && !this.editor.inks[surface])) return;
    const { name } = item;
    try {
      if (data) {
        const bytes = base64ToBytes(data);
        if (isSketch(name)) {
          this.putSketch(name, new TextDecoder().decode(bytes), surface);
          return;
        }
        const ext = name.split(".").at(-1)?.toLowerCase();
        const mime = ext === "svg" ? "image/svg+xml" : `image/${ext === "jpg" ? "jpeg" : ext}`;
        const file = new File([bytes], name, { type: mime });
        void this.book.transfer(this.attachBrowserFiles([file], surface));
        return;
      }
    } catch {
      // An incomplete transfer must not replace the current sketch.
    }
    this.tell(say("Could not import {name}", { name }));
  }

  private async triggerFilePick(): Promise<void> {
    const targetLeaf = this.activeLeaf;
    if (this.host.pickFile) {
      const picked = await this.host.pickFile();
      if (!picked?.length) return;
      for (const item of picked.slice(0, 20)) {
        if (isSketch(item.name) && item.data && this.activeLeaf === targetLeaf) {
          this.putSketch(item.name, new TextDecoder().decode(base64ToBytes(item.data)));
          continue;
        }
        const prepared = await prepareAttachment(item);
        await this.commitAttachment(targetLeaf, prepared);
      }
      return;
    }
    this.fileInput.click();
  }

  private async attachBrowserFiles(files: readonly File[], surface?: string): Promise<void> {
    let budget = 30 * 1024 * 1024;
    const targetLeaf = this.activeLeaf;
    for (const file of files.slice(0, 20)) {
      const isImage = file.type.startsWith("image/") || isSketch(file.name);
      const maxRead = isImage ? 25 * 1024 * 1024 : MOST_FILE_BYTES;
      if (file.size > maxRead || file.size > budget) {
        this.tell(say("Could not attach {name}", { name: file.name }));
        continue;
      }
      budget -= file.size;
      if (isSketch(file.name)) {
        const source = await file.text();
        if (this.activeLeaf === targetLeaf) this.putSketch(file.name, source, surface);
        continue;
      }
      const prepared = await prepareAttachment(file);
      await this.commitAttachment(targetLeaf, prepared, surface);
    }
  }

  private async pasteHostClipboardImage(): Promise<void> {
    const targetLeaf = this.activeLeaf;
    const picked = await this.host.readClipboardImage?.();
    if (!picked) return;
    const prepared = await prepareAttachment(picked);
    await this.commitAttachment(targetLeaf, prepared);
  }

  private onDocumentPaste(event: ClipboardEvent): void {
    if (event.defaultPrevented || !this.editor.writable) return;
    const target = event.target;
    if (
      (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) &&
      !this.editor.root.contains(target)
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
    prepared: PreparedAttachment,
    surface?: string,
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
    if (
      !leafAlive() ||
      (surface && (this.activeLeaf !== targetLeaf || !this.editor.inks[surface]))
    ) {
      if (prepared.synced) this.book.dropFile(prepared.id);
      return;
    }
    if (this.activeLeaf === targetLeaf) {
      this.editor.insertAttachment(prepared.id, prepared.meta, surface);
      const saved = await this.book.saveAndWait(
        targetLeaf,
        this.editor.markdown,
        this.editor.inks,
        this.editor.files,
      );
      if (saved === "rejected" && prepared.synced) this.book.dropFile(prepared.id);
      return;
    }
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
    const loaded = this.book.file(id);
    if (!loaded?.data) return;
    if (this.host.saveFile) {
      this.host.saveFile({ name: meta.name, mime: meta.mime, data: loaded.data });
      return;
    }
    download(meta.name, new Blob([base64ToBytes(loaded.data)], { type: meta.mime }));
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
        targets: this.targets,
        onSend: (target, immediate) => void this.sendToTarget(target, { ...payload, immediate }),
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
      {
        icon: "codeBlock",
        label: say("Code block"),
        run: () => this.runBlockAction("code", false),
      },
      { icon: "pen", label: say("Sketch"), run: () => this.runBlockAction("ink", false) },
      {
        icon: "attach",
        label: say("Attach file"),
        run: () => void this.book.transfer(this.triggerFilePick()),
      },
    ];
    this.contextMenu.show({
      x,
      y,
      heading: say("Send note to agent"),
      targets: this.targets,
      onSend: (target, immediate) => void this.sendToTarget(target, { ...payload, immediate }),
      actions,
    });
  }

  private async buildLeafPayload(leaf: string): Promise<SharePayload | undefined> {
    if (await this.book.ensureLoaded(leaf)) {
      const payload = this.buildPayload("note", leaf);
      if (payload.text) return payload;
    }
    this.tell(say("Nothing to send"));
    return undefined;
  }

  private openSidebarContextMenu(leaf: string, x: number, y: number, source?: HTMLElement): void {
    const isDay = leaf.startsWith("day:");
    const page = isDay ? undefined : this.book.pages.find((p) => p.id === leaf.slice(5));
    void this.book.ensureLoaded(leaf);
    const actions: ContextAction[] = [
      {
        icon: "copy",
        label: say("Copy as Markdown"),
        run: async () => {
          const loaded = await this.buildLeafPayload(leaf);
          if (loaded) await this.copy(loaded.text);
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
      targets: this.targets,
      onSend: async (target, immediate) => {
        const loaded = await this.buildLeafPayload(leaf);
        if (loaded) await this.sendToTarget(target, { ...loaded, immediate });
      },
      actions,
    });
  }

  private buildPayload(scope: "note" | "selection", leaf = this.activeLeaf): SharePayload {
    const page = leaf.startsWith("page:")
      ? this.book.pages.find((p) => p.id === leaf.slice(5))
      : undefined;
    const title = page
      ? page.name.trim() || say("Note")
      : `${say("Daily note")} (${leaf.slice(4)})`;
    const bodyText =
      scope === "selection" ? this.currentSelectedText().trim() : this.book.body(leaf).text.trim();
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
      } else if (payload.immediate) {
        this.tell(say("Sent to {name}", { name: target.name }));
      }
    } catch {
      this.tell(say("Could not send to {name}", { name: target.name }));
    }
  }

  private exportPayload(payload: SharePayload): void {
    const safeName =
      payload.title
        .replace(/[^a-zA-Z0-9._ -]+/g, "")
        .trim()
        .slice(0, 60) || "note";
    const filename = safeName.endsWith(".md") ? safeName : `${safeName}.md`;
    if (this.host.saveFile) {
      const data = bytesToBase64(new TextEncoder().encode(payload.text));
      this.host.saveFile({ name: filename, mime: "text/markdown", data });
      return;
    }
    download(filename, new Blob([payload.text], { type: "text/markdown;charset=utf-8" }));
    this.tell(say("Exported {name}", { name: filename }));
  }

  private get inkOnly(): boolean {
    return this.editor.writing.ink.strokes.length > 0 && !this.editor.markdown.trim();
  }

  private async inkData(strokes: readonly Stroke[]): Promise<string> {
    const blob = await inkImage(strokes, this.paper);
    if (!blob) throw new Error();
    return bytesToBase64(new Uint8Array(await blob.arrayBuffer()));
  }

  private async saveInk(strokes: readonly Stroke[]): Promise<void> {
    if (!strokes.length || this.savingInk) return;
    this.savingInk = true;
    const name = `${(this.activePage()?.name || this.activeDay()).replace(/[/\\:]/g, "-")}.png`;
    try {
      if (this.host.saveFile) {
        this.host.saveFile({ name, mime: "image/png", data: await this.inkData(strokes) });
      } else {
        const blob = await inkImage(strokes, this.paper);
        if (!blob) throw new Error();
        download(name, blob);
      }
    } catch {
      this.tell(say("Could not save the drawing."));
    } finally {
      this.savingInk = false;
    }
  }

  private placeWeekArrows(): void {
    const compact = this.touch.matches && this.paper.clientWidth < 9 * 48 + 16;
    this.week.placeArrows(compact ? this.head.root : undefined);
  }

  private drawWeek(): void {
    this.week.root.hidden = !this.isDayLeaf();
    if (!this.isDayLeaf()) return;
    this.week.draw(this.activeDay(), this.today, (day) => {
      const leaf = `day:${day}`;
      const preview = this.book.preview(leaf);
      if (preview) return preview.title;
      const body = this.book.body(leaf);
      if (!body.text.trim()) return Object.keys(body.ink).length ? "" : undefined;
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
      const ink = Object.keys(this.book.body(this.activeLeaf).ink).length > 0;
      const recover = button("act", ink ? say("Retry save") : say("Copy"));
      recover.addEventListener("click", () => {
        if (ink) this.book.again(this.activeLeaf);
        else void this.toClipboard(this.buildPayload("note").text);
      });
      const discardKey = button("act", say("Discard edits"));
      discardKey.addEventListener("click", () => {
        this.book.discardDraft(this.activeLeaf);
        this.showLeaf();
      });
      this.said.replaceChildren(say("This note could not be saved."), recover, discardKey);
      this.pen?.update();
      return;
    }
    const asks = this.late
      ? say("Your notes open when Kodosi has connected.")
      : this.book.full
        ? say("Saved on this device. Sync storage is full.")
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
