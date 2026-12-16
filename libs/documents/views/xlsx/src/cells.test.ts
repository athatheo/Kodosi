import { expect, test } from "bun:test";
import { type CellUpdate, cellPatch } from "./cells";
import { SheetFitting, touches } from "./change";

test("a local edit only masks matching fields of an incoming range", () => {
  const cell = { row: 0, column: 1 };
  const typing: CellUpdate = { kind: "cells", sheet: "s", cells: [{ ...cell, value: "draft" }] };
  const painting: CellUpdate = {
    kind: "cells",
    sheet: "s",
    cells: [{ ...cell, look: { bold: true } }],
  };
  const style: CellUpdate = {
    kind: "format",
    sheet: "s",
    range: [0, 1, 0, 1],
    look: { italic: true },
  };
  const clear: CellUpdate = { kind: "clear", sheet: "s", range: [0, 0, 1048575, 16383] };
  const data = { 0: { 1: { v: "draft" } } };
  expect(cellPatch(style, [typing], data, "new")).toEqual({ 0: { 1: { s: "new" } } });
  expect(cellPatch(style, [painting], data, "new")).toEqual({});
  expect(cellPatch(clear, [typing], data, null)).toEqual({});
  expect(cellPatch(clear, [painting], data, null)).toEqual({
    0: { 1: { v: null, t: null, f: null, si: null } },
  });
  const both: CellUpdate = { kind: "cells", sheet: "s", cells: [{ ...cell, value: 3, style: 2 }] };
  expect(cellPatch(both, [{ kind: "group", changes: [typing, painting] }], data, null)).toEqual({});
  expect(touches(style, "s", 0, 1)).toBe(true);
  expect(touches(style, "s", 1, 1)).toBe(false);
});

test("whole column updates visit allocated cells and leave other columns alone", () => {
  const change: CellUpdate = {
    kind: "format",
    sheet: "s",
    range: [0, 1, 1048575, 2],
    look: { bold: true },
  };
  const data = { 0: { 0: { v: 1 }, 1: { v: 2 } }, 10000: { 2: { f: "=A1" }, 3: { v: 3 } } };
  expect(cellPatch(change, [], data, "bold")).toEqual({
    0: { 1: { s: "bold" } },
    10000: { 2: { s: "bold" } },
  });
});

test("an unsent edit keeps the old formatting when a workbook reuses a style number", () => {
  const previous = [{ font: "Calibri" }, { italic: true }, { bold: true }];
  const fitting = new SheetFitting(["s"], previous, [{ font: "Calibri" }, { underline: true }]);
  const cells = [
    { row: 0, column: 0, style: 0 },
    { row: 1, column: 0, value: "draft", style: 1 },
    { row: 2, column: 0, style: 2 },
    { row: 3, column: 0, style: null },
  ];
  expect(fitting.fit({ kind: "cells", sheet: "s", cells })).toEqual({
    kind: "cells",
    sheet: "s",
    cells: [
      { row: 0, column: 0, style: 0 },
      { row: 1, column: 0, value: "draft", look: { italic: true } },
      { row: 2, column: 0, look: { bold: true } },
      { row: 3, column: 0, style: null },
    ],
  });
});
