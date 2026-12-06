import type { Color, Paper } from "@notes/contract";
import type { Nib } from "./ink";

export type Mode = "pen" | "fineliner" | "marker" | "shape" | "eraser" | "lasso";
export type ShapeKind = "line" | "arrow" | "rect" | "circle";
export type Drawing = "pen" | "fineliner" | "marker";
export type PaperKind = Paper | undefined;

export const COLORS: Readonly<Record<Drawing, readonly (Color | undefined)[]>> = {
  pen: [undefined, "blue", "red", "green", "orange", "purple"],
  fineliner: [undefined, "blue", "red", "green", "orange", "purple"],
  marker: ["yellow", "green", "blue", "orange", "purple", "red"],
};

export const WIDTHS: Readonly<Record<Drawing, readonly number[]>> = {
  pen: [2, 4, 6, 9, 13],
  fineliner: [2, 3, 5, 8, 11],
  marker: [12, 18, 26, 34, 44],
};

export interface Choice {
  readonly color: Color | undefined;
  readonly width: number;
}

export const FIRST: Readonly<Record<Drawing, Choice>> = {
  pen: { color: undefined, width: 4 },
  fineliner: { color: undefined, width: 3 },
  marker: { color: "yellow", width: 26 },
};

export const DEFAULT_PRESETS: readonly Choice[] = [
  { color: undefined, width: 4 },
  { color: "blue", width: 5 },
  { color: "orange", width: 5 },
];

export function nibOf(drawing: Drawing, choice: Choice): Nib {
  return {
    width: choice.width,
    tool: drawing === "marker" ? "marker" : undefined,
    color: choice.color,
  };
}
