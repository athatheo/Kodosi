import {
  type Body,
  type Ink,
  type LeafState,
  MOST_FRAME_BYTES,
  type PageEntry,
  type Reach,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { mondayOf } from "./dates";
import { sameInks } from "./ink";

const QUIET = 250;
const SAVE_WITHIN = 2000;
const PATIENCE = 4000;
/** More than what an edit takes besides its text and its drawings. */
const ENVELOPE = 512;

type Edit = Extract<ToNotes, { type: "edit" }>;

interface PendingSave {
  by: number;
  timer: ReturnType<typeof setTimeout>;
}

function afterTyping(pending: PendingSave | undefined, send: () => void): PendingSave {
  const now = performance.now();
  if (pending && pending.by <= now) return pending;
  const by = pending?.by ?? now + SAVE_WITHIN;
  clearTimeout(pending?.timer);
  return { by, timer: setTimeout(send, Math.min(QUIET, by - now)) };
}

interface Draft {
  text: string;
  ink: Readonly<Record<string, Ink>>;
  drew: boolean;
  dirty: boolean;
  flown: Edit | undefined;
  was: string | undefined;
  save: PendingSave | undefined;
  patience: ReturnType<typeof setTimeout> | undefined;
}

interface Hooks {
  listed(): void;
  changed(leaf: string): void;
  arrived(monday: string): void;
  full(leaf: string): void;
  room(): void;
  held(): void;
}

const BLANK: Body = { text: "", ink: {} };

function same(one: Body | undefined, other: Body): boolean {
  return one?.text === other.text && sameInks(one.ink, other.ink);
}

function samePages(one: readonly PageEntry[], other: readonly PageEntry[]): boolean {
  return (
    one.length === other.length &&
    one.every((page, at) => {
      const theirs = other[at];
      return page.id === theirs?.id && page.name === theirs.name && page.kind === theirs.kind;
    })
  );
}

const utf8 = new TextEncoder();

// A UTF-16 unit is at most three bytes of UTF-8, and JSON writes some as six, so an edit without drawings is
// measured only when its words come near the limit.
function fits(edit: Edit): boolean {
  const words = edit.text.length + (edit.was?.length ?? 0);
  if (!edit.ink && words * 6 + ENVELOPE <= MOST_FRAME_BYTES) return true;
  const json = JSON.stringify(edit);
  return json.length * 3 <= MOST_FRAME_BYTES || utf8.encode(json).length <= MOST_FRAME_BYTES;
}

export class Book {
  readonly view = crypto.randomUUID();
  pages: PageEntry[] = [];
  ready = false;
  full = false;
  /** Why the writing stays on this device, while some of it waits. */
  held: Reach | undefined;
  private pagesRev = 1;
  private seq = 0;
  private readonly leaves = new Map<string, { rev: number; body: Body }>();
  private readonly drafts = new Map<string, Draft>();
  private readonly weeks = new Map<string, boolean>();
  private thisWeek = "";
  private asking: ReturnType<typeof setInterval> | undefined;
  /** Set while a page list waits for the person to stop typing a name. */
  private listing: PendingSave | undefined;

  private readonly post: (message: ToNotes) => void;
  private readonly hooks: Hooks;

  constructor(post: (message: ToNotes) => void, hooks: Hooks) {
    this.post = post;
    this.hooks = hooks;
  }

  // What the view loaded before stays in use until the notebook answers: an edit names the revision that it
  // changed, so the notebook merges it with what changed since.
  open(today: string): void {
    this.thisWeek = mondayOf(today);
    if (!this.weeks.get(this.thisWeek)) this.weeks.set(this.thisWeek, false);
    this.post({ type: "open", view: this.view, today });
    clearInterval(this.asking);
    this.asking = setInterval(() => this.askAgain(today), PATIENCE);
  }

  reopen(today: string): void {
    this.open(today);
    for (const leaf of this.drafts.keys()) this.again(leaf);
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
    this.sendList();
    for (const leaf of this.drafts.keys()) this.flush(leaf, true);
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
      save: undefined,
      patience: undefined,
    };
    this.drafts.set(leaf, draft);
    Object.assign(draft, { text, ink, dirty: true, drew: drawn });
    if (!draft.flown) draft.save = afterTyping(draft.save, () => this.flush(leaf));
    return true;
  }

  flush(leaf: string, now = false): void {
    const draft = this.drafts.get(leaf);
    if (!draft?.dirty || (draft.flown && !now)) return;
    clearTimeout(draft.save?.timer);
    draft.save = undefined;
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

  list(pages: PageEntry[], quietly = false): boolean {
    if (!this.ready) return false;
    this.keepPages(pages);
    this.listing = afterTyping(this.listing, () => this.sendList());
    if (!quietly) this.sendList();
    return true;
  }

  // The list goes before the view takes a newer one, so that it names the list that it changed.
  private sendList(): void {
    if (this.listing === undefined) return;
    clearTimeout(this.listing.timer);
    this.listing = undefined;
    this.post({ type: "pages", view: this.view, base: this.pagesRev, pages: this.pages });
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
    clearTimeout(draft?.save?.timer);
    clearTimeout(draft?.patience);
    this.drafts.delete(leaf);
  }

  take(message: ToView): void {
    if ("to" in message && message.to !== this.view) return;
    switch (message.type) {
      case "book": {
        this.sendList();
        this.pages = message.pages;
        this.pagesRev = message.rev;
        const loaded = new Set(message.leaves.map((state) => state.leaf));
        for (const leaf of [...this.leaves.keys()]) {
          if (!this.drafts.has(leaf) && !loaded.has(leaf)) this.leaves.delete(leaf);
        }
        // The answer has this week only, so the other weeks are requested again when they are shown.
        for (const monday of [...this.weeks.keys()]) {
          if (monday !== this.thisWeek) this.weeks.delete(monday);
        }
        this.weeks.set(this.thisWeek, true);
        this.ready = true;
        this.full = message.full;
        this.held = message.unsent ? message.reach : undefined;
        this.keep(message.leaves);
        this.hooks.listed();
        break;
      }
      case "week":
        // The answer to `open` drops the weeks requested before, so only an answer that the view waits for counts.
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
      case "pages": {
        if (message.rev <= this.pagesRev) break;
        // A list of this view that still waits is the newer one, and the answer to it brings both together.
        const waits = this.listing !== undefined;
        this.sendList();
        this.pagesRev = message.rev;
        // The notebook tells this view of its own change too, which it shows already.
        if (waits || samePages(message.pages, this.pages)) break;
        this.keepPages(message.pages);
        this.hooks.listed();
        break;
      }
      case "room":
        this.full = message.full;
        this.hooks.room();
        break;
      case "sync":
        this.held = message.unsent ? message.reach : undefined;
        this.hooks.held();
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
