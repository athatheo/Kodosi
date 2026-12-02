// The My notes page: which leaf is showing, and how the tabs, header, week row, and margin act on it.

import {
  type Kind,
  MOST_NAME_CHARS,
  type PageEntry,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { say } from "@notes/words";
import { Book } from "./book";
import { dayOf, mondayOf } from "./dates";
import { button, make } from "./dom";
import { Editor } from "./editor";
import { Handover, type InkHost } from "./handover";
import { Head } from "./head";
import { blocks, parse, print } from "./lines";
import { Margin } from "./margin";
import { DAYS, Tabs } from "./tabs";
import { listenForTaps } from "./taps";
import { Toolbox } from "./toolbox";
import { Week } from "./week";

interface Host {
  /** Dismisses the page. */
  close(): void;
  copy(text: string): Promise<void>;
  /** A host that draws the pencil's strokes itself. */
  readonly ink?: InkHost | undefined;
}

const SAID_FOR = 2000;
const ACTS_FOR = 7000;
const COPIED_FOR = 1200;
const LOWERS_AFTER = 320;
/** The notebook answers at once, so a longer wait means the account is not ready, as before the first connection. */
const LATE_AFTER = 2500;
const TURN: KeyframeAnimationOptions = { duration: 180, easing: "cubic-bezier(.23, 1, .32, 1)" };

export class Sheet {
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly margin: Margin;
  private readonly tabs: Tabs;
  private readonly week: Week;
  private readonly toolbox: Toolbox;
  /** Hands the pencil to a host that draws strokes itself. */
  readonly pen: Handover | undefined;
  private readonly desk = make("div", "desk");
  private readonly scroll = make("div", "scroll");
  private readonly head: Head;
  private readonly said = make("p", "said");
  private readonly fine = matchMedia("(pointer: fine)");
  private readonly still = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly copied = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();
  private tab = DAYS;
  private today = dayOf(new Date());
  private day = this.today;
  private shown = "";
  private written = false;
  private over: Element | null = null;
  private hovered: number | undefined;
  private wantsFocus = false;
  /** The notebook did not answer in the time it takes, as before the account is ready. */
  private late = false;
  private silence: ReturnType<typeof setTimeout> | undefined;
  private lowering: ReturnType<typeof setTimeout> | undefined;
  private waiting: ReturnType<typeof setTimeout> | undefined;
  private midnight: ReturnType<typeof setTimeout> | undefined;

  private readonly host: Host;

  constructor(host: Host, post: (message: ToNotes) => void) {
    this.host = host;
    this.book = new Book(post, {
      listed: () => this.listed(),
      changed: (leaf) => this.changed(leaf),
      arrived: (monday) => {
        if (this.tab === DAYS && mondayOf(this.day) === monday) this.showLeaf();
      },
      full: () => this.tell(say("This page is full.")),
      room: () => this.rest(),
    });
    this.editor = new Editor({
      changed: (drew) => this.wrote(drew),
      copied: (line) => void this.copy(this.thing(line)),
    });
    this.margin = new Margin(this.editor, {
      toggled: (line) => this.editor.toggle(line),
      copied: (text, key) => void this.copy(text, key),
    });
    this.tabs = new Tabs({
      picked: (tab) => this.select(tab, this.fine.matches),
      added: (name, kind) => this.add(name, kind),
    });
    this.week = new Week({ picked: (day) => this.go(day) });
    this.toolbox = new Toolbox({
      changed: () => {
        this.editor.mode = this.toolbox.doing;
        this.editor.nib = this.toolbox.pen;
        this.pen?.update();
      },
      painted: (color) => this.editor.paint(color),
      undo: () => this.editor.undo(),
      redo: () => this.editor.redo(),
    });
    this.head = new Head({
      renamed: (name) => this.rename(name),
      named: () => this.editor.focusEnd(),
      removed: () => this.remove(),
    });
    this.build();
    this.pen = host.ink
      ? new Handover(host.ink, {
          editor: this.editor,
          scroll: this.scroll,
          said: this.said,
          popovers: [this.toolbox.choices, this.tabs.menu],
        })
      : undefined;
    // A host that draws the pencil's strokes runs on a device with a pencil. Its toolbox shows from the start, as
    // showing it later would move the page under a stroke that the host is drawing.
    if (this.pen) this.toolbox.show();
    this.draw();
  }

  take(message: ToView): void {
    this.book.take(message);
  }

  /** Call each time the page becomes visible. It opens on today. */
  show(): void {
    clearTimeout(this.lowering);
    this.today = dayOf(new Date());
    this.day = this.today;
    this.book.open(this.today);
    this.desk.inert = false;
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

  hide(): void {
    clearTimeout(this.waiting);
    clearTimeout(this.midnight);
    if (this.sweep(this.tab)) this.tab = DAYS;
    this.book.close();
    this.desk.inert = true;
    delete document.documentElement.dataset.shown;
    this.pen?.update();
  }

  private build(): void {
    const paper = make("main", "paper");
    const column = make("div", "column");
    this.said.setAttribute("role", "status");
    this.week.root.setAttribute("aria-label", say("Days"));
    column.append(this.editor.root, this.editor.rest, this.margin.root);
    this.scroll.append(this.head.root, column);
    this.editor.scroller = this.scroll;
    paper.append(this.toolbox.root, this.scroll, this.week.root, this.said);
    this.desk.append(this.tabs.root, paper);
    this.desk.inert = true;
    document.body.append(this.desk, this.tabs.menu, this.toolbox.choices);
    column.addEventListener("pointermove", (event) => this.point(event));
    column.addEventListener("pointerleave", () => this.hover(null));
    document.addEventListener("selectionchange", () => this.offer());
    // Timers wait while the device sleeps or the app is away, so the day is checked again when the page is seen.
    document.addEventListener("visibilitychange", () => this.turnDay());
    addEventListener("focus", () => this.turnDay());
    document.addEventListener("keydown", (event) => {
      // Escape also cancels an IME composition, and Safari reports that only through the legacy key code.
      if (event.key !== "Escape" || event.isComposing || event.keyCode === 229) return;
      if ([this.tabs.menu, this.toolbox.choices].some((open) => open.matches(":popover-open")))
        return;
      event.preventDefault();
      if (!this.editor.unchoose()) this.host.close();
    });
    // The toolbox stays out of the way until a pencil comes near, so phones and fingers never see it. A pen also pans
    // a page as a finger does unless the drawings forbid panning, which on a laptop with a touch screen would stop
    // the finger too, so they forbid it only from the moment a pen shows up.
    for (const sign of ["pointerover", "pointerdown"] as const) {
      document.addEventListener(
        sign,
        (event) => {
          const root = document.documentElement;
          if (event.pointerType === "pen") {
            root.dataset.pen = "";
            this.toolbox.show();
          } else if (event.pointerType === "touch") delete root.dataset.pen;
        },
        true,
      );
    }
    listenForTaps((fingers) => {
      if (this.toolbox.root.hidden || !this.editor.writable) return;
      if (fingers === 2) this.editor.undo();
      else if (fingers === 3) this.editor.redo();
    });
    // In the desk frame the app shows around the sheet, so a press there dismisses the page.
    document.addEventListener("pointerdown", (event) => {
      const outside =
        event.target === this.desk ||
        event.target === document.body ||
        event.target === document.documentElement;
      if (outside && document.documentElement.dataset.frame === "desk") this.host.close();
    });
    new ResizeObserver(() => this.dress()).observe(this.editor.root);
    new ResizeObserver(() => this.editor.reveal()).observe(this.scroll);
  }

  private leaf(): string {
    return this.tab === DAYS ? `day:${this.day}` : `page:${this.tab}`;
  }

  private page(): PageEntry | undefined {
    return this.book.pages.find((page) => page.id === this.tab);
  }

  private kind(): Kind | typeof DAYS {
    return this.tab === DAYS ? DAYS : (this.page()?.kind ?? "notes");
  }

  private draw(): void {
    this.tabs.draw(this.book.pages, this.tab, this.book.suggestions);
    this.drawHead();
    this.showLeaf();
  }

  private listed(): void {
    this.late = false;
    this.rest();
    if (this.tab !== DAYS && !this.page()) this.tab = DAYS;
    if (this.tab === DAYS) this.book.week(mondayOf(this.day));
    this.draw();
  }

  private changed(leaf: string): void {
    if (leaf === this.leaf()) this.showLeaf();
    else if (leaf.startsWith("day:")) this.drawWeek();
  }

  private showLeaf(): void {
    const leaf = this.leaf();
    const body = this.book.body(leaf);
    const kind = this.kind();
    const here = this.book.has(leaf);
    const { root } = this.editor;
    const hints = {
      days: this.day === this.today ? say("What is today for?") : say("What is this day for?"),
      copy: say("New prompt"),
      notes: "",
    };
    root.dataset.kind = kind;
    root.style.setProperty("--hint", JSON.stringify(hints[kind]));
    this.editor.label = this.tab === DAYS ? say("Days") : this.page()?.name || say("New page");
    this.editor.writable = here;
    this.editor.tasks = kind !== "copy";
    this.editor.show(
      { lines: parse(body.text, this.editor.tasks), inks: body.ink },
      leaf === this.shown,
    );
    if (leaf !== this.shown) {
      this.scroll.scrollTop = 0;
      if (
        this.shown &&
        !this.still.matches &&
        document.documentElement.dataset.motion !== "reduce"
      ) {
        this.scroll.animate(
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
    this.dress();
    this.drawWeek();
    this.settled();
    if (here && this.wantsFocus) this.focus();
  }

  private focus(): void {
    this.wantsFocus = false;
    if (!this.head.focusEmptyName()) this.editor.focusEnd();
  }

  private wrote(drew: boolean): void {
    const text = print(this.editor.lines);
    if (!this.book.edited(this.leaf(), text, this.editor.inks, drew)) {
      this.showLeaf();
      this.tell(say("This page is full."));
      return;
    }
    this.dress();
    this.settled();
    const written = text.trim() !== "";
    if (written !== this.written) {
      this.written = written;
      this.drawWeek();
    }
  }

  /** After the page changed: what undo and redo can do, and where the pencil draws. */
  private settled(): void {
    this.toolbox.history(this.editor.canUndo, this.editor.canRedo);
    this.pen?.update();
  }

  private select(tab: string, focus: boolean): void {
    if (tab === this.tab) {
      if (tab === DAYS) this.go(this.today);
      return;
    }
    const left = this.tab;
    this.book.flush(this.leaf());
    this.tab = tab;
    this.day = this.today;
    this.book.week(mondayOf(this.day));
    this.sweep(left);
    this.wantsFocus = focus;
    this.draw();
  }

  private add(name: string, kind: Kind): void {
    const { pages } = this.book;
    const id = crypto.randomUUID();
    const at =
      kind === "copy" ? pages.length : pages.findLastIndex((page) => page.kind !== "copy") + 1;
    if (this.book.list(pages.toSpliced(at, 0, { id, name, kind }))) this.select(id, true);
  }

  /** Removes a page that still has no name and no content when the person leaves it. */
  private sweep(tab: string): boolean {
    const page = this.book.pages.find((other) => other.id === tab);
    const body = this.book.body(`page:${tab}`);
    if (!page || page.name.trim() || body.text.trim()) return false;
    return this.book.list(this.book.pages.filter((other) => other.id !== tab));
  }

  /** Opens the new day once midnight has passed, which also brings it the open tasks of the days before. */
  private turnDay(): void {
    if (document.documentElement.dataset.shown === undefined) return;
    const today = dayOf(new Date());
    if (today !== this.today) {
      const onToday = this.tab === DAYS && this.day === this.today;
      this.book.flush(this.leaf());
      this.today = today;
      this.book.open(today);
      // The page turns at once, so that nothing typed meanwhile lands on the day before.
      if (onToday) {
        this.wantsFocus = this.fine.matches && this.editor.root.contains(document.activeElement);
        this.day = today;
        this.drawHead();
        this.showLeaf();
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

  private go(day: string): void {
    if (day === this.day) return;
    this.book.flush(this.leaf());
    this.day = day;
    this.book.week(mondayOf(day));
    this.wantsFocus = this.fine.matches;
    this.drawHead();
    this.showLeaf();
  }

  private drawHead(): void {
    if (this.tab === DAYS) this.head.date(this.day);
    else this.head.page(this.tab, this.page()?.name ?? "");
  }

  /** The notebook keeps the start of a long name, and the list goes to it in one message. */
  private rename(written: string): void {
    const name = [...written].slice(0, MOST_NAME_CHARS).join("");
    this.book.list(
      this.book.pages.map((page) => (page.id === this.tab ? { ...page, name } : page)),
    );
    this.tabs.draw(this.book.pages, this.tab, this.book.suggestions);
  }

  /** Removes the page immediately and offers an undo, instead of asking for confirmation every time. */
  private remove(): void {
    const page = this.page();
    if (!page) return;
    const at = this.book.pages.indexOf(page);
    const body = this.book.body(`page:${page.id}`);
    if (!this.book.list(this.book.pages.filter((other) => other !== page))) return;
    this.tab = DAYS;
    this.draw();
    this.tell(say("Page removed"), {
      label: say("Undo"),
      run: () => {
        // The notebook has already dropped the removed page's content, so undo restores it as a new page.
        const id = crypto.randomUUID();
        if (!this.book.list(this.book.pages.toSpliced(at, 0, { ...page, id }))) return;
        this.book.edited(`page:${id}`, body.text, body.ink, true);
        this.select(id, false);
      },
    });
  }

  private drawWeek(): void {
    this.week.root.hidden = this.tab !== DAYS;
    if (this.tab !== DAYS) return;
    this.week.draw(this.day, this.today, (day) => {
      const body = this.book.body(`day:${day}`);
      if (!body.text.trim()) return undefined;
      return parse(body.text).find((line) => line.kind !== "ink" && line.text.trim())?.text ?? "";
    });
  }

  private dress(): void {
    this.margin.draw(this.kind() === "copy");
    this.offer();
  }

  /** Offers to make a task of the plain line under the pointer, or else the one with the caret. */
  private offer(): void {
    const kind = this.kind();
    const at = this.hovered ?? this.editor.current();
    const line = at === undefined ? undefined : this.editor.lines[at];
    const fits =
      kind !== "copy" &&
      this.editor.writable &&
      line?.kind === "text" &&
      line.text.trim() !== "" &&
      !(kind === DAYS && at === 0);
    this.margin.offer(fits ? at : undefined);
  }

  private point(event: PointerEvent): void {
    if (event.pointerType !== "mouse" || !(event.target instanceof Element)) return;
    if (event.target.closest(".gutter")) return;
    this.hover(event.target.closest(".ln"));
  }

  private hover(line: Element | null): void {
    if (line === this.over) return;
    this.over = line;
    const at = line ? this.editor.lineOf(line) : -1;
    this.hovered = at >= 0 ? at : undefined;
    this.offer();
  }

  /** What copying from a line yields: the whole block on a copy page, the line elsewhere. */
  private thing(line: number): string {
    if (this.kind() !== "copy") return this.editor.wordsOf(line);
    return blocks(this.editor.lines).findLast((block) => block.name <= line)?.text ?? "";
  }

  /** Copies, then dismisses the page so the person's next keypress lands where the text is going. */
  private async copy(text: string, key?: HTMLElement): Promise<void> {
    if (!text.trim()) return;
    try {
      await this.host.copy(text);
    } catch {
      this.tell(say("Could not copy"));
      return;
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
    clearTimeout(this.lowering);
    this.lowering = setTimeout(() => this.host.close(), LOWERS_AFTER);
  }

  /** Shows a short status message, optionally with one action. */
  private tell(words: string, action?: { label: string; run(): void }): void {
    clearTimeout(this.silence);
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

  /** Between short messages, the status line says what keeps the notes from opening or from syncing. */
  private rest(): void {
    if (this.silence !== undefined) return;
    const words = this.late
      ? say("Your notes open when Kodosi has connected.")
      : this.book.full
        ? say("Your notes are full and no longer sync. Remove pages that you do not need.")
        : "";
    if (this.said.textContent !== words) this.said.replaceChildren(words);
  }
}
