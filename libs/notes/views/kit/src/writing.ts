import type { Ink, Paper, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { dateOf, monthGrid, monthLabel, weekdayLetters } from "./dates";
import { make } from "./dom";
import { firstY, PAGE, redraw, sheet, WIDE } from "./ink";
import { type Line, print } from "./lines";
import { lowest, shifted, strokeBox } from "./shapes";

const EMPTY: Ink = { height: WIDE, strokes: [] };

function crosses(stroke: Stroke, top: number, bottom: number): boolean {
  const box = strokeBox(stroke);
  return !!box && box.top - stroke.width <= bottom && box.bottom + stroke.width >= top;
}

export function reanchor(ink: Ink, before: readonly Line[], after: readonly Line[]): Ink {
  if (!ink.strokes.length || before === after) return ink;
  if (
    before.length === after.length &&
    before.every(
      (line, i) => line === after[i] || (line.kind !== "code" && after[i]?.kind !== "code"),
    )
  )
    return ink;
  const old = print(before).split("\n");
  const next = print(after).split("\n");
  const delta = next.length - old.length;
  if (!delta) return ink;
  let from = 0;
  const shorter = Math.min(old.length, next.length);
  while (from < shorter && old[from] === next[from]) from++;
  let kept = 0;
  while (kept < shorter - from && old[old.length - 1 - kept] === next[next.length - 1 - kept])
    kept++;
  let moved = false;
  const strokes = ink.strokes.map((stroke) => {
    if (stroke.row === undefined || stroke.row < from) return stroke;
    const row =
      stroke.row >= old.length - kept
        ? stroke.row + delta
        : Math.min(stroke.row, Math.max(from, next.length - kept - 1), next.length - 1);
    if (row === stroke.row) return stroke;
    moved = true;
    return { ...stroke, row };
  });
  return moved ? { ...ink, strokes } : ink;
}

function calendar(day: string): HTMLElement {
  const date = dateOf(day);
  const [year, month] = [date.getFullYear(), date.getMonth()];
  const grid = make("div", "month-paper");
  grid.append(make("b", "", monthLabel(year, month)));
  for (const weekday of weekdayLetters()) grid.append(make("span", "", weekday));
  for (const cell of monthGrid(year, month)) {
    grid.append(make("i", "", cell.inMonth ? String(cell.num) : ""));
  }
  return grid;
}

export function lineRows(lines: readonly Line[]): number[] {
  if (!lines.some((line) => line.kind === "code")) return [];
  let row = 0;
  return lines.map((line) => {
    const start = row;
    row += line.kind === "code" ? line.text.split("\n").length + 2 : 1;
    return start;
  });
}

function lastAtOrBefore<T>(items: readonly T[], reached: (item: T) => boolean): number {
  let low = 0;
  let high = items.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (reached(items[mid]!)) low = mid + 1;
    else high = mid;
  }
  return low - 1;
}

export function rowElement<T>(
  rows: readonly number[],
  elements: readonly T[],
  row: number,
): T | undefined {
  const index = rows.length ? lastAtOrBefore(rows, (start) => start <= row) : row;
  return elements[index] ?? elements.at(-1);
}

export class Writing {
  readonly background = make("div", "stationery");
  readonly layer = make("div", "page-ink");
  private readonly svg = sheet(EMPTY);
  private readonly text: HTMLElement;
  private readonly rest: HTMLElement;
  private elements: readonly HTMLElement[] = [];
  private rows: number[] = [];
  private stored = EMPTY;
  private visible = EMPTY;
  private scroll: HTMLElement | undefined;
  private band: { top: number; bottom: number; strokes: Stroke[] } | undefined;
  pinned: ReadonlySet<number> | undefined;
  private bottom = 0;
  private day = "";

  constructor(text: HTMLElement, rest: HTMLElement) {
    this.text = text;
    this.rest = rest;
    this.background.setAttribute("aria-hidden", "true");
    this.layer.dataset.ink = PAGE;
    this.layer.tabIndex = -1;
    this.layer.setAttribute("role", "group");
    this.layer.setAttribute("aria-label", say("Ink"));
    this.layer.append(this.svg);
    new ResizeObserver(() => this.layout()).observe(text);
  }

  get ink(): Ink {
    return this.visible;
  }

  watch(scroll: HTMLElement): void {
    this.scroll = scroll;
    const update = () => this.viewport();
    scroll.addEventListener("scroll", update, { passive: true });
    new ResizeObserver(update).observe(scroll);
  }

