import type { Color, Eraser, Pen, Tip, Tools, Width } from "@notes/contract";
import type { Nib } from "./ink";

export type ShapeKind = "line" | "arrow" | "rect" | "circle" | "triangle" | "diamond";
export type Mode = Tip | "shape" | "eraser" | "lasso";

/** What the hand holds, and how each of it works. The other end of a pen erases, whatever is in hand. */
export interface InHand {
  readonly mode: Mode;
  readonly nib: Nib;
  readonly shape: ShapeKind;
  readonly eraserRadius: number;
}

export const WIDTHS: Readonly<Record<Tip, Readonly<Record<Width, number>>>> = {
  pen: { fine: 2, thin: 4, medium: 6, thick: 9, bold: 13 },
  fineliner: { fine: 2, thin: 3, medium: 5, thick: 8, bold: 11 },
  marker: { fine: 12, thin: 18, medium: 26, thick: 34, bold: 44 },
};

export const ERASERS: Readonly<Record<Eraser, number>> = { small: 6, medium: 14, large: 26 };

const INKS = [undefined, "blue", "red", "green", "orange", "purple"] as const;
const MARKS = ["yellow", "green", "blue", "orange", "purple", "red"] as const;

/** The tools of a device where nobody changed them yet. */
export const TOOLS: Tools = {
  pens: [
    { tip: "pen", width: "thin" },
    { tip: "fineliner", color: "green", width: "thin" },
    { tip: "marker", color: "yellow", width: "medium" },
  ],
  held: 0,
  eraser: "medium",
  once: false,
  side: "left",
  sketch: false,
  folded: false,
};

export function colorsOf(tip: Tip): readonly (Color | undefined)[] {
  return tip === "marker" ? MARKS : INKS;
}

export function nibOf({ tip, color, width }: Pen): Nib {
  return { width: WIDTHS[tip][width], tool: tip === "marker" ? "marker" : undefined, color };
}

/** The same pen in another color. Without one it writes as the words do. */
export function withColor({ tip, width }: Pen, color: Color | undefined): Pen {
  return { tip, ...(color && { color }), width };
}

/** The same pen with another tip. A marker is never as dark as the words, and a pen never yellow. */
export function withTip({ color, width }: Pen, tip: Tip): Pen {
  const colors = colorsOf(tip);
  return withColor({ tip, width }, colors.includes(color) ? color : colors[0]);
}
