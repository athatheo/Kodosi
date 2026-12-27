import type { Draft, Options, Source } from "../bridge";

// A draft is private to this viewer. Its base version can advance only when
// the worker confirms this viewer's own explicit save.
export class Drafts {
  current?: Draft;
  queued?: Draft;
  private persist: Options["draft"];

  constructor(options: Pick<Options, "draft" | "lastDraft">) {
    this.current = options.lastDraft;
    this.persist = options.draft;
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
    this.current = draft;
    this.persist(draft ?? null);
  }
  discard() {
    this.queued = undefined;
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
