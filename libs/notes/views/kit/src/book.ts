import {
  type Body,
  type DayEntry,
  type FileMeta,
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
const TIMESTAMP_SYNC_GAP = 30_000;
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

export interface LoadedFile {
  readonly id: string;
  readonly name: string;
  readonly mime: string;
  readonly size: number;
  readonly data: string;
}

interface Draft {
  text: string;
  ink: Readonly<Record<string, Ink>>;
  files: Readonly<Record<string, FileMeta>>;
  drew: boolean;
  filesChanged: boolean;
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
  fileLoaded(id: string): void;
  searched(query: string, leaves: readonly string[]): void;
}

const BLANK: Body = { text: "", ink: {}, files: {} };

function sameFiles(
  one: Readonly<Record<string, FileMeta>> | undefined,
  other: Readonly<Record<string, FileMeta>> | undefined,
): boolean {
  const a = one ?? {};
  const b = other ?? {};
  const keys = Object.keys(a);
  if (keys.length !== Object.keys(b).length) return false;
  return keys.every((k) => {
    const x = a[k];
    const y = b[k];
    return (
      x &&
      y &&
      x.name === y.name &&
      x.mime === y.mime &&
      x.size === y.size &&
      x.localPath === y.localPath
    );
  });
}

function same(one: Body | undefined, other: Body): boolean {
  return (
    one?.text === other.text && sameInks(one.ink, other.ink) && sameFiles(one.files, other.files)
  );
}

function samePages(one: readonly PageEntry[], other: readonly PageEntry[]): boolean {
  return (
    one.length === other.length &&
    one.every((page, at) => {
      const theirs = other[at];
      return (
        page.id === theirs?.id &&
        page.name === theirs.name &&
        page.kind === theirs.kind &&
        page.pinned === theirs.pinned &&
        page.category === theirs.category &&
        page.createdAt === theirs.createdAt &&
        page.updatedAt === theirs.updatedAt
      );
    })
  );
}

function sameStrings(one: readonly string[], other: readonly string[]): boolean {
  return one.length === other.length && one.every((v, i) => v === other[i]);
}

const utf8 = new TextEncoder();

// A UTF-16 unit is at most three bytes of UTF-8, and JSON writes some as six, so an edit without drawings is
// measured only when its words come near the limit.
function fits(edit: Edit): boolean {
  const words = edit.text.length + (edit.was?.length ?? 0);
  if (!edit.ink && !edit.files && words * 6 + ENVELOPE <= MOST_FRAME_BYTES) return true;
  const json = JSON.stringify(edit);
  return json.length * 3 <= MOST_FRAME_BYTES || utf8.encode(json).length <= MOST_FRAME_BYTES;
}

export class Book {
  readonly view = crypto.randomUUID();
  pages: PageEntry[] = [];
  categories: string[] = [];
  days: DayEntry[] = [];
  ready = false;
  full = false;
  /** Why the writing stays on this device, while some of it waits. */
  held: Reach | undefined;
  private pagesRev = 1;
  private seq = 0;
  private readonly leaves = new Map<string, { rev: number; body: Body }>();
  private readonly drafts = new Map<string, Draft>();
  private readonly weeks = new Map<string, boolean>();
  private readonly fileCache = new Map<string, LoadedFile>();
  private readonly requestedFiles = new Set<string>();
  private readonly pendingFileSaves = new Map<
    string,
    { resolve: (ok: boolean) => void; timer: ReturnType<typeof setTimeout> }
  >();
  private readonly requestedLeaves = new Set<string>();
  private readonly syncedUpdatedAt = new Map<string, number>();
  private timestampFlush: ReturnType<typeof setTimeout> | undefined;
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
    this.requestedFiles.clear();
    this.requestedLeaves.clear();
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
    if (this.timestampFlush !== undefined) {
      clearTimeout(this.timestampFlush);
      this.timestampFlush = undefined;
      this.list(this.pages, false);
    }
    this.sendList();
    for (const leaf of this.drafts.keys()) this.flush(leaf, true);
    for (const [id, pending] of this.pendingFileSaves) {
      clearTimeout(pending.timer);
      pending.resolve(false);
      this.pendingFileSaves.delete(id);
    }
    this.post({ type: "close", view: this.view });
  }

  body(leaf: string): Body {
    const draft = this.drafts.get(leaf);
    if (draft && (draft.dirty || draft.flown)) {
      return { text: draft.text, ink: { ...draft.ink }, files: { ...draft.files } };
    }
    return this.leaves.get(leaf)?.body ?? BLANK;
  }

  has(leaf: string): boolean {
    if (!this.ready) return false;
    if (leaf.startsWith("day:")) return this.weeks.get(mondayOf(leaf.slice(4))) === true;
    if (this.leaves.has(leaf) || this.drafts.has(leaf)) return true;
    const id = leaf.slice(5);
    if (!this.pages.some((p) => p.id === id)) return false;
    if (!this.requestedLeaves.has(leaf)) {
      this.requestedLeaves.add(leaf);
      this.post({ type: "getLeaf", view: this.view, leaf });
    }
    return false;
  }

  canFitText(leaf: string, text: string): boolean {
    return fits({
      type: "edit",
      view: this.view,
      leaf,
      seq: Number.MAX_SAFE_INTEGER,
      base: Number.MAX_SAFE_INTEGER,
      text,
    });
  }

  week(monday: string): void {
    if (this.weeks.has(monday)) return;
    this.weeks.set(monday, false);
    this.post({ type: "week", view: this.view, monday });
  }

  file(id: string): LoadedFile | undefined {
    const cached = this.fileCache.get(id);
    if (cached) return cached;
    if (this.ready && !this.requestedFiles.has(id)) {
      this.requestedFiles.add(id);
      this.post({ type: "getFile", view: this.view, id });
    }
    return undefined;
  }

  putFile(id: string, name: string, mime: string, size: number, data: string): Promise<boolean> {
    if (!data) return Promise.resolve(false);
    this.fileCache.set(id, { id, name, mime, size, data });
    return new Promise((resolve) => {
      const existing = this.pendingFileSaves.get(id);
      if (existing) {
        clearTimeout(existing.timer);
        existing.resolve(false);
      }
      const timer = setTimeout(() => {
        if (this.pendingFileSaves.delete(id)) resolve(false);
      }, 8000);
      this.pendingFileSaves.set(id, { resolve, timer });
      this.post({ type: "putFile", view: this.view, id, name, mime, size, data });
    });
  }

  search(query: string): void {
    if (!this.ready) return;
    this.post({ type: "search", view: this.view, query });
  }

  edited(
    leaf: string,
    text: string,
    ink: Readonly<Record<string, Ink>>,
    files: Readonly<Record<string, FileMeta>>,
    drew: boolean,
    filesChanged = false,
  ): boolean {
    const known = this.drafts.get(leaf);
    const drawn = (known?.drew ?? false) || drew;
    const fChanged = (known?.filesChanged ?? false) || filesChanged;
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
      ...(fChanged ? { files } : {}),
    };
    if (!fits(longest)) return false;
    const draft = known ?? {
      text,
      ink,
      files,
      drew: false,
      filesChanged: false,
      dirty: false,
      flown: undefined,
      was: undefined,
      save: undefined,
      patience: undefined,
    };
    this.drafts.set(leaf, draft);
    Object.assign(draft, { text, ink, files, dirty: true, drew: drawn, filesChanged: fChanged });
    if (!draft.flown) draft.save = afterTyping(draft.save, () => this.flush(leaf));

    if (leaf.startsWith("page:")) {
      const id = leaf.slice(5);
      const now = Date.now();
      const target = this.pages.find((p) => p.id === id);
      if (target) {
        const updatedPages = this.pages.map((p) =>
          p.id === id ? { ...p, createdAt: p.createdAt || now, updatedAt: now } : p,
        );
        this.pages = updatedPages;
        const lastSync = this.syncedUpdatedAt.get(id) ?? 0;
        if (now - lastSync >= TIMESTAMP_SYNC_GAP) {
          this.syncedUpdatedAt.set(id, now);
          clearTimeout(this.timestampFlush);
          this.timestampFlush = undefined;
          this.list(updatedPages, true);
        } else if (this.timestampFlush === undefined) {
          this.timestampFlush = setTimeout(() => {
            this.timestampFlush = undefined;
            this.syncedUpdatedAt.set(id, Date.now());
            this.list(this.pages, true);
          }, TIMESTAMP_SYNC_GAP);
        }
      }
    }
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
      ...(draft.filesChanged ? { files: { ...draft.files } } : {}),
    };
    Object.assign(draft, {
      dirty: false,
      drew: false,
      filesChanged: false,
      flown: edit,
      was: undefined,
    });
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

  list(pages: PageEntry[], quietly = false, categories?: string[]): boolean {
    if (!this.ready) return false;
    if (categories !== undefined) this.categories = categories;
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
    this.post({
      type: "pages",
      view: this.view,
      base: this.pagesRev,
      pages: this.pages,
      categories: this.categories,
    });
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
        this.categories = message.categories ?? [];
        this.days = message.days;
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
        this.keep(message.leaves, true);
        this.hooks.listed();
        break;
      }
      case "week":
        // The answer to `open` drops the weeks requested before, so only an answer that the view waits for counts.
        if (!this.ready || this.weeks.get(message.monday) !== false) break;
        this.weeks.set(message.monday, true);
        this.keep(message.leaves, true);
        this.hooks.arrived(message.monday);
        break;
      case "leaf": {
        this.requestedLeaves.delete(message.leaf);
        const draft = this.drafts.get(message.leaf);
        if ((this.leaves.get(message.leaf)?.rev ?? 0) > message.rev) break;
        if (
          this.leaves.has(message.leaf) &&
          (this.leaves.get(message.leaf)?.rev ?? 0) === message.rev
        ) {
          break;
        }
        if (draft?.dirty || draft?.flown) break;
        this.leaves.set(message.leaf, { rev: message.rev, body: message.body });
        this.hooks.changed(message.leaf);
        break;
      }
      case "saved": {
        const draft = this.drafts.get(message.leaf);
        const flown = draft?.flown;
        if (!draft || flown?.seq !== message.seq) break;
        const body = message.body ?? {
          text: flown.text,
          ink: { ...draft.ink },
          files: { ...draft.files },
        };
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
        const incomingCats = message.categories ?? this.categories;
        // The notebook tells this view of its own change too, which it shows already.
        if (
          waits ||
          (samePages(message.pages, this.pages) && sameStrings(incomingCats, this.categories))
        ) {
          break;
        }
        this.categories = incomingCats;
        this.keepPages(message.pages);
        this.hooks.listed();
        break;
      }
      case "days":
        this.days = message.days;
        this.hooks.listed();
        break;
      case "file":
        this.requestedFiles.delete(message.id);
        if (message.data) {
          this.fileCache.set(message.id, {
            id: message.id,
            name: message.name,
            mime: message.mime,
            size: message.size,
            data: message.data,
          });
          this.hooks.fileLoaded(message.id);
        }
        break;
      case "fileSaved": {
        const pending = this.pendingFileSaves.get(message.id);
        this.pendingFileSaves.delete(message.id);
        if (pending) {
          clearTimeout(pending.timer);
          if (!message.ok) this.fileCache.delete(message.id);
          pending.resolve(message.ok);
        }
        break;
      }
      case "searchResult":
        this.hooks.searched(message.query, message.leaves);
        break;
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

  private keep(leaves: readonly LeafState[], silent = false): void {
    for (const { leaf, rev, body } of leaves) {
      this.requestedLeaves.delete(leaf);
      const draft = this.drafts.get(leaf);
      if (draft?.dirty || draft?.flown) continue;
      const shown = this.leaves.get(leaf)?.body;
      this.leaves.set(leaf, { rev, body });
      if (!silent && !same(shown, body)) this.hooks.changed(leaf);
    }
  }
}
