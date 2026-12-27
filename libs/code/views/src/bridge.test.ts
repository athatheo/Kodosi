import { expect, test } from "bun:test";
import { Bridge } from "./bridge";

// A fast reconnect can reach the page without a detach event. It must not
// resend a mutation or use a late acknowledgement from the previous pipe.
test("reattach drops a lost commit response and makes a fresh read the first message", async () => {
  const frames: string[] = [];
  const bridge = new Bridge((frame) => frames.push(frame));
  const reply = (id: number, head: string) =>
    bridge.deliver(btoa(JSON.stringify({ id, result: { head } })));
  const start = bridge.start();
  reply(1, "before");
  await start;
  const commit = bridge
    .call("commitStaged", { index: "reviewed", message: "Save change" })
    .catch((e: Error) => e.message);
  await expect(
    bridge.call("save", { path: "file", version: "old", text: "pending" }),
  ).rejects.toThrow("committing");
  const queued = bridge.call("read", { path: "file" }).catch((e: Error) => e.message);
  const reconnected = bridge.start();
  expect(await commit).toBe("offline");
  expect(await queued).toBe("offline");
  expect(frames.map((f) => JSON.parse(atob(f)).op)).toEqual([
    "status",
    "commitStaged",
    "read",
    "status",
  ]);
  reply(2, "late");
  expect(bridge.ready).toBe(false);
  await expect(bridge.call("jump", { text: "unsaved" })).rejects.toThrow("offline");
  reply(4, "after");
  expect((await reconnected).head).toBe("after");
  expect(bridge.ready).toBe(true);
});

test("navigation can finish out of order without advancing a pending write", async () => {
  const sent: string[] = [];
  const bridge = new Bridge((frame) => sent.push(JSON.parse(atob(frame)).op));
  const reply = (id: number, result: unknown) =>
    bridge.deliver(btoa(JSON.stringify({ id, result })));
  const start = bridge.start();
  reply(1, {});
  await start;
  const jump = bridge.call("jump", {});
  const second = bridge.call("jump", {}).catch((e: Error) => e.message);
  const read = bridge.call("read", { path: "other.ts" });
  const save = bridge.call("save", { path: "other.ts" }).catch((e: Error) => e.message);
  expect(sent).toEqual(["status", "jump", "read"]);
  reply(4, { text: "new" });
  expect(await read).toHaveProperty("text", "new");
  reply(2, { locations: [] });
  expect((await jump).locations).toEqual([]);
  expect(sent).toEqual(["status", "jump", "read", "save", "jump"]);
  const again = bridge.start();
  expect(await second).toBe("offline");
  expect(await save).toBe("offline");
  reply(3, { locations: [] });
  reply(5, { version: "late" });
  expect(bridge.ready).toBe(false);
  reply(6, { head: "restored" });
  expect((await again).head).toBe("restored");
});

test("a jump preview can neither acknowledge a save nor route late matches to a newer jump", async () => {
  const sent: { op: string; id: number }[] = [];
  const bridge = new Bridge((frame) => sent.push(JSON.parse(atob(frame))));
  const deliver = (msg: unknown) => bridge.deliver(btoa(JSON.stringify(msg)));
  const start = bridge.start();
  deliver({ id: 1, result: {} });
  await start;
  const seen: string[] = [];
  const watching = (abort: AbortController) => ({
    signal: abort.signal,
    preview: (places: { path: string }[]) => seen.push(...places.map((p) => p.path)),
  });
  const first = new AbortController();
  const jump = bridge.call("jump", {}, watching(first)).catch((e: Error) => e.message);
  const save = bridge.call("save");
  const ignored = new AbortController();
  const queued = bridge.call("jump", {}, watching(ignored)).catch((e: Error) => e.message);
  ignored.abort();
  expect(await queued).toBe("cancelled");
  const next = bridge.call("jump", {}, watching(new AbortController()));
  const matches = (id: number, path: string) =>
    deliver({ event: "matches", id, locations: [{ path }] });
  matches(3, "bad-id");
  matches(2, "useful");
  first.abort();
  matches(2, "late");
  expect(sent.map((f) => f.op)).toEqual(["status", "jump", "save", "cancelJump"]);
  expect(sent.at(-1)?.id).toBe(2);
  deliver({ id: 2, error: "cancelled" });
  expect(await jump).toBe("cancelled");
  matches(2, "stale");
  matches(5, "next");
  expect(seen).toEqual(["useful", "next"]);
  deliver({ id: 3, result: { version: "saved" } });
  deliver({ id: 5, result: { locations: [] } });
  expect(await save).toEqual({ version: "saved" });
  expect(await next).toEqual({ locations: [] });
});

