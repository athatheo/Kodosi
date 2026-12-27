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
