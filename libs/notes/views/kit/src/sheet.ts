import type { ToNotes, ToView } from "@notes/contract";
import { say } from "@notes/words";
import { Answers } from "./agents/answers";
import { Dock } from "./agents/dock";
import { Gallery } from "./agents/gallery";
import { Subject } from "./agents/subject";
import { SelectionBubble } from "./bars/bubble";
import { FormatBar } from "./bars/formatbar";
import { Head } from "./bars/head";
import { Rail } from "./bars/rail";
import { Said } from "./bars/said";
import { SlashMenu } from "./bars/slash";
import { TopBar } from "./bars/topbar";
import { Week } from "./bars/week";
import { Book } from "./book/book";
import { composingKey, dropZone, isOpen, keepCaret, leave, make } from "./dom";
import { watchFingers } from "./fingers";
import { Front } from "./front";
import { Incoming, type Source } from "./incoming";
import { Handover, type InkHost } from "./ink/handover";
import { Layout } from "./layout";
import { Outgoing, type Sink } from "./outgoing";
import { Editor } from "./page/editor";
import type { InsertAction } from "./page/formats";
import { blocks } from "./page/lines";
import { Margin } from "./page/margin";
import { type SharePayload, SharePopover } from "./share";
import { NoteMenu } from "./sidebar/notemenu";
import { Sidebar } from "./sidebar/sidebar";

export interface Host extends Source, Sink {
  readonly overlay?: ((open: boolean) => void) | undefined;
  readonly ink?: InkHost | undefined;
  readonly newSession?: (() => void) | undefined;
  readonly share?: ((payload: SharePayload) => void) | undefined;
  readonly openUrl?: ((url: string) => void) | undefined;
}

/** The notebook in its window: joins its parts, and hears what the whole window hears. */
export class Sheet {
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly margin: Margin;
  private readonly sidebar: Sidebar;
  private readonly topbar: TopBar;
  private readonly formatBar: FormatBar;
  private readonly bubble: SelectionBubble;
  private readonly slash: SlashMenu;
  private readonly sharePopover: SharePopover;
  private readonly subject: Subject;
  private readonly dock: Dock;
  private readonly answers: Answers;
  private readonly gallery: Gallery;
  private readonly noteMenu: NoteMenu;
  private readonly layout: Layout;
  private readonly front: Front;
  private readonly popovers: readonly HTMLElement[];
  private covered = false;
  private readonly week: Week;
  private readonly rail: Rail;
  readonly pen: Handover | undefined;

  private readonly shell = make("div", "shell");
  private readonly paper = make("main", "paper");
  private readonly foot = make("div", "foot");
  private readonly scroll = make("div", "scroll");
  private readonly sheetInner = make("div", "sheet-inner");
  private readonly head: Head;
  private readonly said: Said;
  private readonly incoming: Incoming;
  private readonly outgoing: Outgoing;
  private readonly dropOverlay = make("div", "drop-overlay");

  private readonly host: Host;

