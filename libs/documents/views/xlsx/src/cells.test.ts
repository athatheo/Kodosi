import { expect, test } from "bun:test";
import { type CellUpdate, cellPatch } from "./cells";
import { type Change, SheetFitting, syncLooks, touches } from "./change";
import type { Look } from "./look";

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

test("a deferred style-table replacement cannot retarget a pending edit", () => {
  const red = { color: "FF0000" };
  const blue = { color: "0000FF" };
  const old = [{}, red];
  const change: Change = { kind: "columnStyle", sheet: "s", column: 0, look: blue, style: 1 };
  const registered = new Map<number, Look>();
  expect(syncLooks(change, old, (id, look) => registered.set(id, look))).toBe(false);
  expect(registered.size).toBe(0);
  const fitting = new SheetFitting(["s"], old, [{}, blue]);
  expect(
    fitting.fit({ kind: "cells", sheet: "s", cells: [{ row: 0, column: 0, style: 1 }] }),
  ).toEqual({ kind: "cells", sheet: "s", cells: [{ row: 0, column: 0, look: red }] });
});

test("incoming look updates register newly assigned style indices and flag unknown indices", () => {
  const looks: (Look | undefined)[] = [{ font: "Calibri" }];
  const registered = new Map<number, Look>();
  const record = (index: number, look: Look) => registered.set(index, look);

  const cellLook: Look = { bold: true, color: "112233" };
  const fmtLook: Look = { italic: true };
  const colLook: Look = { underline: true };

  // Earlier-joined viewer receives style index 1 via cells, 2 via format, 3 via columnStyle.
  const batch: Change = {
    kind: "group",
    changes: [
      { kind: "cells", sheet: "s", cells: [{ row: 0, column: 0, style: 1, look: cellLook }] },
      { kind: "format", sheet: "s", range: [1, 0, 1, 0], look: fmtLook, style: 2 },
      { kind: "columnStyle", sheet: "s", column: 2, look: colLook, style: 3 },
      // Later peer copies cell using only numeric style index 1 (without look).
      { kind: "cells", sheet: "s", cells: [{ row: 2, column: 0, style: 1 }] },
    ],
  };
  expect(syncLooks(batch, looks, record)).toBe(true);
  expect(looks[1]).toEqual(cellLook);
  expect(looks[2]).toEqual(fmtLook);
  expect(looks[3]).toEqual(colLook);
  expect(registered.get(1)).toEqual(cellLook);
  expect(registered.get(2)).toEqual(fmtLook);
  expect(registered.get(3)).toEqual(colLook);

  // cellPatch assigns the registered numeric style ID when both style and look arrive.
  expect(
    cellPatch(
      { kind: "cells", sheet: "s", cells: [{ row: 0, column: 0, style: 1, look: cellLook }] },
      [],
      {},
      null,
    ),
  ).toEqual({ 0: { 0: { s: "1" } } });

  // An unknown numeric style index without look triggers a snapshot reload.
  expect(
    syncLooks(
      { kind: "cells", sheet: "s", cells: [{ row: 3, column: 0, style: 99 }] },
      looks,
      record,
    ),
  ).toBe(false);
});
