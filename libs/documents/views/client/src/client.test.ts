import { expect, spyOn, test } from "bun:test";
import type { Changed, Peer, ToClient, ToDocument } from "@documents/contract";
import { Client, type Editor, type Pipe, type Sent } from "./client";
import { encodeAssetRequest } from "./frame";
import { batchOf, Outbox } from "./outbox";

class TestPipe implements Pipe {
  readonly sent: ToDocument[] = [];
  readonly requested: Uint8Array[] = [];
  private handler: (frame: Uint8Array) => void = () => {};

  send(frame: Uint8Array): void {
    if (frame[0] === 2) this.requested.push(frame);
    else {
      const data = frame.slice(1);
      this.sent.push(
        JSON.parse(new TextDecoder().decode(frame[0] === 1 ? Bun.gunzipSync(data) : data)),
      );
    }
  }

  onMessage(handler: (frame: Uint8Array) => void): void {
    this.handler = handler;
  }

  deliverAsset(hash: string, bytes: number[]): void {
    this.handler(new Uint8Array([...encodeAssetRequest(hash), ...bytes]));
  }

  async deliver(message: ToClient): Promise<void> {
    const json = new TextEncoder().encode(JSON.stringify(message));
    const frame = new Uint8Array(json.length + 1);
    frame.set(json, 1);
    this.handler(frame);
    await settled();
  }
}

function settled(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

class OutboxEditor implements Editor {
  readonly outbox = new Outbox<string>();
  dropped = false;
  readonly events: string[] = [];
  readonly status = {
    away: () => this.events.push("away"),
    closed: (reason: string) => this.events.push(reason),
    edited: (client: string) => this.events.push(`edited ${client}`),
    joined: (recovery: boolean) => this.events.push(recovery ? "recovery" : "joined"),
    peers: (peers: readonly Peer[]) => this.events.push(`peers ${peers.length}`),
    saved: (waits: boolean) => this.events.push(waits ? "waiting" : "saved"),
  };

  load(_snapshot: unknown, _person: unknown, sent: Sent): void {
    this.dropped = this.outbox.loaded(sent) || this.dropped;
  }

  apply(_changed: Changed, own: boolean): void {
    if (own) this.outbox.answered();
  }

  batch(): unknown | null {
    return batchOf(this.outbox.next());
  }

  people: readonly Peer[] = [];

  peers(peers: readonly Peer[]): void {
    this.people = peers;
  }
  closed(): void {}
}

function joined(
  rev: number,
  seq: number | null = 0,
  epoch = 7,
  canEdit = true,
): Extract<ToClient, { type: "joined" }> {
  return {
    type: "joined",
    id: "ana",
    name: "Ana",
    canEdit,
    recovery: false,
    epoch,
    rev,
    seq,
    peers: [],
    catchup: { kind: "snapshot", snapshot: {} },
  };
}

test("a batch that the document refused goes no more, and what came after it goes on", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const pipe = new TestPipe();
  client.attach(pipe);
  await pipe.deliver(joined(0));
  editor.outbox.add("refused");
  client.pull();
  editor.outbox.add("after");
  await settled();
  await pipe.deliver({ type: "refused", seq: 1, reason: "invalid" });
  await pipe.deliver(joined(0));
  await settled();
  expect(
    pipe.sent.map((message) => (message.type === "change" ? message.body : message.type)),
  ).toEqual(["join", "refused", "join", "after"]);
  expect(editor.dropped).toBe(true);
});

test("a batch that the document took goes once, and what came after it goes on the snapshot", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const pipe = new TestPipe();
  client.attach(pipe);
  await pipe.deliver(joined(0));
  editor.outbox.add("taken");
  client.pull();
  editor.outbox.add("after");
  await settled();
  client.detach();
  const again = new TestPipe();
  client.attach(again);
  await again.deliver(joined(1, 1, 8));
  await settled();
  expect(
    again.sent.map((message) => (message.type === "change" ? message.body : message.type)),
  ).toEqual(["join", "after"]);
  expect(editor.dropped).toBe(false);
});

