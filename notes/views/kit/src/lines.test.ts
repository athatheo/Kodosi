import { expect, test } from "bun:test";
import { extractPreview, parse, parseImportedMarkdown, print } from "./lines";

const page = [
  "# Release Plan",
  "Finish the total",
  "- Bullet one",
  "  - Nested bullet",
  "1. First step",
  "[ ] Ask Leo",
  "[x] Fix it",
  "> Calm note",
  "---",
  "| Item | Status |",
  "| --- | --- |",
  "| Notes | Ready |",
  "```ts",
  "const x = 1;",
  "```",
  "![](ink:a1)",
  "![](file:f1)",
  "A thought",
].join("\n");

test("a page comes back from its lines as it was", () => {
  expect(print(parse(page))).toBe(page);
  expect(parse("")).toEqual([{ kind: "text", text: "" }]);
});

test("preview extracts title, summary, and open tasks", () => {
  const info = extractPreview(page);
  expect(info.title).toBe("Release Plan");
  expect(info.summary).toBe("Finish the total");
  expect(info.openTasks).toBe(1);
  expect(info.doneTasks).toBe(1);
});

test("markdown import strips frontmatter and extracts H1 title", () => {
  const imported = parseImportedMarkdown(
    "spec.md",
    "---\ntitle: ignored\n---\n\n# My Spec\n\n- First item\n- Second item\n",
  );
  expect(imported.title).toBe("My Spec");
  expect(imported.body).toBe("- First item\n- Second item");

  const fallback = parseImportedMarkdown("meeting-notes.md", "Hello world");
  expect(fallback.title).toBe("meeting-notes");
  expect(fallback.body).toBe("Hello world");
});
