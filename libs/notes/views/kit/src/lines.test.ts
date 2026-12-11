import { expect, test } from "bun:test";
import { cut, extractPreview, parse, parseImportedMarkdown, print } from "./lines";
import { parseTable, printTable } from "./table";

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

  const fenced = [
    "Title",
    "Summary",
    "```md",
    "[ ] example, not a task",
    "    ```",
    "[ ] actual task",
  ].join("\n");
  expect(extractPreview(fenced)).toEqual({
    title: "Title",
    summary: "Summary",
    openTasks: 1,
    doneTasks: 0,
  });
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

test("table cells preserve literal pipes and backslashes", () => {
  for (let width = 0; width <= 6; width++) {
    for (let mask = 0; mask < 1 << width; mask++) {
      const cell = Array.from({ length: width }, (_, i) => (mask & (1 << i) ? "|" : "\\")).join("");
      const original = {
        headers: ["A" + cell + "B", "Path\\Dir"],
        rows: [
          [cell, "keep"],
          ["x|y", "λ" + cell],
        ],
      };
      expect(parseTable(printTable(original))).toEqual(original);
    }
  }
});

test("standard markdown checklists parse and cut preserves list metadata", () => {
  const parsed = parse("- [ ] Review\n  - [x] Done\n  7. hello there");
  expect(parsed[0]).toEqual({ kind: "open", text: "Review" });
  expect(parsed[1]).toEqual({ kind: "done", text: "Done", indent: 1 });
  const after = cut(parsed, { line: 2, at: 1 }, { line: 2, at: 4 });
  expect(after.lines[2]).toEqual({ kind: "ol", text: "ho there", ordinal: 7, indent: 1 });
});
