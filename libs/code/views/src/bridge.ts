export interface Target {
  at: number;
  root: string;
  kind: "file" | "diff" | "commit";
  path?: string;
  commit?: string;
  staged?: boolean;
  side?: "old" | "new";
  from?: number;
  to?: number;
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
  lastRoute?: Pick<Target, "kind" | "path" | "commit" | "staged" | "root"> & { top?: number };
  visited?(route: NonNullable<Options["lastRoute"]>): void;
  pending?(target: Target | null): void;
  draft(draft: Draft | null): void;
  preview(text: string): void;
  copy?(text: string): void;
}

export interface Status {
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
  subject: string;
  time: number;
  author: string;
}
export type Revision = Commit & { files: { path: string; status: string }[]; truncated: boolean };
export interface Source {
  text: string;
  version: string;
  editable: boolean;
}
export interface Patch {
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
  version: { version: string };
  diff: Patch;
  commit: Revision;
  save: { version: string };
  stage: Status;
  unstage: Status;
  commitStaged: Status;
  search: { paths: string[]; truncated: boolean };
  jump: { locations: Place[] };
  tools: { typescript: boolean };
  installTypescript: { typescript: boolean };
};

interface Job {
  id: number;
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

// Each page owns one connection. Only one request is on the wire. Never replay
// an unacknowledged mutation or let an old reply satisfy a new request.
export class Bridge {
  private next = 0;
  private queue: Job[] = [];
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
    const status = await this.call("status");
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
      if (this.queue.length >= 12) throw Error("busy");
      const id = ++this.next;
      const job = { id, frame: encode({ ...args, id, op }), accept, reject };
      this.queue.push(job);
      if (this.queue.length === 1) this.send(job.frame);
    });
  }
  deliver(frame: string) {
    try {
      const reply = JSON.parse(
        new TextDecoder().decode(Uint8Array.from(atob(frame), (c) => c.charCodeAt(0))),
      );
      const job = this.queue[0];
      if (!job || job.id !== reply.id) return;
      this.queue.shift();
      if (reply.error)
        job.reject(
          new Error(reply.error, {
            cause: typeof reply.detail === "string" ? reply.detail : undefined,
          }),
        );
      else job.accept(reply.result as never);
      if (this.queue[0]) this.send(this.queue[0].frame);
    } catch {
      this.detach();
    }
  }
  detach() {
    this.connected = false;
    for (const job of this.queue.splice(0)) job.reject(Error("offline"));
  }
}