test("a reconnect clears absent peers and restores the last cursor only on the same document", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const first = new TestPipe();
  client.attach(first);
  await first.deliver(joined(6));
  const peer = { id: "agent-1", person: "ben", name: "Ben", place: { from: 1, to: 2 } };
  await first.deliver({ type: "peer", ...peer });
  expect(editor.people.map(({ id }) => id)).toEqual(["agent-1"]);
  client.place({ from: 4, to: 6 });
  client.detach();
  expect(editor.people).toEqual([]);

  const next = new TestPipe();
  client.attach(next);
  await next.deliver({
    type: "joined",
    id: "ana",
    name: "Ana",
    rev: 7,
    seq: 0,
    epoch: 7,
    canEdit: true,
    recovery: false,
    peers: [peer],
    catchup: {
      kind: "missed",
      changes: [{ rev: 7, author: "Ben", client: "agent-1", seq: 1, body: {} }],
    },
  });
  expect(next.sent.slice(1)).toEqual([{ type: "place", rev: 6, body: { from: 4, to: 6 } }]);
  expect(editor.people).toEqual([peer]);
  await next.deliver({ type: "left", id: peer.id });
  expect(editor.people).toEqual([]);

  client.place({ from: 5, to: 7 });
  const replaced = new TestPipe();
  client.attach(replaced);
  await replaced.deliver(joined(0, 0, 8));
  expect(replaced.sent.map((message) => message.type)).toEqual(["join"]);
});

test("reconnecting updates the roster without replaying old edits as live activity", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const first = new TestPipe();
  client.attach(first);
  await first.deliver(joined(0));
  await first.deliver({ type: "saved", rev: 0, waits: true });
  const peer = { id: "bob", person: "ben", name: "Ben", place: null };
  const change = { client: peer.id, author: peer.name, rev: 1, seq: 1, body: {} };
  const next = new TestPipe();
  client.attach(next);
  await next.deliver({
    ...joined(1),
    peers: [peer],
    catchup: { kind: "missed", changes: [change] },
  });
  await next.deliver({ type: "saved", rev: 1, waits: false });
  await next.deliver({ type: "changed", ...change, seq: 2, rev: 2 });
  await next.deliver({ type: "closed", reason: "removed" });
  expect(editor.events).toEqual([
    "joined",
    "peers 0",
    "waiting",
    "joined",
    "peers 1",
    "saved",
    "edited bob",
    "peers 0",
    "removed",
  ]);
});

test("an edit encoded during reconnect waits for the new document to join", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const first = new TestPipe();
  client.attach(first);
  await first.deliver(joined(0));
  editor.outbox.add("still mine");
  client.pull();
  client.detach();
  const again = new TestPipe();
  client.attach(again);
  await settled();
  expect(again.sent.map((message) => message.type)).toEqual(["join"]);
  await again.deliver(joined(1, null, 8));
  expect(
    again.sent.map((message) => (message.type === "change" ? message.body : message.type)),
  ).toEqual(["join", "still mine"]);
});

test("a slow compressed change cannot cross a reload on the same pipe", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const pipe = new TestPipe();
  client.attach(pipe);
  await pipe.deliver(joined(1));
  const resume = Promise.withResolvers<void>();
  const compressed = Promise.withResolvers<void>();
  const read = Response.prototype.arrayBuffer;
  const encoding = spyOn(Response.prototype, "arrayBuffer").mockImplementationOnce(async function (
    this: Response,
  ) {
    const bytes = await read.call(this);
    compressed.resolve();
    await resume.promise;
    return bytes;
  });
  try {
    editor.outbox.add("large edit".repeat(2048));
    client.pull();
    expect(encoding).toHaveBeenCalledTimes(1);
    await compressed.promise;
    const snapshot = joined(2, 0, 8, false);
    await pipe.deliver({ ...snapshot, catchup: { kind: "missed", changes: [] } });
    await pipe.deliver(snapshot);
    resume.resolve();
    await settled();
    expect(pipe.sent.map((message) => message.type)).toEqual(["join", "join"]);
    expect(editor.outbox.unanswered()).toHaveLength(1);
  } finally {
    resume.resolve();
    encoding.mockRestore();
  }
});