  constructor(host: Host, post: (message: ToNotes) => void) {
    this.host = host;

    this.book = new Book(post, {
      opened: (replaced) => {
        if (replaced) {
          this.answers.forget();
          this.noteMenu.hide(false);
          this.openPicker?.hidePopover();
          this.said.quiet();
        }
        this.shell.dataset.ready = "";
        this.front.opened();
      },
      listed: () => this.front.listed(),
      changed: (leaf) => this.front.changed(leaf),
      lost: () => this.said.tell(say("That attachment is no longer available to restore.")),
      standing: () => this.said.rest(),
      fileLoaded: (id) => this.editor.refreshFile(id),
      targets: (targets, last) => this.dock.offer(targets, last),
      asked: (asks) => this.dock.take(asks),
      answered: (answer) => void this.answers.take(answer),
      tools: (tools) => {
        this.dock.sketch = tools.sketch;
        this.rail.lay(tools);
      },
      searched: (query, leaves) => this.sidebar.searchResult(query, leaves),
    });
    this.said = new Said(this.book, {
      leaf: () => this.front.leaf,
      news: () => this.answers.news,
      copy: () => void this.outgoing.toClipboard(this.outgoing.note().text),
      changed: () => this.pen?.update(),
    });

    this.editor = new Editor({
      changed: () => this.front.wrote(),
      held: (on) => {
        if (on) this.book.drafts.hold(this.front.leaf);
        else this.book.drafts.release();
      },
      inHand: () => this.rail.inHand,
      erased: () => this.rail.erased(),
      saveInk: (strokes) => void this.outgoing.saveInk(strokes),
      askAboutInk: () => void this.dock.send(),
      copied: (line) => void this.outgoing.copy(this.thing(line)),
      getFile: (id) => this.book.files.get(id),
      saveFile: (id, meta) => this.outgoing.saveAttachment(id, meta),
      showFile: host.showFile ? (path) => void this.outgoing.showAttachment(path) : undefined,
      attachFiles: (files) => this.incoming.attach(files),
      linkClicked: (url) => {
        if (host.openUrl) host.openUrl(url);
        else void this.outgoing.copy(url);
      },
      surfacesChanged: () => this.overlayChanged(),
      selectionChanged: () => this.updateSelectionUI(),
      typed: () => this.topbar.recede(),
      slashChanged: (query, anchor) => {
        if (query === undefined || !anchor) this.slash.hide();
        else this.slash.show(query, anchor, this.paper);
      },
    });
    this.incoming = new Incoming(this.book, this.editor, host, {
      tell: (words) => this.said.tell(words),
      category: () => this.sidebar.activeCategory,
      imported: (leaf) => {
        if (!this.shell.inert && this.book.page(leaf)) this.front.select(leaf);
      },
    });
    this.outgoing = new Outgoing(this.book, this.editor, this.paper, host, (words) =>
      this.said.tell(words),
    );

    this.margin = new Margin(this.editor, {
      toggled: (line) => this.editor.toggle(line),
      copied: (text, key) => void this.outgoing.copy(text, key),
    });

    this.sidebar = new Sidebar(this.book, {
      close: () => this.layout.openList(false),
      modeChanged: (mode) => this.front.showList(mode),
      picked: (leaf) => this.front.pick(leaf),
      created: () => this.front.create(),
      removed: (leaf) => void this.front.remove(leaf),
      importMarkdown: () => this.incoming.pickNotes(),
      droppedMarkdown: (files) => this.incoming.addNotes(files),
      contextMenu: (leaf, x, y, source) => this.noteMenu.onNote(leaf, { x, y, source }),
      queryChanged: (query) => this.editor.setSearchQuery(query),
    });

    this.topbar = new TopBar({
      toggleList: () => this.toggleList(),
      newNote: () => this.front.create(),
      togglePens: () => this.layout.usePens(!this.layout.pensOut),
      undo: () => this.step(false),
      redo: () => this.step(true),
      toggleFormat: () => this.toggleFormat(),
      toggleFocus: () => this.layout.focus(!this.layout.focused),
      addPicture: () => this.gallery.root.showPopover(),
      attachFile: () => this.incoming.pickFiles(),
      share: () => this.sharePopover.root.showPopover(),
      chooseCategory: () => this.head.categoryPopover.showPopover(),
      togglePin: () => this.book.pin(this.front.leaf),
      togglePrompts: () => {
        const { leaf, page } = this.front;
        this.book.change(leaf, { kind: page?.kind === "copy" ? "notes" : "copy" });
      },
      remove: () => void this.front.remove(this.front.leaf),
      facts: () => this.front.facts,
    });
    this.formatBar = new FormatBar({
      block: (action) => this.runBlockAction(action, false),
      inline: (format) => this.editor.inserts.format(format),
      toggle: () => this.toggleFormat(),
    });

    this.bubble = new SelectionBubble(
      (fmt) => {
        this.editor.inserts.format(fmt);
        this.bubble.hide();
      },
      () => {
        const text = this.editor.caret.selectedText();
        this.bubble.hide();
        if (text) void this.outgoing.copy(text);
      },
      () => {
        this.bubble.hide();
        this.dock.focus();
      },
    );

    this.slash = new SlashMenu((action) => this.runBlockAction(action, true));

    this.sharePopover = new SharePopover({
      getPayload: (scope) => (scope === "note" ? this.outgoing.note() : this.outgoing.selected()),
      hasSelection: () => this.outgoing.selection !== "",
      hasInk: () => this.editor.writing.ink.strokes.length > 0,
      inkOnly: () => this.editor.writing.ink.strokes.length > 0 && !this.editor.markdown.trim(),
      saveInk: () => void this.outgoing.saveInk(this.editor.writing.ink.strokes),
      copyMarkdown: (payload) => void this.outgoing.copy(payload.text),
      copyPlain: (payload) => void this.outgoing.copy(payload.plainText),
      exportMarkdown: (payload) => this.outgoing.export(payload),
      ...(host.share && { systemShare: host.share }),
    });

    this.noteMenu = new NoteMenu({
      book: this.book,
      editor: this.editor,
      outgoing: this.outgoing,
      ask: (words) => {
        if (words) this.subject.select(words);
        this.dock.focus();
      },
      show: (leaf) => this.front.select(leaf),
      insert: (action) => this.runBlockAction(action, false),
      remove: (leaf) => void this.front.remove(leaf),
      changed: () => this.overlayChanged(),
    });

    this.week = new Week({ picked: (day) => this.front.pick(`day:${day}`) });

    this.gallery = new Gallery({
      reportSketch: host.reportSketch,
      drawing: () => {
        const surface = this.editor.inserts.surface;
        return { surface, sketched: !!(surface && this.editor.inks[surface]?.sketch) };
      },
      pictures: () => this.book.pictures(),
      picture: (id) => this.book.picture(id),
      place: (surface, name, picture) => this.incoming.fromCanvas(surface, name, picture),
      remove: (surface) => this.editor.inserts.illustrate(surface, undefined),
    });
    this.subject = new Subject(this.editor, this.outgoing);
    this.dock = new Dock(this.subject, {
      ask: async ({ id: target, name }, words, sketch) => {
        const { leaf } = this.front;
        const question = await this.subject.ask(words, sketch);
        // The picture of a long page takes a moment, and the person can be elsewhere by then.
        if (leaf !== this.front.leaf) return false;
        const sent = question && (await this.book.askAgent({ leaf, target, ...question }));
        if (sent) this.rail.write();
        else this.said.tell(say("Could not send to {name}", { name }));
        return !!sent;
      },
      again: (id, target) => this.book.askAgentAgain(id, target),
      done: (id) => this.book.letGo(id),
      open: host.openChat && (({ session, name }) => void this.outgoing.openChat(session, name)),
      newSession: host.newSession,
      wished: () => this.keepTools(),
      changed: () => this.pen?.update(),
    });
    this.rail = new Rail({
      changed: () => {
        if (this.rail.inHand.mode !== "lasso") this.editor.lasso.release();
        this.keepTools();
        this.layout.sync();
      },
      paper: () => this.editor.paper,
      paperChanged: (paper) => {
        this.editor.paper = paper;
      },
      finger: () => this.layout.finger,
      drawWithFinger: (on) => this.layout.drawWithFinger(on),
      beside: () => !this.layout.narrow,
    });

    this.head = new Head({
      renamed: (name) => this.book.rename(this.front.leaf, name),
      named: () => this.editor.focusStart(),
      setCategory: (category) => this.book.change(this.front.leaf, { category }),
    });

    this.popovers = [
      this.sidebar.filterPopover,
      this.sidebar.categoryPopover,
      this.sharePopover.root,
      this.gallery.root,
      this.dock.agents,
      this.topbar.menu,
      this.head.categoryPopover,
      ...this.rail.popovers,
    ];
    this.layout = new Layout({
      ink: host.ink,
      shell: this.shell,
      sidebar: this.sidebar.root,
      paper: this.paper,
      sheet: this.sheetInner,
      head: this.head,
      topbar: this.topbar,
      formatBar: this.formatBar,
      rail: this.rail,
      editor: this.editor,
      reshaped: () => {
        if (!this.layout.narrow) this.front.widened();
      },
      listed: () => this.front.drawSidebar(),
      changed: () => {
        this.front.drawWeek();
        this.overlayChanged();
      },
      penned: () => this.pen?.refresh(),
      focused: (on) => this.dock.fold(on),
    });
    this.front = new Front({
      book: this.book,
      editor: this.editor,
      said: this.said,
      head: this.head,
      margin: this.margin,
      sidebar: this.sidebar,
      topbar: this.topbar,
      week: this.week,
      layout: this.layout,
      scroll: this.scroll,
      shown: () => !this.shell.inert,
      turned: () => {
        this.gallery.root.hidePopover();
        this.dock.show(this.front.leaf);
        this.pen?.refresh();
        this.bubble.hide();
        this.slash.hide();
      },
      changed: () => {
        this.dock.refresh();
        this.pen?.update();
        this.answers.look();
      },
    });
    this.answers = new Answers({
      book: this.book,
      editor: this.editor,
      outgoing: this.outgoing,
      said: this.said,
      front: this.front,
      uncovered: () => !this.covered && !this.shell.inert,
    });
    this.build();
    this.pen = host.ink
      ? new Handover(host.ink, {
          pad: this.editor.pad,
          hand: this.editor.hand,
          inHand: () => this.rail.inHand,
          scroll: this.scroll,
          apart: () => [
            ...this.topbar.root.children,
            this.rail.root,
            ...this.foot.children,
            ...this.editor.blocks.apart,
          ],
          covered: () => this.covered,
        })
      : undefined;
    this.layout.sync();
    this.front.begin();
  }

