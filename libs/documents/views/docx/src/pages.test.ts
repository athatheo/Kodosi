import { expect, test } from "bun:test";
import { getSchema } from "@tiptap/core";
import { EditorState } from "@tiptap/pm/state";
import { DecorationSet } from "@tiptap/pm/view";
import { pageDecorations } from "./pages";
import { extensions } from "./schema";

const schema = getSchema(extensions);
const paragraph = (text: string) => schema.node("paragraph", null, schema.text(text));
const doc = schema.node("doc", null, [paragraph("One"), paragraph("Two")]);
const gap = { position: 5, kind: "block", height: 140, end: 60, left: 24 } as const;

test("a replacement can drop a page break without changing its measured position", () => {
  const before = pageDecorations(doc, DecorationSet.empty, [gap], 430);
  const change = EditorState.create({ doc }).tr.replaceWith(0, doc.content.size, [
    paragraph("New"),
    paragraph("Two"),
  ]);
  const mapped = before.map(change.mapping, change.doc);
  expect(mapped.find()).toHaveLength(0);
  const after = pageDecorations(change.doc, mapped, [gap], 430);
  expect(after.find().map((widget) => widget.from)).toEqual([5]);
});

test("typing before a page break reuses the correctly mapped widget", () => {
  const before = pageDecorations(doc, DecorationSet.empty, [gap], 430);
  const change = EditorState.create({ doc }).tr.insertText("Hi ", 1);
  const mapped = before.map(change.mapping, change.doc);
  const moved = { ...gap, position: 8 };
  expect(pageDecorations(change.doc, mapped, [moved], 430)).toBe(mapped);
});

test("page gaps follow the sheet width, paragraph indent and bottom margin", () => {
  const before = pageDecorations(doc, DecorationSet.empty, [gap], 430);
  const key = before.find()[0]?.spec.key;
  expect(key).toBeDefined();
  const resize = pageDecorations(doc, before, [gap], 500);
  expect(resize.find()[0]?.spec.key).not.toBe(key);
  for (const change of [{ left: 48 }, { end: 70 }, { height: 150 }]) {
    const updated = pageDecorations(doc, before, [{ ...gap, ...change }], 430);
    expect(updated.find()[0]?.spec.key).not.toBe(key);
  }
  expect(pageDecorations(doc, before, [gap], 430.1)).toBe(before);
});
