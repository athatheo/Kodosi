import { expect, test } from "bun:test";
import { type Node as ProseNode, Schema } from "@tiptap/pm/model";
import { EditorState } from "@tiptap/pm/state";
import { type Step, Transform } from "@tiptap/pm/transform";
import { collab } from "prosemirror-collab";
import { Waiting } from "./waiting";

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

function typed(state: EditorState, text: string, at: number): EditorState {
  return state.apply(state.tr.insertText(text, at));
}

function copyOf(doc: ProseNode, type: (state: EditorState) => EditorState) {
  const waiting = new Waiting();
  waiting.loaded(doc, undefined, "none");
  const state = type(EditorState.create({ doc, plugins: [collab({ clientID: "me" })] }));
  return { waiting, state };
}

function shown(snapshot: ProseNode, steps: readonly Step[]): [string, string][] {
  const transform = new Transform(snapshot);
  for (const step of steps) transform.step(step);
  const paragraphs: [string, string][] = [];
  transform.doc.forEach((paragraph) => {
    paragraphs.push([paragraph.attrs.id as string, paragraph.textContent]);
  });
  return paragraphs;
}

const plan = docOf(["i", "Intro"], ["p", "Plan"], ["e", "End"]);
const planEnd = 1 + "Intro".length + 2 + "Plan".length;

function anaTyped() {
  const copy = copyOf(plan, (state) => typed(typed(state, " A", planEnd), " B", planEnd + 2));
  copy.waiting.sending(1);
  return copy;
}

test("typing comes onto a snapshot in which others changed the blocks around it", () => {
  const { waiting, state } = anaTyped();
  const snapshot = docOf(["i2", "Intro!"], ["p2", "Plan A"], ["e2", "The end"]);
  const carried = waiting.loaded(snapshot, state, "unknown");
  expect(shown(snapshot, carried.steps)).toEqual([
    ["i2", "Intro!"],
    ["p2", "Plan A B"],
    ["e2", "The end"],
  ]);
  expect(carried.lost).toBeUndefined();
  const without = docOf(["i2", "Intro!"], ["p2", "Plan"], ["e2", "The end"]);
  for (const sent of ["unknown", "lost"] as const) {
    const lost = anaTyped();
    expect(shown(without, lost.waiting.loaded(without, lost.state, sent).steps)).toEqual([
      ["i2", "Intro!"],
      ["p2", "Plan A B"],
      ["e2", "The end"],
    ]);
  }
});

test("typing in a block that others changed too comes back as text and never twice", () => {
  const snapshot = docOf(["i2", "Intro!"], ["p2", "Plan A and C"], ["e", "End"]);
  const unknown = anaTyped();
  const carried = unknown.waiting.loaded(snapshot, unknown.state, "unknown");
  expect(carried.steps).toEqual([]);
  expect(carried.lost).toBe(" A B");
  const taken = anaTyped();
  expect(taken.waiting.loaded(snapshot, taken.state, "taken")).toEqual({ steps: [], lost: " B" });
});

test("a batch that the document took before the snapshot does not come twice", () => {
  const doc = docOf(["a", "ab"]);
  const withX = docOf(["a", "axb"]);
  const type = (state: EditorState) => typed(typed(state, "x", 2), "y", 3);
  for (const [snapshot, sent] of [
    [withX, "unknown"],
    [withX, "taken"],
    [doc, "unknown"],
    [doc, "lost"],
  ] as const) {
    const { waiting, state } = copyOf(doc, type);
    waiting.sending(1);
    expect(shown(snapshot, waiting.loaded(snapshot, state, sent).steps)).toEqual([["a", "axyb"]]);
  }
});

test("reopening an editor preserves unsent text and marks without repeating the accepted batch", () => {
  const { waiting, state } = copyOf(plan, (start) => {
    const first = typed(start, " A", planEnd);
    const second = typed(first, " B", planEnd + 2);
    return second.apply(second.tr.addMark(planEnd + 2, planEnd + 4, schema.mark("strong")));
  });
  waiting.sending(1);
  const reopened = new Schema(schema.spec);
  const snapshot = reopened.nodeFromJSON(
    docOf(["i2", "Remote intro"], ["p2", "Plan A"], ["e2", "Remote end"]).toJSON(),
  );
  const carried = waiting.loaded(snapshot, state, "taken");
  expect(carried.lost).toBeUndefined();
  const moved = new Transform(snapshot);
  for (const step of carried.steps) moved.step(step);
  expect(moved.doc.child(1).textContent).toBe("Plan A B");
  expect(moved.doc.child(1).lastChild?.marks[0]?.type).toBe(reopened.marks.strong);
});

test("reopening keeps local text for copying when a paragraph edit would overwrite remote formatting or identity", () => {
  const doc = docOf(["p", "Plan"]);
  for (const [attr, value] of [
    ["align", "right"],
    ["id", "reopened"],
  ] as const) {
    const { waiting, state } = copyOf(doc, (start) =>
      start.apply(
        start.tr
          .setNodeMarkup(0, undefined, { ...doc.child(0).attrs, indent: "720" })
          .insertText(" B", 5),
      ),
    );
    const remote = new Transform(doc).setNodeAttribute(0, attr, value).doc;
    const snapshot = new Schema(schema.spec).nodeFromJSON(remote.toJSON());
    const carried = waiting.loaded(snapshot, state, "none");
    expect(carried.steps, attr).toHaveLength(0);
    expect(carried.lost, attr).toBe(" B");
  }
});
