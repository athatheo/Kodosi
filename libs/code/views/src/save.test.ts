import { expect, test } from "bun:test";
import { reconcile, sameDraft } from "./save";

const saved = { root: "/work", path: "a.ts", text: "draft", version: "original.1" };
const base = { text: "original", version: "original.1", editable: true };

test("a restored old draft cannot adopt a newer file as the basis for Save", () => {
  const newer = { ...base, text: "agent", version: "agent.2" };
  expect(() => reconcile(saved, newer, newer)).toThrow("changed");
  expect(() => reconcile(saved, base, newer)).toThrow("changed");
  expect(() => reconcile(saved, newer, base)).toThrow("changed");
  expect(() => reconcile(saved, base, { ...base, committing: true })).toThrow("committing");
  expect(reconcile(saved, base, { ...base, version: "original.2" })).toBeUndefined();
});

test("a lost Save reply can be verified without writing twice or including later typing", () => {
  const written = { ...base, text: saved.text, version: "saved.2" };
  expect(reconcile(saved, base, written)).toBe(written);
  expect(sameDraft(saved, { ...saved, text: "typed later" }, saved.root)).toBe(true);
  expect(sameDraft(saved, { ...saved, version: "updated.2" }, saved.root)).toBe(false);
  expect(sameDraft(saved, saved, "/other")).toBe(false);
  expect(sameDraft(saved, { ...saved, path: "b.ts" }, saved.root)).toBe(false);
  expect(sameDraft(saved, undefined, saved.root)).toBe(false);
});
