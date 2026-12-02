// The pens of the toolbox: what each one draws, and the colors and widths it offers.

import type { Color } from "@notes/contract";
import type { Nib } from "./ink";

/** What the pencil does: draw with the pen or the marker, erase, or choose strokes with the lasso. */
export type Mode = "pen" | "marker" | "eraser" | "lasso";

/** A mode that draws. */
export type Drawing = "pen" | "marker";

/** The colors each pen offers. `undefined` is the color of the page's ink. */
export const COLORS: Readonly<Record<Drawing, readonly (Color | undefined)[]>> = {
  pen: [undefined, "blue", "red", "green", "orange", "purple"],
  marker: ["yellow", "green", "blue", "orange", "purple"],
};

/** The widths each pen offers, thin to thick, in drawing units of a drawing 1000 units wide. */
export const WIDTHS: Readonly<Record<Drawing, readonly number[]>> = {
  pen: [3, 5, 9],
  marker: [14, 22, 34],
};

export interface Choice {
  readonly color: Color | undefined;
  readonly width: number;
}

export const FIRST: Readonly<Record<Drawing, Choice>> = {
  pen: { color: undefined, width: 5 },
  marker: { color: "yellow", width: 22 },
};

export function nibOf(drawing: Drawing, choice: Choice): Nib {
  return {
    width: choice.width,
    tool: drawing === "marker" ? "marker" : undefined,
    color: choice.color,
  };
}
