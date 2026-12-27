import { expect, test } from "bun:test";
import { Drafts } from "./save";

const base = { text: "original", version: "base", editable: true };
const saved = { root: "/work", path: "a.ts", text: "draft", version: base.version };
const agent = { ...base, text: "agent", version: "updated" };

test("a disk write cancels a waiting Save without rebasing or losing private text", () => {
  const drafts = new Drafts({ draft() {}, lastDraft: saved });
  expect(drafts.request("/work", "a.ts", base)).toBe(true);
  drafts.observe("/work", "a.ts", agent);
  expect(drafts.queued).toBeUndefined();
  expect(drafts.current).toEqual(saved);
  expect(drafts.request("/work", "a.ts", agent)).toBe(false);
  drafts.change("/work", "a.ts", agent, "late keystroke");
  expect(drafts.current).toEqual(saved);
  expect(drafts.request("/other", "a.ts", base)).toBe(false);
  expect(drafts.request("/work", "other.ts", base)).toBe(false);
});
test("a deleted file leaves a copyable draft and no queued write", () => {
  const drafts = new Drafts({ draft() {}, lastDraft: saved });
  drafts.request("/work", "a.ts", base);
  drafts.observe("/work", "a.ts");
  expect(drafts.current).toEqual(saved);
  expect(drafts.queued).toBeUndefined();
  expect(drafts.request("/work", "a.ts")).toBe(false);
});
test("a second explicit save includes only typing through that shortcut", () => {
  const drafts = new Drafts({ draft() {}, lastDraft: saved });
  drafts.request("/work", "a.ts", base);
  drafts.change("/work", "a.ts", base, "second");
  drafts.request("/work", "a.ts", base);
  drafts.change("/work", "a.ts", base, "still typing");
  drafts.acknowledge(saved, "first written", "still typing");
  expect(drafts.queued).toEqual({ ...saved, version: "first written", text: "second" });
  expect(drafts.current?.text).toBe("still typing");
  drafts.observe("/work", "a.ts", agent);
  expect(drafts.queued).toBeUndefined();
});
test("a lost acknowledgement never replays text already on disk", () => {
  const drafts = new Drafts({ draft() {}, lastDraft: saved });
  drafts.request("/work", "a.ts", base);
  drafts.observe("/work", "a.ts", { ...agent, text: saved.text });
  expect(drafts.current).toBeUndefined();
  expect(drafts.queued).toBeUndefined();
});
test("a save right after a key includes that key", () => {
  const drafts = new Drafts({ draft() {} });
  drafts.typing("/work", "a.ts", base, () => "typed");
  expect(drafts.request("/work", "a.ts", base)).toBe(true);
  expect(drafts.queued?.text).toBe("typed");
});
test("a draft too large for the runtime stays in the page and is not handed over", () => {
  const sent: unknown[] = [];
  const drafts = new Drafts({ draft: (draft) => sent.push(draft) });
  drafts.change("/work", "a.ts", base, "é".repeat(600_000));
  expect(drafts.current?.text.length).toBe(600_000);
  expect(sent).toEqual([]);
});
