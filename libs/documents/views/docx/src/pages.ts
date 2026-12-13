import type { Node as ProseNode } from "@tiptap/pm/model";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet, type EditorView } from "@tiptap/pm/view";

interface PageShape {
  height: number;
  top: number;
  bottom: number;
}

interface BlockRules {
  keepNext(block: ProseNode): boolean;
  startsPage(block: ProseNode): boolean;
}

interface Line {
  top: number;
  bottom: number;
  left: number;
  block: number;
  first: boolean;
  last: boolean;
  keepNext: boolean;
  forced: boolean;
  kind: "block" | "line" | "row";
  position: number;
  // Hit-test wrapped text only when a page actually starts on this line.
  point?: { left: number; top: number };
}

interface PageBreak {
  kind: Line["kind"];
  position: number;
  end: number;
  height: number;
  left: number;
}

interface Hole {
  top: number;
  height: number;
}

const pagesKey = new PluginKey<DecorationSet>("pages");
export const PAGE_GAP = 16;
const SETTLE_MS = 60;
const SAME_PIXELS = 0.5;

function rowsOf(table: HTMLTableElement): HTMLTableRowElement[] {
  return [...table.rows].filter((row) => !row.classList.contains("page-break"));
}

function outsideHoles(rect: DOMRect, holes: readonly Hole[]): boolean {
  return !holes.some((hole) => rect.top >= hole.top && rect.bottom <= hole.top + hole.height + 1);
}

function textLines(range: Range, holes: readonly Hole[]): DOMRect[] {
  const lines: DOMRect[] = [];
  for (const rect of range.getClientRects()) {
    if (rect.height === 0 || !outsideHoles(rect, holes)) continue;
    const last = lines.at(-1);
    if (last && rect.top < last.bottom - 1) {
      last.height = Math.max(last.bottom, rect.bottom) - last.top;
    } else {
      lines.push(DOMRect.fromRect(rect));
    }
  }
  return lines;
}

class Measure {
  private readonly holes: readonly Hole[];
  private readonly zoom: number;
  private readonly origin: number;
  private next = 0;
  private passed = 0;

  constructor(holes: readonly Hole[], zoom: number, origin: number) {
    this.holes = holes;
    this.zoom = zoom;
    this.origin = origin;
  }

  natural(y: number): number {
    // Adjacent ranges can share a line, including the line on either
    // side of an inline page break. Never charge a later gap twice.
    while (this.next > 0) {
      const previous = this.holes[this.next - 1];
      if (!previous || previous.top < y) break;
      this.passed -= previous.height;
      this.next -= 1;
    }
    for (let hole = this.holes[this.next]; hole && hole.top < y; hole = this.holes[this.next]) {
      this.passed += hole.height;
      this.next += 1;
    }
    return (y - this.passed - this.origin) / this.zoom;
  }
}

