import { expect, test } from "bun:test";
import { history, redo, undo } from "@tiptap/pm/history";
import { EditorState, TextSelection, type Transaction } from "@tiptap/pm/state";
import { collab, receiveTransaction, sendableSteps } from "prosemirror-collab";
import { schema } from "./schema";

test("redo restores the selected text after a concurrent insertion before it", () => {
  const doc = schema.node("doc", null, [schema.node("line", null, [schema.text("abcxyz")])]);
  let state = EditorState.create({ doc, plugins: [history(), collab({ clientID: "me" })] });
  const apply = (transaction: Transaction) => {
    state = state.apply(transaction);
  };
  const remote = state.tr.insertText("!", 1);
  const edit = state.tr.insertText("123", 4);
  apply(edit.setSelection(TextSelection.create(edit.doc, 4, 7)));
  apply(receiveTransaction(state, remote.steps, ["peer"], { mapSelectionBackward: true }));
  const local = sendableSteps(state);
  if (!local) throw new Error("The local edit should still be pending.");
  apply(receiveTransaction(state, local.steps, ["me"], { mapSelectionBackward: true }));
  expect(undo(state, apply)).toBe(true);
  expect(state.doc.textContent).toBe("!abcxyz");
  expect(redo(state, apply)).toBe(true);
  expect(state.doc.textContent).toBe("!abc123xyz");
  expect(state.doc.textBetween(state.selection.from, state.selection.to)).toBe("123");
});