  take(message: ToView): void {
    this.book.take(message);
  }

  /** Is over once the notebook has all that was written, also what is under the person's hands. */
  save(): Promise<void> {
    this.editor.finish();
    this.book.flush();
    return new Promise((done) => this.book.afterSaves(done));
  }

  show(): void {
    this.outgoing.stay();
    this.pen?.resume();
    this.shell.inert = false;
    document.documentElement.dataset.shown = "";
    this.overlayChanged();
    this.dock.renew();
    this.front.show();
  }

  reopen(): void {
    this.front.reopen();
  }

  cancelPen(): void {
    this.editor.hand.penCancel();
  }

  hide(): void {
    this.cancelPen();
    this.layout.closed();
    this.noteMenu.hide();
    this.openPicker?.hidePopover();
    this.editor.finish();
    leave(document.body);
    this.front.sweep();
    this.book.close();
    this.shell.inert = true;
    delete document.documentElement.dataset.shown;
    this.overlayChanged();
  }

  private get openPicker(): HTMLElement | undefined {
    return this.popovers.find(isOpen);
  }

  private overlayChanged(): void {
    const picker = this.openPicker;
    // A touch beside an open picker only closes it. It draws nothing.
    this.scroll.inert = !!picker && (this.layout.penPaper || this.layout.drawMode);
    const covered =
      !this.shell.inert &&
      !!(picker || this.noteMenu.open || this.paper.inert || document.querySelector(".lightbox"));
    if (covered !== this.covered) {
      this.covered = covered;
      this.host.overlay?.(covered);
    }
    this.pen?.update();
    this.answers.look();
  }