test("a sent edit is not replayed when the replacement host cannot confirm it", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const first = new TestPipe();
  client.attach(first);
  await first.deliver(joined(0));
  editor.outbox.add("possibly applied");
  client.pull();
  await settled();
  expect(first.sent.map((message) => message.type)).toEqual(["join", "change"]);
  client.detach();
  const again = new TestPipe();
  client.attach(again);
  await again.deliver(joined(1, null, 8));
  expect(again.sent.map((message) => message.type)).toEqual(["join"]);
  expect(editor.dropped).toBe(true);
});

test("a late snapshot from a detached document cannot acknowledge a pending edit", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const first = new TestPipe();
  client.attach(first);
  await first.deliver(joined(0));
  editor.outbox.add("unanswered");
  client.pull();
  await settled();
  const late = first.deliver(joined(1, 1));
  client.detach();
  const again = new TestPipe();
  client.attach(again);
  await late;
  await again.deliver(joined(0, 0, 8));
  expect(
    again.sent.map((message) => (message.type === "change" ? message.body : message.type)),
  ).toEqual(["join", "unanswered"]);
});

test("a reconnect that changes access reloads the editor before sending queued edits", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const first = new TestPipe();
  client.attach(first);
  await first.deliver(joined(1));
  editor.outbox.add("still mine");
  for (const canEdit of [false, true]) {
    const pipe = new TestPipe();
    client.attach(pipe);
    const snapshot = joined(1, 0, 7, canEdit);
    await pipe.deliver({ ...snapshot, catchup: { kind: "missed", changes: [] } });
    expect(pipe.sent[1]).toMatchObject({ type: "join", epoch: 0 });
    await pipe.deliver(snapshot);
    client.pull();
    await settled();
    expect(pipe.sent.filter((item) => item.type === "change").length).toBe(canEdit ? 1 : 0);
  }
});

test("a workbook setting can request a snapshot even on a read-only reconnect", async () => {
  class Workbook extends OutboxEditor {
    needsSnapshot = false;

    override apply(): void {
      this.needsSnapshot = true;
    }
  }
  const editor = new Workbook();
  const client = new Client();
  client.use(editor);
  const pipe = new TestPipe();
  client.attach(pipe);
  await pipe.deliver(joined(0, 0, 7, false));
  const next = new TestPipe();
  client.attach(next);
  await next.deliver({
    ...joined(1, 0, 7, false),
    catchup: {
      kind: "missed",
      changes: [{ client: "file", author: "File", rev: 1, seq: 0, body: { kind: "dateSystem" } }],
    },
  });
  expect(next.sent.at(-1)).toMatchObject({ type: "join", epoch: 0 });
});

test("an unsent edit waits through a read-only recovery view", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const first = new TestPipe();
  client.attach(first);
  await first.deliver(joined(0));
  editor.outbox.add("still mine");
  const recovery = new TestPipe();
  client.attach(recovery);
  await recovery.deliver({ ...joined(0, null, 8, false), recovery: true });
  expect(editor.events).toContain("recovery");
  client.pull();
  await settled();
  expect(recovery.sent.map((message) => message.type)).toEqual(["join"]);
  const editable = new TestPipe();
  client.attach(editable);
  await editable.deliver(joined(1, null, 9));
  expect(
    editable.sent.map((message) => (message.type === "change" ? message.body : message.type)),
  ).toEqual(["join", "still mine"]);
});

