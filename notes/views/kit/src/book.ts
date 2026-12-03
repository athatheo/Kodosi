import {
  type Body,
  type Ink,
  type LeafState,
  MOST_FRAME_BYTES,
  type PageEntry,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { mondayOf } from "./dates";

const QUIET = 250;
const PATIENCE = 4000;

type Edit = Extract<ToNotes, { type: "edit" }>;

interface Draft {
  text: string;
  ink: Readonly<Record<string, Ink>>;
  drew: boolean;
  dirty: boolean;
  flown: Edit | undefined;
  was: string | undefined;
  timer: ReturnType<typeof setTimeout> | undefined;
  patience: ReturnType<typeof setTimeout> | undefined;
}

interface Hooks {
  listed(): void;
  changed(leaf: string): void;
  arrived(monday: string): void;
  full(leaf: string): void;
  room(): void;
}

const BLANK: Body = { text: "", ink: {} };

function same(one: Body | undefined, other: Body): boolean {
  return one?.text === other.text && JSON.stringify(one.ink) === JSON.stringify(other.ink);
}

const utf8 = new TextEncoder();

function fits(message: ToNotes): boolean {
  const json = JSON.stringify(message);
  return json.length * 3 <= MOST_FRAME_BYTES || utf8.encode(json).length <= MOST_FRAME_BYTES;
}

export class Book {
  readonly view = crypto.randomUUID();
  pages: PageEntry[] = [];
  suggestions: string[] = [];
  ready = false;
  full = false;
  private pagesRev = 1;
  private seq = 0;
  private readonly leaves = new Map<string, { rev: number; body: Body }>();
  private readonly drafts = new Map<string, Draft>();
  private readonly weeks = new Map<string, boolean>();
  private thisWeek = "";
  private asking: ReturnType<typeof setInterval> | undefined;

  private readonly post: (message: ToNotes) => void;
  private readonly hooks: Hooks;

  constructor(post: (message: ToNotes) => void, hooks: Hooks) {
    this.post = post;
    this.hooks = hooks;
  }

  open(today: string): void {
    this.ready = false;
    this.thisWeek = mondayOf(today);
    this.weeks.clear();
    this.weeks.set(this.thisWeek, false);
    this.post({ type: "open", view: this.view, today });
    clearInterval(this.asking);
    this.asking = setInterval(() => this.askAgain(today), PATIENCE);
  }

  private askAgain(today: string): void {
    if (!this.ready) {
      this.post({ type: "open", view: this.view, today });
      return;
    }
    for (const [monday, arrived] of this.weeks) {
      if (!arrived) this.post({ type: "week", view: this.view, monday });
    }
  }

  close(): void {
    clearInterval(this.asking);
    for (const [leaf, draft] of this.drafts) {
      this.flush(leaf, true);
      clearTimeout(draft.timer);
      clearTimeout(draft.patience);
    }
    this.drafts.clear();
    this.ready = false;
    this.post({ type: "close", view: this.view });
  }

  body(leaf: string): Body {
    const draft = this.drafts.get(leaf);
    if (draft && (draft.dirty || draft.flown)) return { text: draft.text, ink: { ...draft.ink } };
    return this.leaves.get(leaf)?.body ?? BLANK;
  }

  has(leaf: string): boolean {
    if (!this.ready) return false;
    return leaf.startsWith("day:") ? this.weeks.get(mondayOf(leaf.slice(4))) === true : true;
  }

  week(monday: string): void {
    if (this.weeks.has(monday)) return;
    this.weeks.set(monday, false);
    this.post({ type: "week", view: this.view, monday });
  }

  edited(leaf: string, text: string, ink: Readonly<Record<string, Ink>>, drew: boolean): boolean {
    const known = this.drafts.get(leaf);
    const drawn = (known?.drew ?? false) || drew;
    const was = known?.flown?.text ?? known?.was;
    const longest: Edit = {
      type: "edit",
      view: this.view,
      leaf,
      seq: Number.MAX_SAFE_INTEGER,
      base: Number.MAX_SAFE_INTEGER,
      text,
      ...(was === undefined ? {} : { was }),
      ...(drawn ? { ink } : {}),
    };
    if (!fits(longest)) return false;
    const draft = known ?? {
      text,
      ink,
      drew: false,
      dirty: false,
      flown: undefined,
      was: undefined,
      timer: undefined,
      patience: undefined,
    };
    this.drafts.set(leaf, draft);
    Object.assign(draft, { text, ink, dirty: true, drew: drawn });
    clearTimeout(draft.timer);
    draft.timer = setTimeout(() => this.flush(leaf), QUIET);
    return true;
  }

  flush(leaf: string, now = false): void {
    const draft = this.drafts.get(leaf);
    if (!draft?.dirty || (draft.flown && !now)) return;
    clearTimeout(draft.timer);
    const was = draft.flown?.text ?? draft.was;
    this.seq += 1;
    const edit: Edit = {
      type: "edit",
      view: this.view,
      leaf,
      seq: this.seq,
      base: this.leaves.get(leaf)?.rev ?? 1,
      text: draft.text.toWellFormed(),
      ...(was === undefined ? {} : { was }),
      ...(draft.drew ? { ink: { ...draft.ink } } : {}),
    };
    Object.assign(draft, { dirty: false, drew: false, flown: edit, was: undefined });
    this.send(leaf, edit);
  }

  private send(leaf: string, edit: Edit): void {
    const draft = this.drafts.get(leaf);
    if (!draft) return;
    clearTimeout(draft.patience);
    draft.patience = setTimeout(() => this.again(leaf), PATIENCE);
    this.post(edit);
  }

  private again(leaf: string): void {
    const edit = this.drafts.get(leaf)?.flown;
    if (edit) this.send(leaf, edit);
  }

  list(pages: PageEntry[]): boolean {
    if (!this.ready) return false;
    this.keepPages(pages);
    this.post({ type: "pages", view: this.view, base: this.pagesRev, pages });
    return true;
  }

  private keepPages(pages: PageEntry[]): void {
    this.pages = pages;
    const kept = new Set(pages.map((page) => `page:${page.id}`));
    for (const leaf of new Set([...this.leaves.keys(), ...this.drafts.keys()])) {
      if (!leaf.startsWith("page:") || kept.has(leaf)) continue;
      this.forget(leaf);
      this.leaves.delete(leaf);
    }
  }

  private forget(leaf: string): void {
    const draft = this.drafts.get(leaf);
    clearTimeout(draft?.timer);
    clearTimeout(draft?.patience);
    this.drafts.delete(leaf);
  }

  take(message: ToView): void {
    if ("to" in message && message.to !== this.view) return;
    switch (message.type) {
      case "book":
        this.pages = message.pages;
        this.pagesRev = message.rev;
        this.suggestions = message.suggestions;
        for (const leaf of [...this.leaves.keys()]) {
          if (!this.drafts.has(leaf) && !message.leaves.some((state) => state.leaf === leaf))
            this.leaves.delete(leaf);
        }
        for (const monday of this.weeks.keys()) {
          if (monday === this.thisWeek) continue;
          this.weeks.set(monday, false);
          this.post({ type: "week", view: this.view, monday });
        }
        this.weeks.set(this.thisWeek, true);
        this.ready = true;
        this.full = message.full;
        this.keep(message.leaves);
        this.hooks.listed();
        break;
      case "week":
        if (!this.ready || this.weeks.get(message.monday) !== false) break;
        this.weeks.set(message.monday, true);
        this.keep(message.leaves);
        this.hooks.arrived(message.monday);
        break;
      case "leaf": {
        const draft = this.drafts.get(message.leaf);
        if ((this.leaves.get(message.leaf)?.rev ?? 0) >= message.rev) break;
        if (draft?.dirty || draft?.flown) break;
        this.leaves.set(message.leaf, { rev: message.rev, body: message.body });
        this.hooks.changed(message.leaf);
        break;
      }
      case "saved": {
        const draft = this.drafts.get(message.leaf);
        const flown = draft?.flown;
        if (!draft || flown?.seq !== message.seq) break;
        const body = message.body ?? { text: flown.text, ink: { ...draft.ink } };
        this.leaves.set(message.leaf, { rev: message.rev, body });
        clearTimeout(draft.patience);
        draft.flown = undefined;
        if (draft.dirty) {
          if (message.body) draft.was = flown.text;
          this.flush(message.leaf);
        } else {
          this.drafts.delete(message.leaf);
          if (message.body) this.hooks.changed(message.leaf);
        }
        break;
      }
      case "full":
        if (this.drafts.get(message.leaf)?.flown?.seq !== message.seq) break;
        this.leaves.set(message.leaf, { rev: message.rev, body: message.body });
        this.forget(message.leaf);
        this.hooks.changed(message.leaf);
        this.hooks.full(message.leaf);
        break;
      case "pages":
        if (message.rev <= this.pagesRev) break;
        this.keepPages(message.pages);
        this.pagesRev = message.rev;
        this.hooks.listed();
        break;
      case "suggestions":
        this.suggestions = message.names;
        this.hooks.listed();
        break;
      case "room":
        this.full = message.full;
        this.hooks.room();
        break;
    }
  }

  private keep(leaves: readonly LeafState[]): void {
    for (const { leaf, rev, body } of leaves) {
      const draft = this.drafts.get(leaf);
      if (draft?.dirty || draft?.flown) continue;
      const shown = this.leaves.get(leaf)?.body;
      this.leaves.set(leaf, { rev, body });
      if (!same(shown, body)) this.hooks.changed(leaf);
    }
  }
}