function linesOf(
  view: EditorView,
  rules: BlockRules,
  holes: readonly Hole[],
  zoom: number,
): Line[] {
  const root = view.dom.getBoundingClientRect();
  const measure = new Measure(holes, zoom, root.top);
  const lines: Line[] = [];
  let forceNext = false;
  view.state.doc.forEach((block, offset, index) => {
    const element = view.nodeDOM(offset);
    if (!(element instanceof HTMLElement)) return;
    const common = { block: index, keepNext: rules.keepNext(block) };
    const leftOf = (left: number) => (left - root.left) / zoom;
    if (element instanceof HTMLTableElement) {
      const rows = rowsOf(element);
      let at = offset + 1;
      block.forEach((row, _rowOffset, rowIndex) => {
        const rect = rows[rowIndex]?.getBoundingClientRect();
        if (rect) {
          lines.push({
            ...common,
            top: measure.natural(rect.top),
            bottom: measure.natural(rect.bottom),
            left: leftOf(rect.left),
            first: false,
            last: false,
            forced: forceNext,
            kind: "row",
            position: at,
          });
          forceNext = false;
        }
        at += row.nodeSize;
      });
      return;
    }
    const box = element.getBoundingClientRect();
    const left = leftOf(box.left);
    const range = document.createRange();
    range.selectNodeContents(element);
    let at = offset;
    const addLines = (last: boolean, mark?: Element) => {
      const rects = textLines(range, holes);
      if (!rects.length && at === offset && last) rects.push(box);
      const count = Math.max(1, rects.length);
      for (let line = 0; line < count; line++) {
        const first = at === offset && line === 0;
        const rect = rects[line];
        // A leading or consecutive break can have no line box. Measure
        // only up to its own spacer, never through the rest of the paragraph.
        const previous = lines.at(-1);
        const top = rect
          ? measure.natural(rect.top)
          : !first && previous
            ? previous.bottom
            : measure.natural(box.top);
        const gap = !rect ? mark?.nextElementSibling : null;
        const bottom = rect
          ? measure.natural(rect.bottom)
          : gap?.classList.contains("page-break")
            ? measure.natural(gap.getBoundingClientRect().top)
            : top;
        lines.push({
          ...common,
          top,
          bottom,
          left,
          first,
          last: last && line === count - 1,
          forced: forceNext || (first && rules.startsPage(block)),
          kind: first ? "block" : "line",
          position: line === 0 ? at : Math.max(at, offset + 1),
          ...(line && rect ? { point: { left: rect.left + 1, top: rect.top + 1 } } : {}),
        });
        forceNext = false;
      }
    };
    // A DOCX run can end a page in the middle of a visual line. Its next
    // character starts a page even when the text still fits on that line.
    for (const mark of element.querySelectorAll("[data-page-break]")) {
      const after = view.posAtDOM(mark, 0) + 1;
      const last = after === offset + 1 + block.content.size;
      if (!last) range.setEndAfter(mark);
      addLines(last, mark);
      forceNext = true;
      if (last) return;
      at = after;
      range.selectNodeContents(element);
      range.setStartAfter(mark);
    }
    addLines(true);
  });
  return lines;
}

function settle(lines: readonly Line[], at: number, pageTop: number): number {
  let index = at;
  const line = lines[index];
  const before = lines[index - 1];
  const twoBefore = lines[index - 2];
  if (line && before?.first && line.block === before.block) index -= 1;
  else if (line?.last && before && !before.first && line.block === before.block) index -= 1;
  else if (line?.last && twoBefore?.first && line.block === twoBefore.block) index -= 2;
  for (let previous = lines[index - 1]; previous; previous = lines[index - 1]) {
    if (!previous.keepNext || !previous.first || previous.top <= pageTop) break;
    index -= 1;
  }
  return index > 0 && (lines[index]?.top ?? 0) > pageTop ? index : at;
}

function planBreaks(
  view: EditorView,
  lines: readonly Line[],
  page: PageShape,
  zoomedTop: number,
): PageBreak[] {
  const room = page.height - page.top - page.bottom;
  const breaks: PageBreak[] = [];
  let pageTop = zoomedTop;
  for (let index = 0; index < lines.length; index++) {
    const line = lines[index];
    if (!line) continue;
    const full = line.bottom - pageTop > room && line.top > pageTop;
    if (!full && !line.forced) continue;
    const moved = line.forced ? index : settle(lines, index, pageTop);
    const start = lines[moved];
    const end = lines[moved - 1];
    if (!start || !end) continue;
    const blank = room - (end.bottom - pageTop) + page.bottom;
    breaks.push({
      kind: start.kind,
      position: start.point
        ? (view.posAtCoords(start.point)?.pos ?? start.position)
        : start.position,
      end: blank,
      height: blank + PAGE_GAP + page.top - (start.top - end.bottom),
      left: start.left,
    });
    pageTop = start.top;
    index = moved;
  }
  const last = lines.at(-1);
  breaks.push({
    kind: "block",
    position: -1,
    end: 0,
    height: room - ((last?.bottom ?? pageTop) - pageTop) + page.bottom,
    left: 0,
  });
  return breaks;
}

function spaceOf(pageBreak: PageBreak, width: number): HTMLElement {
  const { end, height, left } = pageBreak;
  const space = document.createElement(pageBreak.kind === "block" ? "div" : "span");
  space.className = "page-space";
  space.dataset.end = String(end);
  space.contentEditable = "false";
  space.style.height = `${height}px`;
  space.style.width = `${width}px`;
  space.style.marginLeft = `${-left}px`;
  const gapEnd = end + PAGE_GAP;
  space.style.background =
    `linear-gradient(var(--page-color) ${end}px, var(--surface-behind) ${end}px, ` +
    `var(--surface-behind) ${gapEnd}px, var(--page-color) ${gapEnd}px)`;
  if (pageBreak.kind !== "row") {
    space.classList.add("page-break");
    return space;
  }
  const row = document.createElement("tr");
  row.className = "page-break";
  const cell = row.appendChild(document.createElement("td"));
  cell.colSpan = 99;
  cell.className = "page-break-cell";
  cell.appendChild(space);
  return row;
}

