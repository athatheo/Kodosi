export interface Target {
  at: number;
  root: string;
  kind: "open" | "file" | "diff" | "commit";
  path?: string;
  commit?: string;
  staged?: boolean;
  side?: "old" | "new";
  from?: number;
  to?: number;
  startColumn?: number;
  endColumn?: number;
  version?: string;
  agent?: string;
}

export type Theme = Record<string, string>;
export interface Draft {
  root: string;
  path: string;
  version: string;
  text: string;
}
export interface Options {
  theme: Theme;
  scale?: number;
  language: string;
  ready(): void;
  target?: Target;
  lastDraft?: Draft;
  recover?(root: string): Promise<{ id: string; path: string } | null>;
  claim?(root: string, id: string, discard: boolean): Promise<Draft | null>;
  lastRoute?: Pick<Target, "kind" | "path" | "commit" | "staged" | "root"> & { top?: number };
  visited?(route: NonNullable<Options["lastRoute"]>): void;
  pending?(target: Target | null): void;
  draft(draft: Draft | null): void;
  preview(text: string): void;
  copy?(text: string): void;
}

export interface Status {
  committing?: boolean;
  name: string;
  root: string;
  git: boolean;
  branch: string;
  head: string;
  index: string;
  files: { path: string; staged: string; unstaged: string }[];
  truncated: boolean;
}
export interface Commit {
  oid: string;
  parents: string[];
  subject: string;
  time: number;
  author: string;
}
export type Revision = Commit & { files: { path: string; status: string }[]; truncated: boolean };
export interface Source {
  committing?: boolean;
  text: string;
  version: string;
  editable: boolean;
}
export interface Patch {
  committing?: boolean;
  patch: string;
  version: string;
  truncated: boolean;
}
export interface Place {
  path: string;
  line: number;
  column: number;
}
export interface Listing {
  entries: { path: string; directory: boolean }[];
  truncated: boolean;
}

type Methods = {
  status: Status;
  list: Listing;
  history: { commits: Commit[]; more: boolean };
  read: Source;
  version: { version: string; committing?: boolean };
  diff: Patch;
  commit: Revision;
  save: { version: string };
  stage: Status;
  unstage: Status;
  commitStaged: Status;
  search: { paths: string[]; truncated: boolean };
  jump: { locations: Place[] };
};

interface Job {
  id: number;
  writes: boolean;
  frame: string;
  accept: (result: never) => void;
  reject: (err: Error) => void;
}

function encode(message: unknown) {
  const data = new TextEncoder().encode(JSON.stringify(message));
  if (data.byteLength > 8 * 1024 * 1024) throw Error("tooLarge");
  let s = "";
  for (let start = 0; start < data.length; start += 16384)
    s += String.fromCharCode(...data.subarray(start, start + 16384));
  return btoa(s);
}

// A slow jump cannot hold up file access. Each queue sends only its first
// request, and only a matching reply can advance it. Never replay a write.
export class Bridge {
  private next = 0;
  private queue: Job[] = [];
  private navigation: Job[] = [];
  private commit: Job[] = [];
  private lanes = [this.queue, this.navigation, this.commit];
  private send: (frame: string) => void;
  private connected = false;
  private connecting = false;
  get ready() {
    return this.connected && !this.connecting;
  }
  async start() {
    this.detach();
    this.connected = true;
    this.connecting = true;
    const id = this.next + 1;
    const status = await this.call("status");
    if (!this.connected || this.next !== id) throw Error("offline");
    this.connecting = false;
    return status;
  }
  constructor(post: (frame: string) => void) {
    this.send = post;
  }
  call<K extends keyof Methods>(op: K, args: Record<string, unknown> = {}): Promise<Methods[K]> {
    return new Promise((accept, reject) => {
      if (!this.connected || (this.connecting && (op !== "status" || this.queue.length > 0)))
        throw Error("offline");
      const writes = op === "save" || op === "stage" || op === "unstage";
      if (this.commit.length && (writes || op === "commitStaged")) throw Error("committing");
      if (op === "commitStaged" && this.queue.some((job) => job.writes)) throw Error("busy");
      const queue =
        op === "jump" ? this.navigation : op === "commitStaged" ? this.commit : this.queue;
      if (this.lanes.reduce((size, lane) => size + lane.length, 0) >= 12) throw Error("busy");
      const id = ++this.next;
      const job = { id, writes, frame: encode({ ...args, id, op }), accept, reject };
      queue.push(job);
      if (queue.length === 1) this.send(job.frame);
    });
  }
  deliver(frame: string) {
    try {
      const reply = JSON.parse(
        new TextDecoder().decode(Uint8Array.from(atob(frame), (c) => c.charCodeAt(0))),
      );
      const queue = this.lanes.find((lane) => lane[0]?.id === reply.id);
      if (!queue) return;
      const job = queue.shift();
      if (!job) return;
      if (reply.error)
        job.reject(
          new Error(reply.error, {
            cause: typeof reply.detail === "string" ? reply.detail : undefined,
          }),
        );
      else job.accept(reply.result as never);
      if (queue[0]) this.send(queue[0].frame);
    } catch {
      this.detach();
    }
  }
  detach() {
    this.connected = false;
    for (const queue of this.lanes) for (const job of queue.splice(0)) job.reject(Error("offline"));
  }
}