test("reconnecting requests each missing asset once and keeps every pending reader", async () => {
  const hashes = ["01", "ab", "ff"].map((pair) => pair.repeat(32));
  for (let delivered = 0; delivered < 1 << hashes.length; delivered++) {
    const client = new Client();
    client.use(new OutboxEditor());
    const first = new TestPipe();
    client.attach(first);
    const reads = hashes.map((hash) => Promise.all([client.asset(hash), client.asset(hash)]));
    expect(first.requested).toEqual(hashes.map(encodeAssetRequest));
    const pending = hashes.filter((_, index) => (delivered & (1 << index)) === 0);
    for (const [index, hash] of hashes.entries()) {
      if (!pending.includes(hash)) first.deliverAsset(hash, [index]);
    }
    await settled();
    let pipe = first;
    for (let attempt = 0; attempt < 2; attempt++) {
      client.detach();
      pipe = new TestPipe();
      client.attach(pipe);
      expect(pipe.requested).toEqual(pending.map(encodeAssetRequest));
    }
    for (const hash of pending) pipe.deliverAsset(hash, [hashes.indexOf(hash)]);
    for (const [index, read] of reads.entries()) {
      const expected = new Uint8Array([index]);
      expect(await read).toEqual([expected, expected]);
    }
  }
});

test("a replaced PDF cannot return through a late asset or reconnection", async () => {
  const client = new Client();
  const pipe = new TestPipe();
  const hash = "b7".repeat(32);
  client.attach(pipe);
  const old = client.asset(hash);
  client.forgetAsset(hash);
  await expect(old).rejects.toMatchObject({ name: "AbortError" });
  pipe.deliverAsset(hash, [1]);
  await settled();
  expect(client.heldAsset(hash)).toBeUndefined();
  const next = new TestPipe();
  client.attach(next);
  expect(next.requested).toEqual([]);
  const fresh = client.asset(hash);
  next.deliverAsset(hash, [2]);
  expect(await fresh).toEqual(new Uint8Array([2]));
  client.forgetAsset(hash);
  expect(client.heldAsset(hash)).toBeUndefined();
});

test("a version mismatch before the first snapshot reveals the update message", async () => {
  const editor = new OutboxEditor();
  const client = new Client(() => editor.events.push("ready"));
  client.use(editor);
  const pipe = new TestPipe();
  client.attach(pipe);
  await pipe.deliver({ type: "closed", reason: "clientOutdated" });
  expect(editor.events).toEqual(["clientOutdated", "ready"]);
});

test("a closed document cannot send more edits and reopens with a fresh snapshot", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const pipe = new TestPipe();
  client.attach(pipe);
  await pipe.deliver(joined(6));
  await pipe.deliver({ type: "closed", reason: "removed" });
  editor.outbox.add("late");
  client.pull();
  await settled();
  expect(pipe.sent.map((message) => message.type)).toEqual(["join"]);
  const next = new TestPipe();
  client.attach(next);
  await settled();
  expect(next.sent[0]).toMatchObject({ type: "join", epoch: 0, rev: 0 });
});

test("reconnecting after a behind refusal keeps the unconfirmed batch", async () => {
  const editor = new OutboxEditor();
  const client = new Client();
  client.use(editor);
  const first = new TestPipe();
  client.attach(first);
  await first.deliver(joined(0, 0, 7));

  editor.outbox.add("confirmed");
  client.pull();
  await settled();
  const firstChange = first.sent[1] as Extract<ToDocument, { type: "change" }>;
  expect(firstChange.seq).toBe(1);
  const clientId = (first.sent[0] as Extract<ToDocument, { type: "join" }>).client;
  await first.deliver({
    type: "changed",
    rev: 1,
    author: "Ana",
    client: clientId,
    seq: 1,
    body: "confirmed",
  });

  editor.outbox.add("retried");
  client.pull();
  await settled();
  expect((first.sent[2] as Extract<ToDocument, { type: "change" }>).seq).toBe(2);
  await first.deliver({ type: "refused", seq: 2, reason: "behind" });
  await settled();
  expect((first.sent[3] as Extract<ToDocument, { type: "change" }>).seq).toBe(2);

  client.detach();
  const next = new TestPipe();
  client.attach(next);
  await next.deliver(joined(2, 1, 8));
  await settled();
  expect(editor.dropped).toBe(false);
  expect(
    next.sent.map((message) => (message.type === "change" ? message.body : message.type)),
  ).toEqual(["join", "retried"]);
});
