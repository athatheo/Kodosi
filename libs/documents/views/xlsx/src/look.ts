import {
  BooleanNumber,
  HorizontalAlign,
  type IStyleData,
  type Nullable,
  VerticalAlign,
  WrapStrategy,
} from "@univerjs/presets";

export interface Look {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  color?: string;
  size?: number;
  font?: string;
  fill?: string;
  numberFormat?: string;
  align?: string;
  vertical?: string;
  wrap?: boolean;
}

export const ALIGN_TO_UNIVER = {
  left: HorizontalAlign.LEFT,
  center: HorizontalAlign.CENTER,
  right: HorizontalAlign.RIGHT,
};
export const VERTICAL_TO_UNIVER = {
  top: VerticalAlign.TOP,
  center: VerticalAlign.MIDDLE,
  bottom: VerticalAlign.BOTTOM,
};

export function alignment<T extends string>(
  choices: Record<T, number>,
  value: Nullable<number>,
): T | null {
  return (Object.keys(choices) as T[]).find((key) => choices[key] === value) ?? null;
}

function hash(color: string): string {
  return `#${color}`;
}

function bare(color: string): string {
  return color.replace(/^#/, "").toUpperCase();
}

export function toUniver(look: Look): IStyleData {
  const style: IStyleData = {};
  if (look.bold) style.bl = BooleanNumber.TRUE;
  if (look.italic) style.it = BooleanNumber.TRUE;
  if (look.underline) style.ul = { s: BooleanNumber.TRUE };
  if (look.strike) style.st = { s: BooleanNumber.TRUE };
  if (look.color) style.cl = { rgb: hash(look.color) };
  if (look.size) style.fs = look.size;
  if (look.font) style.ff = look.font;
  if (look.fill) style.bg = { rgb: hash(look.fill) };
  if (look.numberFormat) style.n = { pattern: look.numberFormat };
  if (look.align && Object.hasOwn(ALIGN_TO_UNIVER, look.align))
    style.ht = ALIGN_TO_UNIVER[look.align as keyof typeof ALIGN_TO_UNIVER];
  if (look.vertical && Object.hasOwn(VERTICAL_TO_UNIVER, look.vertical))
    style.vt = VERTICAL_TO_UNIVER[look.vertical as keyof typeof VERTICAL_TO_UNIVER];
  if (look.wrap) style.tb = WrapStrategy.WRAP;
  return style;
}

export function fromUniver(style: IStyleData): Look {
  const look: Look = {};
  if (style.bl) look.bold = true;
  if (style.it) look.italic = true;
  if (style.ul?.s) look.underline = true;
  if (style.st?.s) look.strike = true;
  if (style.cl?.rgb) look.color = bare(style.cl.rgb);
  if (style.fs) look.size = style.fs;
  if (style.ff) look.font = style.ff;
  if (style.bg?.rgb) look.fill = bare(style.bg.rgb);
  if (style.n?.pattern) look.numberFormat = style.n.pattern;
  const align = alignment(ALIGN_TO_UNIVER, style.ht);
  const vertical = alignment(VERTICAL_TO_UNIVER, style.vt);
  if (align) look.align = align;
  if (vertical) look.vertical = vertical;
  if (style.tb === WrapStrategy.WRAP) look.wrap = true;
  return look;
}
