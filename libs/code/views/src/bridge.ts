export interface Changes {
  file?: boolean;
  git?: boolean;
  tree?: boolean;
  directories?: string[];
  fallback?: boolean;
}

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

export type Route = Pick<Target, "kind" | "path" | "staged" | "commit">;
export type Theme = Record<string, string>;
export interface Options {
  theme: Theme;
  scale?: number;
  language: string;
  /** Whether a jump asks the language's server. Otherwise it lists names. */
  servers: boolean;
  ready(): void;
  target?: Target;
  lastRoute?: Route & { root: string; top?: number; line?: number; offset?: number };
  visited?(route: NonNullable<Options["lastRoute"]>): void;
  pending?(target: Target | null): void;
  /** The person saw or dismissed the request with this stamp. The next page is not offered it. */
  handled?(at: number): void;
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
  endColumn?: number;
  text?: string;
}
export interface Listing {
  entries: { path: string; directory: boolean }[];
  truncated: boolean;
}

type Unchanged = { unchanged: true; version: string; editable?: boolean; committing?: boolean };
type Methods = {
  status: Status;
  list: Listing;
  history: { commits: Commit[]; more: boolean };
  read: Source | Unchanged;
  diff: Patch | Unchanged;
  commit: Revision;
  save: { version: string };
  stage: Status;
  unstage: Status;
  commitStaged: Status;
  search: { paths: string[]; truncated: boolean };
  jump: { locations: Place[]; outside?: boolean };
};

interface Job {
  id: number;
  writes: boolean;
  frame: string;
  accept: (result: never) => void;
  reject: (err: Error) => void;
  preview?: (places: Place[]) => void;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });

function encode(message: unknown) {
  const data = encoder.encode(JSON.stringify(message));
  if (data.byteLength > 8 * 1024 * 1024) throw Error("tooLarge");
  return data.toBase64();
}

// A slow jump cannot hold up file access. Each queue sends only its first
// request, and only a matching reply can advance it. Never replay a write.
export class Bridge {
  private next = 0;
  private queue: Job[] = [];
  private navigation: Job[] = [];
  private commit: Job[] = [];
  private lanes = [this.queue, this.navigation, this.commit];
  onChange?: (changes: Changes) => void;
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
  constructor(private send: (frame: string) => void) {}
  private dispatch(job: Job) {
    // A reply is matched by ID. The encoded file is never replayed.
    const frame = job.frame;
    job.frame = "";
    this.send(frame);
  }
  watch(subscription: { paused?: boolean; path?: string; directories?: string[]; git?: boolean }) {
    if (this.ready) this.send(encode({ op: "watch", ...subscription }));
  }
  call<K extends keyof Methods>(
    op: K,
    args: Record<string, unknown> = {},
    navigation?: { signal: AbortSignal; preview: (places: Place[]) => void },
  ): Promise<Methods[K]> {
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
      const job: Job = { id, writes, frame: encode({ ...args, id, op }), accept, reject };
      if (op === "jump" && navigation) {
        navigation.signal.throwIfAborted();
        job.preview = navigation.preview;
        navigation.signal.addEventListener(
          "abort",
          () => {
            job.preview = undefined;
            const index = queue.indexOf(job);
            if (index === 0) this.send(encode({ op: "cancelJump", id }));
            if (index > 0) {
              queue.splice(index, 1);
              job.reject(Error("cancelled"));
            }
          },
          { once: true },
        );
      }
      queue.push(job);
      if (queue.length === 1) this.dispatch(job);
    });
  }
  deliver(frame: string) {
    try {
      const reply = JSON.parse(decoder.decode(Uint8Array.fromBase64(frame)));
      if (reply.event === "matches") {
        const job = this.navigation[0];
        if (job && this.ready && job.id === reply.id) job.preview?.(reply.locations);
        return;
      }
      if (reply.event === "changed") {
        if (this.ready) this.onChange?.(reply);
        return;
      }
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
      if (queue[0]) this.dispatch(queue[0]);
    } catch {
      this.detach();
    }
  }
  detach() {
    this.connected = false;
    for (const queue of this.lanes) for (const job of queue.splice(0)) job.reject(Error("offline"));
  }
}
