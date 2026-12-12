import { expect, test } from "bun:test";
import { type Change, changesSlides, touches } from "./deck";

test("background shape edits leave the visible slide and its navigation alone", () => {
  const edit: Change = { kind: "shape", slide: "background", shape: "1", fields: { x: 10 } };
  const group: Change = {
    kind: "group",
    changes: [edit, { kind: "text", slide: "background", shape: "2", steps: [] }],
  };
  expect(changesSlides(group)).toBe(false);
  expect(touches(group, "current")).toBe(false);
  expect(touches(group, "current", "1")).toBe(false);
  expect(touches(group, "background", "1")).toBe(true);

  const remove: Change = {
    kind: "group",
    changes: [group, { kind: "removeSlide", slide: "current" }],
  };
  expect(changesSlides(remove)).toBe(true);
  expect(touches(remove, "current")).toBe(true);
});
