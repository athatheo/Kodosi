import type { Color } from "@notes/contract";
import type { Nib } from "./ink";

export type Mode = "pen" | "marker" | "eraser" | "lasso";

export type Drawing = "pen" | "marker";

export const COLORS: Readonly<Record<Drawing, readonly (Color | undefined)[]>> = {
  pen: [undefined, "blue", "red", "green", "orange", "purple"],
  marker: ["yellow", "green", "blue", "orange", "purple"],
};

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
