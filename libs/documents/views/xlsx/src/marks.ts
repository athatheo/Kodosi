import type { Viewport } from "@univerjs/preset-sheets-core";

type Pane = Pick<
  Viewport,
  "left" | "top" | "width" | "height" | "viewportScrollX" | "viewportScrollY"
>;
type Bounds = Pick<DOMRect, "left" | "top" | "right" | "bottom">;

// Cell coordinates are in the unscaled sheet. A selection can span all four
// panes, but each pane scrolls independently. Join only the visible pieces.
export function visibleMark(range: Bounds, panes: readonly Pane[], zoom: number): Bounds | null {
  let left = Infinity;
  let top = Infinity;
  let right = -Infinity;
  let bottom = -Infinity;
  for (const pane of panes) {
    const x = Math.max(pane.left, (range.left - pane.viewportScrollX) * zoom);
    const y = Math.max(pane.top, (range.top - pane.viewportScrollY) * zoom);
    const endX = Math.min(
      pane.left + (pane.width ?? 0),
      (range.right - pane.viewportScrollX) * zoom,
    );
    const endY = Math.min(
      pane.top + (pane.height ?? 0),
      (range.bottom - pane.viewportScrollY) * zoom,
    );
    if (endX <= x || endY <= y) continue;
    left = Math.min(left, x);
    top = Math.min(top, y);
    right = Math.max(right, endX);
    bottom = Math.max(bottom, endY);
  }
  return right > left && bottom > top ? { left, top, right, bottom } : null;
}
