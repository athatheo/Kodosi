import type { Bridge, Changes } from "../bridge";

const all: Changes = { file: true, tree: true, git: true };

// One outstanding refresh per pane. The open file has priority over the
// sidebar. Batch repeated directory and Git requests during a burst of writes.
export class Live {
  private scope: { path?: string; directories: string[]; git: boolean } = {
    directories: [],
    git: false,
  };
  private sent?: string;
  private pending: Changes = {};
  private reading = false;
  private batch?: number;
  private fallback = false;

  constructor(
    private pipe: Bridge,
    private blocked: () => boolean,
    private apply: (change: Changes) => Promise<void>,
  ) {
    pipe.onChange = (event) => {
      this.fallback = !!event.fallback;
      this.changed(event, true);
    };
    document.addEventListener("visibilitychange", () => this.subscribe());
    window.addEventListener("focus", () =>
      this.changed(this.fallback ? all : { git: true, file: true }),
    );
  }

  watch(path: string | undefined, directories: string[], git: boolean) {
    this.scope = { path, directories, git };
    this.subscribe();
  }
  disconnect() {
    this.sent = undefined;
    this.pending = {};
    this.endBatch();
  }
  private subscribe() {
    if (!this.pipe.ready) return;
    const subscription = document.hidden ? { paused: true } : this.scope;
    const key = JSON.stringify(subscription);
    if (this.sent === key) return;
    this.sent = key;
    this.pipe.watch(subscription);
  }
  private endBatch() {
    clearTimeout(this.batch);
    this.batch = undefined;
  }
  changed(next: Changes = all, batch = false) {
    if (!this.pipe.ready || document.hidden) return;
    const pending = this.pending;
    if (next.file) pending.file = true;
    if (next.git) pending.git = true;
    if (next.tree) {
      if (!pending.tree) pending.directories = next.directories;
      else if (!next.directories) pending.directories = undefined;
      else if (pending.directories)
        pending.directories = [...new Set([...pending.directories, ...next.directories])];
      pending.tree = true;
    }
    if (!batch) this.endBatch();
    else if (this.batch === undefined && (next.git || next.tree)) {
      this.batch = window.setTimeout(() => {
        this.batch = undefined;
        void this.flush();
      }, 350);
    }
    void this.flush();
  }

  async flush() {
    if (this.reading) return;
    this.reading = true;
    try {
      while (!this.blocked() && this.pipe.ready && !document.hidden) {
        let next: Changes;
        if (this.pending.file) {
          this.pending.file = false;
          next = { file: true };
        } else if (this.batch === undefined && (this.pending.git || this.pending.tree)) {
          next = this.pending;
          this.pending = {};
        } else break;
        try {
          await this.apply(next);
        } catch {
          // A failed read must not strand newer changes that arrived during it.
          // Revalidate the failed item on its next event, focus or Refresh.
        }
      }
    } finally {
      this.reading = false;
    }
  }
}
