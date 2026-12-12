import { expect, test } from "bun:test";
import type { Changed, ToClient, ToDocument } from "@documents/contract";
import { Client, type Editor, type Pipe, type Sent } from "./client";
import { encodeAssetRequest } from "./frame";
import { batchOf, Outbox } from "./outbox";

class TestPipe implements Pipe {
  readonly sent: ToDocument[] = [];
  readonly requested: Uint8Array[] = [];
  private handler: (frame: Uint8Array) => void = () => {};

  send(frame: Uint8Array): void {
    if (frame[0] === 2) this.requested.push(frame);
    else this.sent.push(JSON.parse(new TextDecoder().decode(frame.subarray(1))));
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

  load(_snapshot: unknown, _person: unknown, sent: Sent): void {
    this.dropped = this.outbox.loaded(sent) || this.dropped;
  }

  apply(_changed: Changed, own: boolean): void {
    if (own) this.outbox.answered();
  }

  batch(): unknown | null {
    return batchOf(this.outbox.next());
  }

  peers(): void {}
  saved(): void {}
  closed(): void {}
}

function joined(rev: number, seq: number | null = 0, epoch = 7, canEdit = true): ToClient {
  return {
    type: "joined",
    id: "ana",
    name: "Ana",
    canEdit,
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
  await recovery.deliver(joined(0, null, 8, false));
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