function decorationOf(pageBreak: PageBreak, width: number): Decoration {
  const name = [pageBreak.kind, pageBreak.height, pageBreak.end, pageBreak.left, width].join("-");
  return Decoration.widget(pageBreak.position, () => spaceOf(pageBreak, width), {
    key: name,
    pageBreak,
    width,
    side: -1,
    ignoreSelection: true,
    stopEvent: () => true,
  });
}

export function pageDecorations(
  doc: ProseNode,
  current: DecorationSet,
  planned: readonly PageBreak[],
  width: number,
): DecorationSet {
  // The editor maps or drops widgets on edits. Their original positions can be stale
  // even when the measured page breaks haven't moved.
  const placed = current.find();
  const same =
    placed.length === planned.length &&
    placed
      .sort((a, b) => a.from - b.from)
      .every((widget, index) => {
        const before: PageBreak = widget.spec.pageBreak;
        const next = planned[index];
        return (
          next !== undefined &&
          widget.from === next.position &&
          before.kind === next.kind &&
          Math.abs(widget.spec.width - width) < SAME_PIXELS &&
          Math.abs(before.left - next.left) < SAME_PIXELS &&
          Math.abs(before.end - next.end) < SAME_PIXELS &&
          Math.abs(before.height - next.height) < SAME_PIXELS
        );
      });
  if (same) return current;
  return DecorationSet.create(
    doc,
    planned.map((pageBreak) => decorationOf(pageBreak, width)),
  );
}

export function pages(
  page: PageShape,
  rules: BlockRules,
  paged: () => boolean,
): Plugin<DecorationSet> {
  const layOut = (view: EditorView) => {
    if (view.isDestroyed) return;
    const root = view.dom;
    const current = pagesKey.getState(view.state) ?? DecorationSet.empty;
    if (!paged()) {
      root.style.paddingBottom = "";
      if (current === DecorationSet.empty) return;
      view.dispatch(
        view.state.tr.setMeta(pagesKey, DecorationSet.empty).setMeta("addToHistory", false),
      );
      return;
    }
    const zoom = Number(root.dataset.scale) || 1;
    const holes = [...root.querySelectorAll(".page-break")]
      .map((space) => space.getBoundingClientRect())
      .map(({ top, height }) => ({ top, height }));
    const lines = linesOf(view, rules, holes, zoom);
    const planned = planBreaks(view, lines, page, page.top);
    const tail = planned.pop();
    const width = root.getBoundingClientRect().width / zoom;
    if (tail) root.style.paddingBottom = `${Math.max(0, tail.height)}px`;
    const set = pageDecorations(view.state.doc, current, planned, width);
    if (set === current) return;
    view.dispatch(view.state.tr.setMeta(pagesKey, set).setMeta("addToHistory", false));
  };
  return new Plugin<DecorationSet>({
    key: pagesKey,
    state: {
      init: () => DecorationSet.empty,
      apply(transaction, set) {
        const next = transaction.getMeta(pagesKey) as DecorationSet | undefined;
        return next ?? set.map(transaction.mapping, transaction.doc);
      },
    },
    props: {
      decorations(state) {
        return pagesKey.getState(state);
      },
    },
    view(view) {
      let timer: ReturnType<typeof setTimeout> | undefined;
      const schedule = () => {
        clearTimeout(timer);
        timer = setTimeout(() => requestAnimationFrame(() => layOut(view)), SETTLE_MS);
      };
      const resized = new ResizeObserver(schedule);
      resized.observe(view.dom);
      document.fonts.ready.then(schedule, console.error);
      schedule();
      return {
        update: (_view, previous) => {
          if (previous.doc !== view.state.doc) schedule();
        },
        destroy: () => {
          clearTimeout(timer);
          resized.disconnect();
        },
      };
    },
  });
}
