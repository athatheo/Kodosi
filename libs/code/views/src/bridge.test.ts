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
  const queued = bridge
    .call("save", { path: "file", version: "old", text: "pending" })
    .catch((e: Error) => e.message);
  const reconnected = bridge.start();
  expect(await commit).toBe("offline");
  expect(await queued).toBe("offline");
  expect(frames.map((f) => JSON.parse(atob(f)).op)).toEqual(["status", "commitStaged", "status"]);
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
  expect((await read).text).toBe("new");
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
