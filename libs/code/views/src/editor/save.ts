import type { Draft, Options, Source } from "../bridge";

// The most text that a file may hold to be saved, and that the runtime keeps of a draft.
const MOST_BYTES = 1024 * 1024;
export function tooLarge(text: string) {
  // One UTF-16 unit is three bytes at most.
  return (
    text.length > MOST_BYTES ||
    (text.length * 3 > MOST_BYTES && new TextEncoder().encode(text).length > MOST_BYTES)
  );
}

// A draft is private to this viewer. Its base version can advance only when
// the worker confirms this viewer's own explicit save.
export class Drafts {
  queued?: Draft;
  private kept?: Draft;
  private typed?: { root: string; path: string; source: Source; read: () => string };
  private persist: Options["draft"];

  constructor(options: Pick<Options, "draft" | "lastDraft">) {
    this.kept = options.lastDraft;
    this.persist = options.draft;
  }
  // A key only notes that the text changed. Whoever looks at the draft next
  // takes the text from the editor, once for any number of keys.
  typing(root: string, path: string, source: Source, read: () => string) {
    this.typed = { root, path, source, read };
  }
  get current() {
    const typed = this.typed;
    if (typed) {
      this.typed = undefined;
      this.change(typed.root, typed.path, typed.source, typed.read());
    }
    return this.kept;
  }
  at(root: string | undefined, path: string | undefined) {
    const d = this.current;
    return d && d.root === root && d.path === path ? d : undefined;
  }
  change(root: string, path: string, source: Source, text: string) {
    const existing = this.current;
    if (existing && (this.at(root, path) !== existing || existing.version !== source.version))
      return;
    if (text === source.text) this.discard();
    else this.store({ root, path, version: source.version, text });
  }
  private store(draft?: Draft) {
    this.kept = draft;
    // The runtime would refuse a larger draft. It stays in this page alone.
    if (!draft || !tooLarge(draft.text)) this.persist(draft ?? null);
  }
  discard() {
    this.typed = this.queued = undefined;
    this.store();
  }
  // An external writer wins, including after a reconnect. Never give this
  // draft the new disk version. A matching save needs no further write.
  observe(root: string, path: string, disk?: Source) {
    const d = this.at(root, path);
    if (!d) return;
    if (disk?.text === d.text) this.discard();
    else if (d.version !== disk?.version) this.queued = undefined;
  }
  request(root: string, path: string, disk?: Source) {
    const draft = this.at(root, path);
    if (!draft || !disk?.editable || draft.version !== disk.version) return false;
    this.queued = draft;
    return true;
  }
  acknowledge(saved: Draft, version: string, after: string) {
    if (this.queued === saved) this.queued = undefined;
    else if (this.queued) this.queued = { ...this.queued, version };
    if (after === saved.text) this.store();
    else this.store({ ...saved, version, text: after });
  }
}