  dismiss(): void {
    const picker = this.openPicker;
    const picture = document.querySelector<HTMLElement>(".lightbox");
    if (picker) picker.hidePopover();
    else if (this.noteMenu.open) this.noteMenu.hide();
    else if (picture) picture.click();
    else if (this.paper.inert) this.layout.openList(false);
  }

  private build(): void {
    const column = make("div", "column");
    this.week.root.setAttribute("aria-label", say("Days"));
    column.append(
      this.editor.writing.background,
      this.editor.root,
      this.editor.rest,
      this.editor.writing.layer,
      this.margin.root,
      this.bubble.root,
    );
    this.sheetInner.append(this.head.root, column);
    this.scroll.append(this.sheetInner);
    this.foot.append(
      this.said.root,
      this.formatBar.root,
      this.formatBar.row,
      this.dock.root,
      this.week.root,
    );
    this.editor.watch(this.scroll);

    this.dropOverlay.hidden = true;
    this.dropOverlay.append(make("span", "drop-label", say("Drop files or images to attach")));

    this.paper.append(
      this.scroll,
      this.topbar.root,
      this.rail.root,
      this.foot,
      this.slash.root,
      this.dropOverlay,
    );

    this.shell.append(this.sidebar.root, this.layout.dismissList, this.paper);
    this.shell.inert = true;

    for (const popover of this.popovers)
      popover.addEventListener("toggle", () => this.overlayChanged());
    // Whoever takes a pen wants the caret gone. Everything else that floats leaves it on the page.
    const { topbar, foot, bubble, slash, noteMenu, popovers } = this;
    for (const over of [topbar.root, foot, bubble.root, slash.root, noteMenu.root, ...popovers])
      keepCaret(over);
    document.body.append(this.shell, ...this.incoming.fields, ...this.popovers, this.noteMenu.root);

    this.scroll.addEventListener("scroll", () => this.noteMenu.hide(), { passive: true });
    this.scroll.addEventListener("scroll", () => this.answers.look(), { passive: true });
    this.scroll.addEventListener(
      "pointerdown",
      (event) => {
        if (event.button === 2) this.noteMenu.pressed();
      },
      true,
    );
    this.scroll.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      if (this.editor.input === "handwriting" && event.pointerType === "touch") return;
      this.bubble.hide();
      this.noteMenu.onPage(event.clientX, event.clientY);
    });
    document.addEventListener("paste", (event) => this.onPaste(event));
    document.addEventListener("visibilitychange", () => this.front.checkDay());
    addEventListener("focus", () => this.front.checkDay());
    addEventListener("resize", () => {
      this.cancelPen();
      this.onResize();
      this.pen?.resume();
    });

    dropZone(
      this.paper,
      (over) => {
        this.dropOverlay.hidden = !over;
      },
      (files) => {
        this.incoming.attach(files);
        return files.length > 0;
      },
    );

    document.addEventListener("keydown", (event) => this.onGlobalKey(event));

    watchFingers(this.scroll, {
      draws: () => this.layout.drawMode,
      joined: () => this.cancelPen(),
      tapped: (fingers) => {
        const { layout, paper, scroll, editor } = this;
        if (layout.penFirst || !layout.pensOut || paper.inert || scroll.inert) return;
        if (editor.writable && fingers < 4) this.step(fingers === 3);
      },
    });

    new ResizeObserver(() => {
      this.front.dress();
      this.pen?.update();
    }).observe(this.editor.root);
    new ResizeObserver(() => this.fitFoot()).observe(this.foot);
    new ResizeObserver(() => {
      this.dock.fit();
      const active = document.activeElement;
      if (active && this.head.root.contains(active)) active.scrollIntoView({ block: "nearest" });
      else this.editor.caret.reveal();
    }).observe(this.scroll);
  }

  private onPaste(event: ClipboardEvent): void {
    const { target } = event;
    const field = target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
    if (event.defaultPrevented || !this.editor.writable) return;
    if (!field || this.editor.root.contains(target)) this.incoming.paste(event);
  }

  /** What ⌘ or Ctrl does together with a key, or with ⇧ and that key. */
  private readonly commands: Readonly<Record<string, () => void>> = {
    n: () => this.front.create(),
    f: () => {
      this.front.showList("notes");
      if (!this.layout.listOpen) this.layout.openList(true);
      this.sidebar.focusSearch();
    },
    F: () => this.toggleFormat(),
    k: () => this.dock.focus(),
    "\\": () => this.toggleList(),
    D: () => this.front.goToToday(),
  };

  private onGlobalKey(event: KeyboardEvent): void {
    if (composingKey(event) || this.slash.handleKey(event)) return;
    const { key } = event;
    const command = (event.metaKey || event.ctrlKey) && !event.altKey;
    const run = command && this.commands[event.shiftKey ? key.toUpperCase() : key.toLowerCase()];
    if (run) run();
    else if (key !== "Escape" || !this.back()) return;
    event.preventDefault();
  }

  /** Goes back by one step. Says no when there is none, or when what is open does it itself. */
  private back(): boolean {
    const { layout } = this;
    if (this.openPicker || document.querySelector(".lightbox")) return false;
    if (layout.overlay && layout.listOpen) layout.openList(false);
    else if (this.editor.lasso.release()) return true;
    else if (layout.focused) layout.focus(false);
    else if (layout.drawMode) layout.usePens(false);
    else if (layout.formatOpen) layout.setFormatOpen(false);
    else if (this.host.close) this.host.close();
    else return false;
    return true;
  }

  onResize(): void {
    this.layout.resize();
  }

  private step(redo: boolean): void {
    if (redo) this.editor.redo();
    else this.editor.undo();
    this.pen?.refresh();
  }

  /** The person finds the pens and the bar as they left them. */
  private keepTools(): void {
    this.book.keepTools({ ...this.rail.kept, sketch: this.dock.sketch });
  }

  private toggleList(): void {
    this.layout.openList(!this.layout.listOpen);
  }

  /** The page ends where its foot begins. */
  private fitFoot(): void {
    this.paper.style.setProperty("--foot", `${this.foot.offsetHeight}px`);
  }

  /** The line that the person writes makes room for the bar that opens. */
  private toggleFormat(): void {
    const open = !this.layout.formatOpen;
    this.layout.setFormatOpen(open);
    this.fitFoot();
    if (open) this.editor.caret.reveal();
  }

  private runBlockAction(action: InsertAction, stripSlash: boolean): void {
    if (action === "file" || action === "ink") {
      if (stripSlash) this.editor.inserts.block(action, true);
      if (action === "file") this.incoming.pickFiles();
      else this.layout.usePens(true);
      return;
    }
    if (this.editor.input === "handwriting") this.layout.setFormatOpen(true);
    this.editor.inserts.block(action, stripSlash);
    this.formatBar.mark(this.editor.activeKind());
  }

  private updateSelectionUI(): void {
    const { caret } = this.editor;
    this.formatBar.mark(this.editor.activeKind());
    const chosen = caret.selectedText().trim() !== "";
    const words = chosen ? caret.selectionRect() : undefined;
    this.bubble.position(words, this.topbar.root, this.foot);
    if (!this.dock.hasKeyboard) this.subject.select();
    this.dock.refresh();
  }

  /** What the key at a line copies: its words, or on a page of prompts the whole prompt. */
  private thing(line: number): string {
    if (this.editor.tasks) return this.editor.wordsOf(line);
    return blocks(this.editor.lines).findLast((block) => block.name <= line)?.text ?? "";
  }
}
