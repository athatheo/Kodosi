import { expect, test } from "bun:test";
import {
  blocks,
  cut,
  ended,
  insert,
  joinBack,
  joinForward,
  nearest,
  parse,
  print,
  split,
  toggled,
  typed,
} from "./lines";

const page = "Finish the total\n[ ] Ask Leo\n[x] Fix it\n![](ink:a1)\nA thought";

test("a page comes back from its lines as it was", () => {
  expect(print(parse(page))).toBe(page);
  expect(parse("")).toEqual([{ kind: "text", text: "" }]);
});

test("return after a task starts the next task, and on an empty task ends the tasks", () => {
  const next = split(parse("[x] Fix it"), { line: 0, at: 6 });
  expect(print(next.lines)).toBe("[x] Fix it\n[ ] ");
  const ended = split(next.lines, next.caret);
  expect(print(ended.lines)).toBe("[x] Fix it\n");
  expect(ended.caret).toEqual({ line: 1, at: 0 });
});

test("return at the start of a line opens a line above and leaves the line as it was", () => {
  const above = split(parse("[x] Fix it\nPlain"), { line: 0, at: 0 });
  expect(print(above.lines)).toBe("[ ] \n[x] Fix it\nPlain");
  expect(above.caret).toEqual({ line: 1, at: 0 });
  expect(print(split(above.lines, { line: 2, at: 0 }).lines)).toBe("[ ] \n[x] Fix it\n\nPlain");
});

test("backspace at the start of a line unmakes a task, then joins the line before", () => {
  const plain = joinBack(parse("One\n[ ] Two"), 1);
  expect(print(plain?.lines ?? [])).toBe("One\nTwo");
  const joined = joinBack(plain?.lines ?? [], 1);
  expect(print(joined?.lines ?? [])).toBe("OneTwo");
  expect(joined?.caret).toEqual({ line: 0, at: 3 });
  expect(joinBack(parse("![](ink:a1)\nTwo"), 1)).toBeUndefined();
  expect(print(joinForward(parse("[ ] One\nTwo"), 0)?.lines ?? [])).toBe("[ ] OneTwo");
});

test("a selection across lines and a drawing goes as one", () => {
  const left = cut(parse(page), { line: 1, at: 3 }, { line: 4, at: 1 });
  expect(print(left.lines)).toBe("Finish the total\n[ ] Ask thought");
  expect(left.caret).toEqual({ line: 1, at: 3 });
});

test("typing over a whole line that a triple click selected leaves the next line where it is", () => {
  const lines = parse("One\n[ ] Two\n![](ink:a1)\nFour");
  const to = ended(lines, { line: 0, at: 0 }, { line: 1, at: 0 });
  expect(to).toEqual({ line: 0, at: 3 });
  const cleared = cut(lines, { line: 0, at: 0 }, to);
  expect(print(insert(cleared.lines, cleared.caret, "x").lines)).toBe(
    "x\n[ ] Two\n![](ink:a1)\nFour",
  );
  expect(ended(lines, { line: 1, at: 0 }, { line: 3, at: 0 })).toEqual({ line: 2, at: 0 });
  expect(ended(lines, { line: 0, at: 1 }, { line: 1, at: 2 })).toEqual({ line: 1, at: 2 });
});

test("on a page of things to copy, a task prefix is part of the text", () => {
  const prompt = "Checklist\n[ ] run the tests\n[x] read the diff";
  expect(parse(prompt, false).every((line) => line.kind === "text")).toBe(true);
  expect(print(parse(prompt, false))).toBe(prompt);
  const pasted = insert(parse("", false), { line: 0, at: 0 }, prompt, false);
  expect(print(pasted.lines)).toBe(prompt);
});

test("the caret follows its line to the nearest line with the same words", () => {
  const lines = parse("[ ] call\nnotes\n[ ] call\nmore\n[ ] call");
  expect(nearest(lines, { kind: "open", text: "call" }, 3)).toBe(2);
  expect(nearest(lines, { kind: "open", text: "call" }, 4)).toBe(4);
  expect(nearest(lines, { kind: "done", text: "call" }, 1)).toBe(-1);
});

test("pasted lines keep their tasks", () => {
  const pasted = insert(parse("Start end"), { line: 0, at: 6 }, "one\n[ ] two\nthree ");
  expect(print(pasted.lines)).toBe("Start one\n[ ] two\nthree end");
  expect(pasted.caret).toEqual({ line: 2, at: 6 });
  const list = insert(parse("Today\n"), { line: 1, at: 0 }, "- [ ] one\n- [x] two");
  expect(print(list.lines)).toBe("Today\n[ ] one\n[x] two");
  expect(list.caret).toEqual({ line: 2, at: 3 });
});

test("what a person types for a task makes one", () => {
  expect(typed({ kind: "text", text: "[] milk" })).toEqual({ kind: "open", text: "milk" });
  expect(typed({ kind: "text", text: "- [x] milk" })).toEqual({ kind: "done", text: "milk" });
  expect(typed({ kind: "text", text: "[link] milk" }).kind).toBe("text");
  expect(typed({ kind: "open", text: "[] milk" })).toEqual({ kind: "open", text: "milk" });
  expect(print(toggled(toggled(parse("milk"), 0), 0))).toBe("[x] milk");
});

test("on a page of things to copy, a name stands over its text", () => {
  const found = blocks(parse("Plan first\nDon't edit yet.\nWait for my go.\n\nReview\n\nAlone"));
  expect(found).toEqual([
    { name: 0, text: "Don't edit yet.\nWait for my go." },
    { name: 4, text: "Review" },
    { name: 6, text: "Alone" },
  ]);
});