  template(paper: Paper | undefined, day: string): void {
    const column = this.text.parentElement;
    if (!column || (paper === column.dataset.template && this.day === day)) return;
    this.day = day;
    if (paper) column.dataset.template = paper;
    else delete column.dataset.template;
    this.background.dataset.template = paper ?? "blank";
    this.background.replaceChildren();
    if (paper === "calendar") this.background.append(calendar(day));
  }

  show(ink: Ink | undefined, lines: readonly Line[], elements: readonly HTMLElement[]): void {
    this.stored = ink ?? EMPTY;
    this.elements = elements;
    this.rows = lineRows(lines);
    this.layout();
  }

  private layout(): void {
    if (!this.stored.strokes.length && !this.visible.strokes.length) {
      this.visible = this.stored;
      return;
    }
    const box = this.layer.getBoundingClientRect();
    if (!box.width) return;
    const unit = WIDE / box.width;
    const offsets = new Map<number, number>();
    const strokes = this.stored.strokes.map((stroke, at) => {
      const row = stroke.row;
      if (row === undefined) return stroke;
      let top = offsets.get(row);
      if (top === undefined) {
        const line = rowElement(this.rows, this.elements, row);
        top = line ? Math.round((line.getBoundingClientRect().top - box.top) * unit) : 0;
        offsets.set(row, top);
      }
      if (!top) return stroke;
      const known = this.visible.strokes[at];
      if (known?.id === stroke.id && firstY(known) === firstY(stroke) + top) return known;
      return shifted(stroke, 0, top, stroke.id);
    });
    this.paint({ ...this.stored, strokes });
  }

  private anchor(stroke: Stroke): Stroke {
    const box = this.layer.getBoundingClientRect();
    if (!box.width) return stroke;
    const scale = WIDE / box.width;
    const y = firstY(stroke);
    const index = lastAtOrBefore(
      this.elements,
      (element) => (element.getBoundingClientRect().top - box.top) * scale <= y,
    );
    const line = this.elements[index];
    const row = this.rows[index] ?? index;
    const { row: _old, ...mark } = stroke;
    if (!line) return mark;
    const top = Math.round((line.getBoundingClientRect().top - box.top) * scale);
    return { ...shifted(mark, 0, -top, stroke.id), row };
  }

  save(drawn: Ink): Ink {
    const originals = new Map(this.stored.strokes.map((stroke) => [stroke.id, stroke]));
    const strokes = drawn.strokes.map((stroke) => originals.get(stroke.id) ?? this.anchor(stroke));
    return { ...drawn, height: WIDE, strokes };
  }

  commit(drawn: Ink): Ink {
    const added = drawn.strokes.at(-1);
    const append = added && drawn.strokes.length === this.visible.strokes.length + 1;
    this.stored = append
      ? { ...drawn, height: WIDE, strokes: [...this.stored.strokes, this.anchor(added)] }
      : this.save(drawn);
    this.paint({ ...drawn, height: WIDE }, append ? added : undefined);
    return this.stored;
  }

  private paint(ink: Ink, added?: Stroke): void {
    this.bottom = added
      ? Math.max(this.bottom, strokeBox(added)?.bottom ?? 0)
      : lowest(ink.strokes);
    const reach = (this.bottom * this.layer.clientWidth) / WIDE;
    const extra = Math.max(0, Math.ceil(reach - this.text.offsetHeight));
    this.visible = ink;
    if (added && this.band) {
      const band = this.band;
      if (crosses(added, band.top, band.bottom)) {
        band.strokes = [...band.strokes, added];
        redraw(this.svg, { ...ink, strokes: band.strokes });
      }
    } else {
      this.band = undefined;
      this.viewport();
    }
    this.text.toggleAttribute("data-written", ink.strokes.length > 0);
    this.rest.style.minBlockSize = extra ? `calc(8rem + ${extra}px)` : "";
  }

  private viewport(): void {
    if (!this.visible.strokes.length) {
      redraw(this.svg, this.visible);
      return;
    }
    const view = this.scroll?.getBoundingClientRect();
    const page = this.layer.getBoundingClientRect();
    if (!view?.height || !page.width) return;
    const scale = WIDE / page.width;
    const start = (view.top - page.top) * scale;
    const end = (view.bottom - page.top) * scale;
    const margin = (end - start) / 2;
    if (
      this.band &&
      start - margin / 2 >= this.band.top &&
      end + margin / 2 <= this.band.bottom &&
      this.band.bottom - this.band.top <= 6 * margin
    )
      return;
    const top = start - margin;
    const bottom = end + margin;
    const strokes = this.visible.strokes.filter(
      (stroke) => this.pinned?.has(stroke.id) || crosses(stroke, top, bottom),
    );
    this.band = { top, bottom, strokes };
    redraw(this.svg, { ...this.visible, strokes });
  }
}