test("a reconnect between a status reply and its continuation keeps the write gate closed", async () => {
  const bridge = new Bridge(() => {});
  const reply = (id: number) => bridge.deliver(btoa(JSON.stringify({ id, result: {} })));
  const stale = bridge.start().catch((e: Error) => e.message);
  reply(1);
  const current = bridge.start();
  expect(await stale).toBe("offline");
  await expect(bridge.call("save", { text: "pending" })).rejects.toThrow("offline");
  reply(2);
  await current;
  expect(bridge.ready).toBe(true);
});

test("a commit permits reading but the file queue cannot start a second mutation", async () => {
  const ops: string[] = [];
  const bridge = new Bridge((frame) => ops.push(JSON.parse(atob(frame)).op));
  const reply = (id: number, result: unknown) =>
    bridge.deliver(btoa(JSON.stringify({ id, result })));
  const startup = bridge.start();
  reply(1, {});
  await startup;
  const commit = bridge.call("commitStaged", { message: "first" });
  const read = bridge.call("read", { path: "file" });
  expect(ops).toEqual(["status", "commitStaged", "read"]);
  reply(3, { text: "temporary", committing: true });
  expect((await read).committing).toBe(true);
  for (const op of ["save", "stage", "unstage", "commitStaged"] as const)
    await expect(bridge.call(op)).rejects.toThrow("committing");
  reply(2, { head: "new" });
  expect((await commit).head).toBe("new");
  const post = bridge.call("status");
  reply(4, { index: "ready" });
  expect((await post).index).toBe("ready");
});

test("watch notifications cannot acknowledge a write or survive disconnection", async () => {
  const ops: string[] = [];
  const bridge = new Bridge((frame) => ops.push(JSON.parse(atob(frame)).op));
  const deliver = (msg: unknown) => bridge.deliver(btoa(JSON.stringify(msg)));
  const changes: string[] = [];
  bridge.onChange = (event) => changes.push(...(event.directories ?? []));
  const start = bridge.start();
  deliver({ id: 1, result: {} });
  await start;
  bridge.watch({ path: "src/lib.rs", directories: ["src"] });
  const write = bridge.call("save").catch((e: Error) => e.message);
  deliver({ id: 2, event: "changed", directories: ["src"] });
  bridge.detach();
  deliver({ event: "changed", directories: ["old"] });
  expect(await write).toBe("offline");
  expect(ops).toEqual(["status", "watch", "save"]);
  expect(changes).toEqual(["src"]);
});

test("the desktop pipe preserves UTF-8 edits across large frames and base64 padding", async () => {
  const frames: string[] = [];
  const pipe = new Bridge((frame) => frames.push(frame));
  const respond = (id: number, result: unknown) =>
    pipe.deliver(Buffer.from(JSON.stringify({ id, result })).toString("base64"));
  const start = pipe.start();
  respond(1, {});
  await start;
  const text = "κείμενο 🚀\r\n".repeat(22000);
  const writing = pipe.call("save", { path: "δοκιμή.ts", text, version: "earlier" });
  expect(JSON.parse(Buffer.from(frames[1]!, "base64").toString("utf8")).text === text).toBe(true);
  respond(2, { version: "new" });
  await writing;
  const reading = pipe.call("read", { path: "δοκιμή.ts" });
  respond(3, { version: "new", text, editable: true });
  const result = await reading;
  expect("text" in result && result.text === text).toBe(true);
});
