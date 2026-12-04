---
name: kodosi-documents
description: "Create .docx, .xlsx, and .pptx files, and read and co-edit them, PDFs, and text files (.txt, .json, .yaml, .yml, .toml, .xml) live alongside people in a Kodosi session so edits appear immediately under your name without overwriting each other. Use when drafting or co-editing a document with the user on the canvas (Markdown and HTML are read-only there; Office files cost more, so not for reports or other artifacts unless the user asks), and instead of scripts or libraries for any .docx, .xlsx, .pptx, or .pdf file or any text file currently open on the canvas."
---

# Kodosi documents

`kodosi doc` creates Office files and reads and edits live documents. When people have a file open
on the canvas, your edits appear immediately under your name and you see theirs in real time; when
no one has it open, edits save in place while leaving untouched parts byte-intact.

HTML and Markdown are read-only on the canvas, so use them for presenting plans, comparisons, or
reports to read (or for repo docs that must stay Markdown). When drafting or editing a document
together with the user, prefer a live `.docx` (or `.xlsx`, `.pptx`, or text file) and open it
right away with `kodosi show <file>`. Office files cost more, so use them only when the document
is the goal or the user asks.

Text files keep their line endings and BOM. If a file exceeds live editing limits (10,000 lines or
512 KB), `kodosi doc` tells you so you can fall back to normal file tools.

## Commands

- `kodosi doc new <file>`: creates a `.docx`, `.xlsx`, or `.pptx` file. Pass `--from <file>` to
  generate a document or presentation from Markdown, or a spreadsheet from CSV or JSON.
- `kodosi doc read <file>`: prints the document with block IDs, cell coordinates, or line numbers,
  plus the current `rev`. Use `--where <place>` to scope to one block ID, a range like
  `Sheet1!A1:C9`, a slide ID, a page number, or text line ranges like `12`, `10-20`, or `10-`.
  Text reads cap at 2,000 lines and truncate lines past 2,000 characters.
- `kodosi doc guide <docx|xlsx|pptx|pdf|text> [op]`: prints available operations and their JSON
  schemas.
- `kodosi doc apply <file> --ops '<json>' --base <rev> [--track]`: applies a batch of operations
  atomically (all or nothing) against `<rev>` from your last `read` or `apply`, returning the new
  `rev`. `--ops` also accepts a JSON file path. On `.docx`, `--track` records text edits as
  tracked-change suggestions users can accept or reject (other ops apply directly); prefer it when
  the user should review your changes.
- `kodosi doc check <file>`: checks `.xlsx` formula errors, `.pptx` overflowing shapes and empty
  placeholders, and `.docx`/`.pdf` tracked-change or note counts.
- `kodosi doc selection <file>`: lists active viewers and their current selections using `read`
  IDs (block ID + text, cell range like `Sheet1!B2:C4`, slide + shape, page + note, or line/column
  + selected text). Useful whenever someone says "this part" or "here".
- `kodosi doc render <file>`: renders pages, slides, sheets, or text screens as images and prints
  their paths (pass `--out <folder>` to choose the output directory).

## Operations

Each operation is a JSON object identified by `"op"`:

```json
[
  { "op": "replaceText", "find": "Q3", "with": "Q4" },
  { "op": "insertParagraph", "text": "Next steps", "style": "Heading2", "after": "<block id>" }
]
```

- Spreadsheets: `{ "op": "setCell", "sheet": "Sheet1", "cell": "B4", "formula": "=SUM(B2:B3)" }`.
  Subsequent `read` calls show the evaluated value.
- Presentations: `{ "op": "addSlide" }`, then run `read` to get the new slide and shape IDs before
  calling `setText`.
- PDFs: `{ "op": "setField", "name": "Name", "value": "Ana" }`. `addNote` places a yellow box note
  using bottom-left PDF points in the unrotated page within each page's `width` and `height` from
  `read` (`rotation` tells how `render` turned the page). Its fields are `page`, `x`, `y`, `text`,
  optional `width`/`height` (defaulting to 24 pt), and `kind` (`Text`, `FreeText`, or `Highlight`,
  which only changes how other PDF apps show it); `read` returns no text positions, so verify
  placement with `kodosi doc render`. `redact` permanently removes content in
  `[left, bottom, right, top]` rects and saves immediately.
- Text files: `{ "op": "replaceText", "find": "port: 80\n", "with": "port: 8080\n" }` matches
  uniquely (including multi-line strings); include more surrounding context or pass `"all": true`.
  `insertLines`, `replaceLines`, and `deleteLines` take line numbers as of your `--base` revision,
  with all ops in one batch indexed against it.

## Workflow

1. For a new Office file, run `kodosi doc new <file>` (or `kodosi doc new letter.docx --from letter.md`
   to turn Markdown into a live document).
2. Run `kodosi doc read` to get IDs and `rev` (and `kodosi doc selection` if the user refers to
   their selection), then send small `apply` batches so viewers see changes arrive cleanly.
3. Unrelated edits merge automatically; `apply` only refuses when someone concurrently changed the
   same block, cell, shape, note, or field (for text files, line-numbered ops are refused after any
   edit since `--base`). On a conflict or reopen, re-read and rebuild your ops against the new
   state instead of forcing them.
4. When finished, run `kodosi doc check` for spreadsheets or presentations, run `kodosi doc render`
   and inspect the images after layout or PDF note changes, and re-run `kodosi show <file>` if the
   user should review it.
