import type { Color, Paper } from "@notes/contract";
import type { Nib } from "./ink";

export type Mode = "pen" | "fineliner" | "marker" | "shape" | "eraser" | "lasso";
export type ShapeKind = "line" | "arrow" | "rect" | "circle" | "triangle" | "diamond";
export type Drawing = "pen" | "fineliner" | "marker";
export type PaperKind = Paper | undefined;

export const PEN_COLORS = [undefined, "blue", "red", "green", "orange", "purple"] as const;
export const MARKER_COLORS = ["yellow", "green", "blue", "orange", "purple", "red"] as const;

export const WIDTHS: Readonly<Record<Drawing, readonly number[]>> = {
  pen: [2, 4, 6, 9, 13],
  fineliner: [2, 3, 5, 8, 11],
  marker: [12, 18, 26, 34, 44],
};

export const ERASERS = [6, 14, 26] as const;

export interface Choice {
  readonly color: Color | undefined;
  readonly step: number;
}

export const DEFAULT_PRESETS: readonly [Choice, Choice, Choice] = [
  { color: undefined, step: 1 },
  { color: "blue", step: 2 },
  { color: "orange", step: 2 },
];

export const MARKER_PRESETS: typeof DEFAULT_PRESETS = [
  { color: "yellow", step: 2 },
  { color: "green", step: 2 },
  { color: "blue", step: 2 },
];

export function nibOf(drawing: Drawing, choice: Choice): Nib {
  return {
    width: WIDTHS[drawing][choice.step]!,
    tool: drawing === "marker" ? "marker" : undefined,
    color: choice.color,
  };
}
