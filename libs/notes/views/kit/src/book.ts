import {
  type Body,
  type Changes,
  type DayEntry,
  type EditBase,
  type FileMeta,
  type Ink,
  type LeafState,
  type LeafSummary,
  MOST_EDIT_BYTES,
  MOST_EDIT_PARTS,
  MOST_FRAME_BYTES,
  MOST_VIEW_PART_BYTES,
  MOST_VIEW_PARTS,
  type PageEntry,
  type Reach,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { changes, compose, sameFiles, splice, type TextStep } from "./changes";
import { mondayOf } from "./dates";
import { PAGE, sameInk, sameInks } from "./ink";
import { parse, printSingleLine } from "./lines";
import { reanchor } from "./writing";

const QUIET = 250;
const SAVE_WITHIN = 2000;
const PATIENCE = 4000;
const CLOSE_WITHIN = 1000;
const SILENCES_BEFORE_UNSAVED = 2;
const MOST_IN_FLIGHT = 8;
const MOST_FILE_CACHE_BYTES = 4 * 1024 * 1024;
const MOST_LOCALLY_REMOVED_IDS = 128;
const TIMESTAMP_SYNC_GAP = 30_000;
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

interface Basis {
  epoch: string;
  base: EditBase;
  body: Body;
  restore?: Changes;
}

interface Flight {
  edit: Edit;
  body: Body;
  version: number;
}

interface Draft {
  origin: Basis;
  body: Body;
  version: number;
  retrySeq: number | undefined;
  next: Changes | undefined;
  pending: boolean;
  flights: Flight[];
  save: PendingSave | undefined;
  patience: ReturnType<typeof setTimeout> | undefined;
  silences: number;
  fullRebased?: boolean;
}

interface Hooks {
  listed(): void;
  changed(leaf: string): void;
  arrived(monday: string): void;
  full(leaf: string): void;
  missingFiles(leaf: string): void;
  unsaved(leaf: string): void;
  room(): void;
  held(): void;
  fileLoaded(id: string): void;
  artwork(message: Extract<ToView, { type: "gallery" | "artwork" }>): void;
  searched(query: string, leaves: readonly string[]): void;
}

const BLANK: Body = { text: "", ink: {}, files: {} };

function same(one: Body | undefined, other: Body): boolean {
  return (
    one?.text === other.text && sameInks(one.ink, other.ink) && sameFiles(one.files, other.files)
  );
}

function canRollBack(before: Body, after: Body, change: Changes): boolean {
  if (!change.ink) return true;
  if (change.files) return false;
  const { [PAGE]: page, ...drawings } = change.ink;
  const edits = Object.entries(drawings);
  if (edits.length !== 1) return false;
  const [id, ink] = edits[0]!;
  if (!ink?.sketch || ink.insert || ink.remove || ink.rows || ink.paper !== before.ink[id]?.paper)
    return false;
  if (!change.text) return page === undefined;
  // An inserted sketch brings its own marker and a blank line, but never other typing.
  const { at, remove, insert } = change.text;
  if (before.ink[id] || before.text.slice(at, at + remove).trim()) return false;
  const marker = printSingleLine({ kind: "ink", text: id });
  if (insert.trim() !== marker) return false;
  if (page === undefined) return true;
  const original = before.ink[PAGE];
  const moved = after.ink[PAGE];
  if (!original || !moved) return false;
  const expected = reanchor(original, parse(before.text), parse(after.text));
  return sameInk(expected, moved);
}

export function samePage(page: PageEntry, other: PageEntry | undefined): boolean {
  return (
    page === other ||
    (page.id === other?.id &&
      page.name === other.name &&
      page.kind === other.kind &&
      page.pinned === other.pinned &&
      page.category === other.category &&
      page.createdAt === other.createdAt &&
      page.updatedAt === other.updatedAt)
  );
}

function samePages(one: readonly PageEntry[], other: readonly PageEntry[]): boolean {
  return one.length === other.length && one.every((page, at) => samePage(page, other[at]));
}

function sameStrings(one: readonly string[], other: readonly string[]): boolean {
  return one.length === other.length && one.every((v, i) => v === other[i]);
}

const utf8 = new TextEncoder();

function oversizedFrame(edit: Edit): { json: string; bytes: number } | undefined {
  const { change } = edit;
  if (
    !edit.restore &&
    !change.ink &&
    !change.files &&
    (change.text?.insert.length ?? 0) * 6 + ENVELOPE <= MOST_FRAME_BYTES
  )
    return undefined;
  const json = JSON.stringify(edit);
  if (json.length * 3 <= MOST_FRAME_BYTES) return undefined;
  const bytes = utf8.encode(json).length;
  return bytes > MOST_FRAME_BYTES ? { json, bytes } : undefined;
}

function safeCut(text: string, end: number): number {
  if (end <= 0 || end >= text.length) return Math.max(0, Math.min(end, text.length));
  const code = text.charCodeAt(end - 1);
  return code >= 0xd800 && code <= 0xdbff ? end - 1 : end;
}

function framesOf(edit: Edit): readonly ToNotes[] | undefined {
  const large = oversizedFrame(edit);
  return large ? splitFrame(edit, large) : [edit];
}

function splitFrame(
  edit: Edit,
  { json, bytes }: { json: string; bytes: number },
): readonly ToNotes[] | undefined {
  if (bytes > MOST_EDIT_BYTES) return undefined;
  const chunks: string[] = [];
  let at = 0;
  const probe = (part: string) =>
    utf8.encode(
      JSON.stringify({
        type: "editPart",
        view: edit.view,
        leaf: edit.leaf,
        seq: edit.seq,
        epoch: edit.epoch,
        index: MOST_EDIT_PARTS,
        total: MOST_EDIT_PARTS,
        part,
      }),
    ).length <= MOST_FRAME_BYTES;

  while (at < json.length) {
    if (chunks.length >= MOST_EDIT_PARTS) return undefined;
    let end = safeCut(json, Math.min(json.length, at + MOST_FRAME_BYTES - ENVELOPE));
    if (end <= at) return undefined;
    if (!probe(json.slice(at, end))) {
      let low = at;
      let high = end;
      while (low < high) {
        const mid = safeCut(json, Math.ceil((low + high) / 2));
        if (mid <= low) break;
        if (probe(json.slice(at, mid))) low = mid;
        else high = mid - 1;
      }
      if (low <= at) return undefined;
      end = low;
    }
    chunks.push(json.slice(at, end));
    at = end;
  }
  const total = chunks.length;
  if (total < 2 || total > MOST_EDIT_PARTS) return undefined;
  return chunks.map((part, index) => ({
    type: "editPart",
    view: edit.view,
    leaf: edit.leaf,
    seq: edit.seq,
    epoch: edit.epoch,
    index,
    total,
    part,
  }));
}

export class Book {
  readonly view = crypto.randomUUID();
  pages: PageEntry[] = [];
  categories: string[] = [];
  days: DayEntry[] = [];
  ready = false;
  full = false;
  oversized: string | undefined;
  held: Reach | undefined;
  private pagesRev = 1;
  private epoch = "";
  private seq = 0;
  private version = 0;
  private readonly leaves = new Map<string, { epoch: string; rev: number; body: Body }>();
  private previews: Record<string, LeafSummary> = {};
  private readonly drafts = new Map<string, Draft>();
  private transfers = 0;
  private closing: ReturnType<typeof setTimeout> | undefined;
  private onSettled: (() => void) | undefined;
  private readonly failed = new Set<string>();
  private readonly weeks = new Map<string, boolean>();
  private readonly deferred = new Set<string>();
  private receiving: { id: number; total: number; parts: string[] } | undefined;
  private readonly fileCache = new Map<string, LoadedFile>();
  private fileCacheBytes = 0;
  private readonly locallyRemovedFiles = new Set<string>();
  private readonly requestedFiles = new Set<string>();
  private readonly pendingFileSaves = new Map<
    string,
    { resolve: (ok: boolean) => void; timer: ReturnType<typeof setTimeout> }
  >();
  private readonly pendingLeafLoads = new Map<
    string,
    { resolve: (ok: boolean) => void; timer: ReturnType<typeof setTimeout> }[]
  >();
  private readonly pendingSaveWaiters = new Map<
    string,
    {
      version: number;
      resolve: (ok: boolean) => void;
      timer: ReturnType<typeof setTimeout>;
    }[]
  >();
  private readonly requestedLeaves = new Set<string>();
  private readonly syncedUpdatedAt = new Map<string, number>();
  private timestampFlush: ReturnType<typeof setTimeout> | undefined;
  private thisWeek = "";
  private asking: ReturnType<typeof setInterval> | undefined;
  private openToday = "";
  private listing: PendingSave | undefined;

  private readonly post: (message: ToNotes) => void;
  private readonly hooks: Hooks;

  constructor(post: (message: ToNotes) => void, hooks: Hooks) {
    this.post = post;
    this.hooks = hooks;
  }

  open(today: string): void {
    clearTimeout(this.closing);
    this.closing = undefined;
    this.openToday = today;
    this.thisWeek = mondayOf(today);
    if (!this.weeks.get(this.thisWeek)) this.weeks.set(this.thisWeek, false);
    this.post({ type: "open", view: this.view, today });
    this.startAsking();
  }

  reopen(today: string): void {
    this.receiving = undefined;
    this.requestedFiles.clear();
    this.requestedLeaves.clear();
    this.open(today);
    for (const leaf of this.drafts.keys()) this.again(leaf);
  }

  private startAsking(): void {
    clearInterval(this.asking);
    this.asking = setInterval(() => this.askAgain(), PATIENCE);
  }

  private askAgain(): void {
    if (!this.ready) {
      this.post({ type: "open", view: this.view, today: this.openToday });
      return;
    }
    let pending = false;
    for (const [monday, arrived] of this.weeks) {
      if (!arrived) {
        pending = true;
        this.post({ type: "week", view: this.view, monday });
      }
    }
    for (const leaf of this.requestedLeaves) {
      pending = true;
      this.post({ type: "getLeaf", view: this.view, leaf });
    }
    if (!pending) {
      clearInterval(this.asking);
      this.asking = undefined;
    }
  }

  close(): void {
    clearInterval(this.asking);
    this.asking = undefined;
    if (this.timestampFlush !== undefined) {
      clearTimeout(this.timestampFlush);
      this.timestampFlush = undefined;
      this.list(this.pages, false);
    }
    this.sendList();
    for (const leaf of this.drafts.keys()) this.flush(leaf, true, true);
    this.requestedLeaves.clear();
    this.requestedFiles.clear();
    for (const [leaf, waiters] of this.pendingLeafLoads) {
      for (const w of waiters) {
        clearTimeout(w.timer);
        w.resolve(false);
      }
      this.pendingLeafLoads.delete(leaf);
    }
    if (this.transfers) {
      this.closing ??= setTimeout(() => this.unsubscribe(), CLOSE_WITHIN);
    } else {
      this.unsubscribe();
    }
  }

  private unsubscribe(): void {
    clearTimeout(this.closing);
    this.closing = undefined;
    this.post({ type: "close", view: this.view });
  }

  async transfer(work: Promise<void>): Promise<void> {
    this.transfers++;
    try {
      await work;
    } finally {
      this.transfers--;
      if (!this.transfers && this.closing !== undefined) this.unsubscribe();
      this.checkSaves();
    }
  }

  // A closed view may still have to answer a rebase. The native owner
  // keeps delivering replies until this fires or its teardown deadline.
  afterSaves(done: () => void): void {
    this.onSettled = done;
    this.checkSaves();
  }

  private checkSaves(): void {
    const done = this.onSettled;
    if (!done || this.transfers) return;
    for (const draft of this.drafts.values()) {
      if (draft.pending || draft.flights.length) return;
    }
    this.onSettled = undefined;
    done();
  }

  body(leaf: string): Body {
    return this.drafts.get(leaf)?.body ?? this.leaves.get(leaf)?.body ?? BLANK;
  }

  preview(leaf: string): LeafSummary | undefined {
    if (this.drafts.has(leaf) || this.leaves.has(leaf)) return undefined;
    return leaf.startsWith("day:")
      ? this.days.find((entry) => entry.day === leaf.slice(4))
      : this.previews[leaf];
  }

  isLoaded(leaf: string): boolean {
    if (!this.ready) return false;
    if (leaf.startsWith("day:")) {
      if (!this.weeks.get(mondayOf(leaf.slice(4)))) return false;
      if (!this.deferred.has(leaf)) return true;
    }
    return this.leaves.has(leaf) || this.drafts.has(leaf);
  }

  has(leaf: string): boolean {
    if (!this.ready) return false;
    if (this.isLoaded(leaf)) return true;
    if (leaf.startsWith("day:")) {
      if (!this.weeks.get(mondayOf(leaf.slice(4)))) return false;
    } else if (!this.pages.some((p) => p.id === leaf.slice(5))) return false;
    if (!this.requestedLeaves.has(leaf)) {
      this.requestedLeaves.add(leaf);
      this.post({ type: "getLeaf", view: this.view, leaf });
      if (this.asking === undefined) this.startAsking();
    }
    return false;
  }

  ensureLoaded(leaf: string, timeoutMs = 4000): Promise<boolean> {
    if (this.isLoaded(leaf)) return Promise.resolve(true);
    if (!this.ready) return Promise.resolve(false);
    if (leaf.startsWith("day:")) {
      this.week(mondayOf(leaf.slice(4)));
      this.has(leaf);
    } else if (!this.has(leaf) && !this.pages.some((p) => `page:${p.id}` === leaf)) {
      return Promise.resolve(false);
    }
    return new Promise((resolve) => {
      const entry = {
        resolve,
        timer: setTimeout(() => {
          const list = this.pendingLeafLoads.get(leaf);
          if (list) {
            const next = list.filter((w) => w !== entry);
            if (next.length) this.pendingLeafLoads.set(leaf, next);
            else {
              this.pendingLeafLoads.delete(leaf);
              this.requestedLeaves.delete(leaf);
            }
          }
          resolve(false);
        }, timeoutMs),
      };
      const list = this.pendingLeafLoads.get(leaf) ?? [];
      list.push(entry);
      this.pendingLeafLoads.set(leaf, list);
    });
  }

  private settleLeafWaiters(leaf: string, ok: boolean): void {
    const waiters = this.pendingLeafLoads.get(leaf);
    if (!waiters) return;
    this.pendingLeafLoads.delete(leaf);
    for (const w of waiters) {
      clearTimeout(w.timer);
      w.resolve(ok);
    }
  }

  hasFailed(leaf: string): boolean {
    return this.failed.has(leaf) || this.isUnanswered(this.drafts.get(leaf));
  }

  private isUnanswered(draft: Draft | undefined): boolean {
    return (draft?.silences ?? 0) >= SILENCES_BEFORE_UNSAVED;
  }

  private answered(leaf: string, draft: Draft): void {
    const wasUnanswered = this.isUnanswered(draft);
    draft.silences = 0;
    if (wasUnanswered) this.hooks.unsaved(leaf);
  }

  discardDraft(leaf: string): void {
    const draft = this.drafts.get(leaf);
    if (draft) {
      this.forget(leaf);
      this.settleSaveWaiters(leaf, draft.version, false);
    }
    if (this.failed.delete(leaf)) this.hooks.unsaved(leaf);
  }

  private settleSaveWaiters(leaf: string, version: number, ok: boolean): void {
    const waiters = this.pendingSaveWaiters.get(leaf);
    if (!waiters) return;
    const remaining: typeof waiters = [];
    for (const w of waiters) {
      if (w.version <= version) {
        clearTimeout(w.timer);
        w.resolve(ok);
      } else {
        remaining.push(w);
      }
    }
    if (remaining.length) this.pendingSaveWaiters.set(leaf, remaining);
    else this.pendingSaveWaiters.delete(leaf);
  }

  private cacheFile(file: LoadedFile): void {
    const existing = this.fileCache.get(file.id);
    if (existing) {
      this.fileCacheBytes -= existing.data.length;
      this.fileCache.delete(file.id);
    }
    this.fileCache.set(file.id, file);
    this.fileCacheBytes += file.data.length;
    while (this.fileCacheBytes > MOST_FILE_CACHE_BYTES && this.fileCache.size > 1) {
      const oldest = this.fileCache.entries().next().value;
      if (!oldest) break;
      this.fileCache.delete(oldest[0]);
      this.fileCacheBytes -= oldest[1].data.length;
    }
  }

  private uncacheFile(id: string): void {
    const existing = this.fileCache.get(id);
    if (!existing) return;
    this.fileCache.delete(id);
    this.fileCacheBytes -= existing.data.length;
  }

  private noteRemovedFile(id: string): void {
    this.locallyRemovedFiles.delete(id);
    this.locallyRemovedFiles.add(id);
    while (this.locallyRemovedFiles.size > MOST_LOCALLY_REMOVED_IDS) {
      const oldest = this.locallyRemovedFiles.values().next().value;
      if (oldest === undefined) break;
      this.locallyRemovedFiles.delete(oldest);
    }
  }

  dropFile(id: string): void {
    this.uncacheFile(id);
    this.locallyRemovedFiles.delete(id);
    this.requestedFiles.delete(id);
    if (this.ready) this.post({ type: "dropFile", id });
  }

  saveAndWait(
    leaf: string,
    text: string,
    ink: Readonly<Record<string, Ink>>,
    files: Readonly<Record<string, FileMeta>>,
    timeoutMs = 8000,
  ): Promise<"saved" | "rejected" | "pending"> {
    if (!this.edited(leaf, text, ink, files)) {
      return Promise.resolve("rejected");
    }
    const version = this.drafts.get(leaf)?.version;
    if (version === undefined) return Promise.resolve("saved");
    return new Promise((resolve) => {
      const entry = {
        version,
        resolve: (ok: boolean) => resolve(ok ? "saved" : "rejected"),
        timer: setTimeout(() => {
          const list = this.pendingSaveWaiters.get(leaf);
          if (list) {
            const next = list.filter((w) => w !== entry);
            if (next.length) this.pendingSaveWaiters.set(leaf, next);
            else this.pendingSaveWaiters.delete(leaf);
          }
          // A missing receipt does not authorize deleting the page or its files.
          resolve("pending");
        }, timeoutMs),
      };
      const list = this.pendingSaveWaiters.get(leaf) ?? [];
      list.push(entry);
      this.pendingSaveWaiters.set(leaf, list);
      this.flush(leaf);
    });
  }

  canFitText(leaf: string, text: string): boolean {
    const basis = this.basis(leaf);
    const words = splice(basis.body.text, text.toWellFormed());
    return (
      framesOf(this.edit(leaf, this.seq + 1, basis, words ? { text: words } : {})) !== undefined
    );
  }

  week(monday: string): void {
    if (this.weeks.has(monday)) return;
    this.weeks.set(monday, false);
    this.post({ type: "week", view: this.view, monday });
    if (this.asking === undefined) this.startAsking();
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
    this.cacheFile({ id, name, mime, size, data });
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

  artwork(request: number, id?: string): void {
    if (this.ready) this.post({ type: "artwork", view: this.view, request, ...(id && { id }) });
  }

  edited(
    leaf: string,
    text: string,
    ink: Readonly<Record<string, Ink>>,
    files: Readonly<Record<string, FileMeta>>,
    step?: TextStep,
  ): boolean {
    const known = this.drafts.get(leaf);
    let basis = this.basis(leaf);
    const current = (known?.body ?? basis.body).text;
    const direct = step && step.before === current;
    const body = { text: direct || text === current ? text : text.toWellFormed(), ink, files };

    let next: Changes | undefined;
    if (!known || known.next !== undefined || !known.pending) {
      let change = changes(
        basis.body,
        body,
        direct ? compose(known?.next?.text, step.splice, body.text) : undefined,
      );
      let probe = this.edit(leaf, this.seq + 1, basis, change);
      let large = oversizedFrame(probe);
      if (large && known?.next && known.flights.length < MOST_IN_FLIGHT) {
        this.flush(leaf, true);
        basis = this.basis(leaf);
        change = changes(basis.body, body);
        probe = this.edit(leaf, this.seq + 1, basis, change);
        large = oversizedFrame(probe);
      }
      if (!large) {
        next = change;
      } else if (!change.ink && !splitFrame(probe, large)) {
        this.hooks.full(leaf);
        return false;
      }
    }

    const prevFiles = this.body(leaf).files;
    if (prevFiles !== files) {
      for (const id of Object.keys(prevFiles)) {
        if (!(id in files)) this.noteRemovedFile(id);
      }
      for (const id of Object.keys(files)) {
        if (id in prevFiles || !this.locallyRemovedFiles.has(id)) continue;
        const cached = this.fileCache.get(id);
        if (cached?.data) {
          void this.putFile(cached.id, cached.name, cached.mime, cached.size, cached.data);
        }
      }
    }

    const version = ++this.version;
    const draft = known ?? {
      origin: basis,
      body,
      version,
      retrySeq: undefined,
      next: undefined,
      pending: false,
      flights: [],
      save: undefined,
      patience: undefined,
      silences: 0,
    };
    this.drafts.set(leaf, draft);
    Object.assign(draft, {
      body,
      version,
      retrySeq: undefined,
      next,
      pending: true,
      fullRebased: false,
    });
    if (this.failed.delete(leaf)) this.hooks.unsaved(leaf);
    if (!draft.flights.length) {
      if (next?.ink || (!next && !sameInks(basis.body.ink, ink))) this.flush(leaf);
      else draft.save = afterTyping(draft.save, () => this.flush(leaf));
    }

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

  flush(leaf: string, now = false, closing = false): void {
    const draft = this.drafts.get(leaf);
    if (!draft?.pending) return;
    if (!closing && draft.flights.length >= MOST_IN_FLIGHT) return;
    if (!now && draft.flights.length) return;
    clearTimeout(draft.save?.timer);
    draft.save = undefined;

    const basis = this.basis(leaf);
    const change = draft.next ?? changes(basis.body, draft.body);
    if (!basis.restore && !change.text && !change.ink && !change.files) {
      draft.next = undefined;
      draft.pending = false;
      if (!draft.flights.length) {
        this.drafts.delete(leaf);
        this.settleSaveWaiters(leaf, draft.version, true);
      }
      return;
    }

    const sendSeq = draft.retrySeq ?? ++this.seq;
    const edit = this.edit(leaf, sendSeq, basis, change);
    const frames = framesOf(edit);
    if (!frames) {
      this.failed.add(leaf);
      this.hooks.unsaved(leaf);
      this.settleSaveWaiters(leaf, draft.version, false);
      return;
    }
    draft.retrySeq = undefined;
    draft.next = undefined;
    draft.pending = false;
    draft.flights.push({ edit, body: draft.body, version: draft.version });
    this.send(leaf, frames);
  }

  private basis(leaf: string): Basis {
    const draft = this.drafts.get(leaf);
    const flight = draft?.flights.at(-1);
    if (flight)
      return { epoch: flight.edit.epoch, base: { after: flight.edit.seq }, body: flight.body };
    const known = this.leaves.get(leaf);
    return (
      draft?.origin ?? {
        epoch: known?.epoch ?? this.epoch,
        base: known?.rev ?? 1,
        body: known?.body ?? BLANK,
      }
    );
  }

  private edit(leaf: string, seq: number, { epoch, base, restore }: Basis, change: Changes): Edit {
    return {
      type: "edit",
      view: this.view,
      leaf,
      seq,
      epoch,
      base,
      ...(restore && { restore }),
      change,
    };
  }

  private send(leaf: string, frames: readonly ToNotes[]): void {
    const draft = this.drafts.get(leaf);
    if (!draft) return;
    clearTimeout(draft.patience);
    draft.patience = setTimeout(() => this.again(leaf), PATIENCE);
    for (const frame of frames) this.post(frame);
  }

  again(leaf: string): void {
    const draft = this.drafts.get(leaf);
    if (!draft) return;
    if (draft.flights.length) {
      clearTimeout(draft.patience);
      draft.patience = setTimeout(() => this.again(leaf), PATIENCE);
      draft.silences += 1;
      if (draft.silences === SILENCES_BEFORE_UNSAVED) this.hooks.unsaved(leaf);
      for (const flight of draft.flights) {
        const frames = framesOf(flight.edit);
        if (frames) for (const frame of frames) this.post(frame);
      }
    } else if (draft.pending) {
      this.flush(leaf);
    }
  }

  list(pages: PageEntry[], quietly = false, categories?: string[]): boolean {
    if (!this.ready) return false;
    if (categories !== undefined) this.categories = categories;
    this.keepPages(pages);
    this.listing = afterTyping(this.listing, () => this.sendList());
    if (!quietly) this.sendList();
    return true;
  }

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
    this.failed.delete(leaf);
  }

  take(message: ToView): void {
    if (message.type === "part") {
      const { id, index, total, part } = message;
      const reply = index === 0 ? { id, total, parts: [] as string[] } : this.receiving;
      this.receiving = undefined;
      if (
        !reply ||
        reply.id !== id ||
        reply.total !== total ||
        total < 2 ||
        total > MOST_VIEW_PARTS ||
        index !== reply.parts.length ||
        part.length > MOST_VIEW_PART_BYTES
      )
        return;
      reply.parts.push(part);
      if (reply.parts.length < total) {
        this.receiving = reply;
        return;
      }
      const complete = JSON.parse(reply.parts.join("")) as ToView;
      if (complete.type !== "part") this.take(complete);
      return;
    }
    this.receiving = undefined;
    if ("to" in message && message.to !== this.view) return;
    switch (message.type) {
      case "book": {
        this.sendList();
        this.epoch = message.epoch;
        this.pages = message.pages;
        this.categories = message.categories ?? [];
        this.days = message.days;
        this.previews = message.previews ?? {};
        this.pagesRev = message.rev;
        const loaded = new Set(message.leaves.map((state) => state.leaf));
        for (const leaf of [...this.leaves.keys()]) {
          if (!this.drafts.has(leaf) && !loaded.has(leaf)) this.leaves.delete(leaf);
        }
        this.weeks.clear();
        this.deferred.clear();
        if (message.week === this.thisWeek) this.weeks.set(this.thisWeek, true);
        this.ready = true;
        this.full = message.full;
        this.oversized = message.oversized;
        this.held = message.unsent ? message.reach : undefined;
        this.keep(message.leaves, true);
        if (message.week !== this.thisWeek) this.week(this.thisWeek);
        this.hooks.listed();
        break;
      }
      case "week":
        if (!this.ready || this.weeks.get(message.monday) !== false) break;
        this.weeks.set(message.monday, true);
        for (const leaf of message.deferred) this.deferred.add(leaf);
        this.keep(message.leaves, true);
        for (const leaf of [...this.pendingLeafLoads.keys()]) {
          if (
            leaf.startsWith("day:") &&
            mondayOf(leaf.slice(4)) === message.monday &&
            this.has(leaf)
          ) {
            this.settleLeafWaiters(leaf, true);
          }
        }
        this.hooks.arrived(message.monday);
        break;
      case "leaf": {
        this.requestedLeaves.delete(message.leaf);
        const draft = this.drafts.get(message.leaf);
        const known = this.leaves.get(message.leaf);
        if (known?.epoch === this.epoch && known.rev >= message.rev) {
          this.settleLeafWaiters(message.leaf, true);
          break;
        }
        this.leaves.set(message.leaf, { epoch: this.epoch, rev: message.rev, body: message.body });
        this.settleLeafWaiters(message.leaf, true);
        if (!draft) this.hooks.changed(message.leaf);
        break;
      }
      case "saved": {
        const draft = this.drafts.get(message.leaf);
        const index = draft?.flights.findIndex((f) => f.edit.seq === message.seq) ?? -1;
        const flight = draft?.flights[index];
        if (!draft || !flight) break;
        const body = message.body ?? flight.body;
        const known = this.leaves.get(message.leaf);
        const newer = known?.epoch === message.epoch && known.rev > message.rev;
        if (!newer) this.leaves.set(message.leaf, { epoch: message.epoch, rev: message.rev, body });
        draft.flights.splice(0, index + 1);
        draft.origin = {
          epoch: message.epoch,
          base: message.body ? { after: message.seq } : message.rev,
          body: flight.body,
        };
        if (flight.version > 0) this.settleSaveWaiters(message.leaf, flight.version, true);
        this.answered(message.leaf, draft);
        if (this.failed.delete(message.leaf)) this.hooks.unsaved(message.leaf);
        if (draft.flights.length) {
          clearTimeout(draft.patience);
          draft.patience = setTimeout(() => this.again(message.leaf), PATIENCE);
          break;
        }
        clearTimeout(draft.patience);
        if (draft.pending) {
          this.flush(message.leaf);
        } else {
          this.drafts.delete(message.leaf);
          if (message.body || newer) this.hooks.changed(message.leaf);
        }
        break;
      }
      case "full":
      case "rebase": {
        const { leaf, seq, epoch, rev, seen, body } = message;
        const draft = this.drafts.get(leaf);
        if (!draft || draft.flights.at(-1)?.edit.seq !== seq) break;
        if (seen >= seq) {
          this.take({ type: "saved", to: this.view, epoch, leaf, seq, rev, body });
          break;
        }
        clearTimeout(draft.patience);
        this.answered(leaf, draft);
        const from = draft.flights.find((f) => f.edit.seq === seen)?.body ?? draft.origin.body;
        this.leaves.set(leaf, { epoch, rev, body });
        const refused = message.type === "full" && (!draft.pending || draft.fullRebased);
        const next = changes(from, draft.body);
        if (refused && canRollBack(from, draft.body, next)) {
          this.forget(leaf);
          this.settleSaveWaiters(leaf, draft.version, false);
          this.hooks.changed(leaf);
          this.hooks.full(leaf);
          break;
        }
        draft.origin = { epoch, base: rev, body: from, restore: changes(body, from) };
        draft.retrySeq = seq;
        draft.next = next;
        draft.pending = true;
        draft.flights.length = 0;
        if (message.type === "full") draft.fullRebased = true;
        if (refused) {
          this.failed.add(leaf);
          this.settleSaveWaiters(leaf, draft.version, false);
          this.hooks.unsaved(leaf);
        } else {
          this.flush(leaf);
        }
        break;
      }
      case "missingFiles": {
        const draft = this.drafts.get(message.leaf);
        if (!draft || draft.flights.at(-1)?.edit.seq !== message.seq) break;
        this.leaves.set(message.leaf, {
          epoch: message.epoch,
          rev: message.rev,
          body: message.body,
        });
        this.forget(message.leaf);
        this.settleSaveWaiters(message.leaf, draft.version, false);
        this.hooks.changed(message.leaf);
        this.hooks.missingFiles(message.leaf);
        break;
      }
      case "pages": {
        if (message.rev <= this.pagesRev) break;
        const waits = this.listing !== undefined;
        this.sendList();
        this.pagesRev = message.rev;
        const incomingCats = message.categories ?? this.categories;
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
          this.cacheFile({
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
          if (!message.ok) this.uncacheFile(message.id);
          pending.resolve(message.ok);
        }
        break;
      }
      case "fileChanged":
        this.uncacheFile(message.id);
        this.requestedFiles.delete(message.id);
        this.hooks.fileLoaded(message.id);
        break;
      case "gallery":
      case "artwork":
        this.hooks.artwork(message);
        break;
      case "searchResult":
        this.hooks.searched(message.query, message.leaves);
        break;
      case "room":
        this.full = message.full;
        this.hooks.room();
        break;
      case "sync":
        this.oversized = message.oversized;
        this.held = message.unsent ? message.reach : undefined;
        this.hooks.held();
        break;
    }
    this.checkSaves();
  }

  private keep(leaves: readonly LeafState[], silent = false): void {
    for (const { leaf, rev, body } of leaves) {
      this.requestedLeaves.delete(leaf);
      const draft = this.drafts.get(leaf);
      const shown = this.leaves.get(leaf)?.body;
      this.leaves.set(leaf, { epoch: this.epoch, rev, body });
      if (draft) {
        this.settleLeafWaiters(leaf, true);
        continue;
      }
      this.settleLeafWaiters(leaf, true);
      if (!silent && !same(shown, body)) this.hooks.changed(leaf);
    }
  }
}
