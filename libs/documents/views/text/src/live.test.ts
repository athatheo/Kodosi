import { expect, test } from "bun:test";
import { type Node as ProseNode, Schema } from "prosemirror-model";
import { Transform } from "prosemirror-transform";
import { LiveText } from "./live";

const schema = new Schema({
  nodes: {
    doc: { content: "paragraph+" },
    paragraph: {
      content: "text*",
      attrs: { id: { default: null }, align: { default: null }, indent: { default: null } },
    },
    text: {},
  },
  marks: { strong: {} },
});

function docOf(...paragraphs: [string, string][]): ProseNode {
  return schema.node(
    "doc",
    null,
    paragraphs.map(([id, text]) =>
      schema.node("paragraph", { id }, text ? [schema.text(text)] : []),
    ),
  );
}

function type(text: LiveText, words: string, at: number): void {
  text.apply(text.state.tr.insertText(words, at));
}

function shown(text: LiveText): [string, string][] {
  const paragraphs: [string, string][] = [];
  text.state.doc.forEach(({ attrs, textContent }) => {
    paragraphs.push([attrs.id, textContent]);
  });
  return paragraphs;
}

const plan = docOf(["i", "Intro"], ["p", "Plan"], ["e", "End"]);
const planEnd = 1 + "Intro".length + 2 + "Plan".length;

/** Ana wrote " A", which is on its way, and then " B". */
function anaTyped(): LiveText {
  const text = new LiveText(plan, [], "ana");
  type(text, " A", planEnd);
  text.batch();
  type(text, " B", planEnd + 2);
  return text;
}

test("typing comes onto a snapshot in which others changed the blocks around it", () => {
  for (const [known, sent] of [
    ["Plan A", "unknown"],
    ["Plan A", "taken"],
    ["Plan", "unknown"],
    ["Plan", "lost"],
  ] as const) {
    const text = anaTyped();
    const file = docOf(["i2", "Intro!"], ["p2", known], ["e2", "The end"]);
    expect(text.reopen(file, [], sent)).toBeUndefined();
    expect(shown(text)).toEqual([
      ["i2", "Intro!"],
      ["p2", "Plan A B"],
      ["e2", "The end"],
    ]);
  }
});

test("typing in a block others edited is recovered as text only once", () => {
  const file = docOf(["i2", "Intro!"], ["p2", "Plan A and C"], ["e", "End"]);
  for (const [sent, lost] of [
    ["unknown", " A B"],
    ["taken", " B"],
  ] as const) {
    const text = anaTyped();
    expect(text.reopen(file, [], sent)).toBe(lost);
    expect(text.state.doc.eq(file)).toBe(true);
    expect(text.waits).toBe(false);
  }
});

test("a batch that the document took before the snapshot does not come twice", () => {
  const input = ["x", "🚀", "é", "y"];
  const doc = docOf(["a", "ab"]);
  for (let count = 1; count <= input.length; count++) {
    const prefix = input.slice(0, count).join("");
    const accepted = docOf(["a", "a" + prefix + "b"]);
    for (const [snapshot, sent] of [
      [accepted, "unknown"],
      [accepted, "taken"],
      [doc, "unknown"],
      [doc, "lost"],
    ] as const) {
      const text = new LiveText(doc, [], "ana");
      let at = 2;
      for (const [index, words] of input.entries()) {
        type(text, words, at);
        at += words.length;
        if (index + 1 === count) text.batch();
      }
      expect(text.reopen(snapshot, [], sent)).toBeUndefined();
      expect(shown(text)).toEqual([["a", "ax🚀éyb"]]);
    }
  }
});

test("reopening an editor preserves unsent text and marks without repeating the accepted batch", () => {
  const text = anaTyped();
  text.apply(text.state.tr.addMark(planEnd + 2, planEnd + 4, schema.mark("strong")));
  const file = docOf(["i2", "Remote intro"], ["p2", "Plan A"], ["e2", "Remote end"]);
  expect(text.reopen(file, [], "taken")).toBeUndefined();
  const paragraph = text.state.doc.child(1);
  expect(paragraph.textContent).toBe("Plan A B");
  expect(paragraph.lastChild?.marks[0]?.type).toBe(schema.marks.strong);
});

test("reopening keeps local text for copying when a paragraph edit would overwrite remote formatting or identity", () => {
  const doc = docOf(["p", "Plan"]);
  for (const [attr, value] of [
    ["align", "right"],
    ["id", "reopened"],
  ] as const) {
    const text = new LiveText(doc, [], "ana");
    const indented = { ...doc.child(0).attrs, indent: "720" };
    text.apply(text.state.tr.setNodeMarkup(0, undefined, indented).insertText(" B", 5));
    const file = new Transform(doc).setNodeAttribute(0, attr, value).doc;
    expect(text.reopen(file, [], "none"), attr).toBe(" B");
    expect(text.state.doc.eq(file), attr).toBe(true);
  }
});

test("a conflicting snapshot recovers only surviving text from overlapping local edits", () => {
  const doc = docOf(["p", "abcde"]);
  const text = new LiveText(doc, [], "ana");
  const { tr } = text.state;
  text.apply(tr.insertText("old", 2).insertText("news", 2, 5).delete(5, 6).insertText("end", 9));
  expect(text.reopen(docOf(["p", "remote"]), [], "lost")).toBe("new\nend");
});
