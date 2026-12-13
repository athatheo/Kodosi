import { expect, test } from "bun:test";
import { visibleMark } from "./marks";

const corner = { left: 46, top: 20, width: 88, height: 24, viewportScrollX: 0, viewportScrollY: 0 };
const rows = { ...corner, top: 44, height: 240, viewportScrollY: 120 };
const columns = { ...corner, left: 134, width: 440, viewportScrollX: 176 };
const main = { ...rows, left: columns.left, width: columns.width, viewportScrollX: 176 };
const panes = [main, rows, columns, corner];

test("a frozen cell stays fixed while both axes scroll", () => {
  const first = { left: 46, top: 20, right: 134, bottom: 44 };
  expect(visibleMark(first, panes, 1)).toEqual(first);
  expect(visibleMark({ left: 134, top: 44, right: 222, bottom: 68 }, panes, 1)).toBeNull();
  expect(visibleMark({ left: 46, top: 164, right: 134, bottom: 188 }, panes, 1)).toEqual({
    ...first,
    top: 44,
    bottom: 68,
  });
  expect(visibleMark({ left: 310, top: 20, right: 398, bottom: 44 }, panes, 1)).toEqual({
    ...first,
    left: 134,
    right: 222,
  });
});

test("a range crossing the freeze line has one visible outline", () => {
  expect(visibleMark({ left: 46, top: 20, right: 398, bottom: 188 }, panes, 1)).toEqual({
    left: 46,
    top: 20,
    right: 222,
    bottom: 68,
  });
});

test("scroll is in sheet units and clipping is in display pixels", () => {
  const panes = [{ ...main, left: 201, top: 66, viewportScrollX: 186, viewportScrollY: 121 }];
  expect(visibleMark({ left: 310, top: 164, right: 398, bottom: 188 }, panes, 1.5)).toEqual({
    left: 201,
    top: 66,
    right: 318,
    bottom: 100.5,
  });
});
