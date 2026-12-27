import type { Target } from "../bridge";
import { el, report } from "../ui";
import { say } from "../words";

// A plain diff retains Git's hunk headers. Walk one side to convert source
// numbers to display rows (or a visible row back into a file location).
function patchRows(
  lines: string[],
  old: boolean,
  at: { row: number } | { from: number; to: number },
) {
  let number = 0,
    first = -1;
  for (const [row, line] of lines.entries()) {
    if (line.startsWith("@@ ")) {
      const header = /^@@ -(\d+)(?:,\d+)? \+(\d+)/.exec(line);
      number = Number(header?.[old ? 1 : 2] ?? 0);
      first = -1;
    } else if (number && (line[0] === " " || line[0] === (old ? "-" : "+"))) {
      if ("row" in at) {
        if (row === at.row) return { first: row, last: row, number };
      } else {
        if (number === at.from) first = row;
        if (number === at.to && first >= 0) return { first, last: row, number };
      }
      number++;
    }
    if ("row" in at && row === at.row) return;
  }
}

// A sentence may span several syntax tokens. Measure its text ranges without
// touching the person's selection or copying the phrase to another viewer.
function phrase(node: Node, start: number, end: number) {
  const walk = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  const boxes: DOMRect[] = [];
  let offset = 0;
  for (let part = walk.nextNode(); part; part = walk.nextNode()) {
    const next = offset + (part.textContent?.length ?? 0);
    if (start < next && end > offset) {
      range.setStart(part, Math.max(0, start - offset));
      range.setEnd(part, Math.min(end, next) - offset);
      for (const rect of range.getClientRects()) if (rect.width) boxes.push(rect);
    }
    if (end <= next) return boxes;
    offset = next;
  }
  return [];
}

// Keep a real row in view across wrap, split and edit changes. Only numbers
// travel in navigation history, never snapshots of the files.
export interface ScrollAnchor {
  top: number;
  line?: number;
  old?: boolean;
  offset?: number;
  left?: number;
}

function countLines(text: string, end: number) {
  let total = 0;
  for (let i = 0; i < end; i++) if (text.charCodeAt(i) === 10) total++;
  return total;
}

// Prefer an unchanged suffix. If both ends changed, use a unique stretch of
// nearby text. Work on the strings directly to bound memory on large files.
function moved(before: string, after: string, line: number) {
  let at = 0;
  for (let i = 1; i < line; i++) {
    at = before.indexOf("\n", at) + 1;
    if (!at) return line;
  }
  if (at >= before.length) return line;
  let next = after.length - (before.length - at);
  if (!after.endsWith(before.slice(at))) {
    const sample = before.slice(at, at + 128);
    next = after.indexOf(sample);
    if (next < 0 || after.indexOf(sample, next + 1) >= 0) return line;
  }
  return countLines(after, next) + 1;
}

function oldSide(node: HTMLElement) {
  return node.dataset.lineType === "change-deletion" || !!node.closest("[data-deletions]");
}

// In a unified context row data-line is the new number and data-alt-line
// the old one. Split columns each have their own data-line.
function sourceLine(node: HTMLElement, old: boolean) {
  if (oldSide(node) === old) return Number(node.dataset.line);
  if (node.dataset.altLine && node.closest("[data-unified]")) return Number(node.dataset.altLine);
  return 0;
}

function plainMetrics(pre: HTMLElement) {
  const box = pre.getBoundingClientRect();
  const css = getComputedStyle(pre);
  const padding = parseFloat(css.paddingTop);
  const text = pre.textContent ?? "";
  const lines = countLines(text, text.length) + Number(!text.endsWith("\n"));
  // Browsers round fractional line heights internally. Measure the actual
  // block so a distant line doesn't drift by pixels on every round trip.
  const height = (box.height - padding - parseFloat(css.paddingBottom)) / Math.max(1, lines);
  return { start: box.top + padding, height: height || parseFloat(css.lineHeight) };
}

// DOM position, selection-independent pointers and search use one mapping
// between displayed rows and source coordinates across both renderers.
export class Viewport {
  readonly root = document.getElementById("source")!;
  private marker?: HTMLElement;
  private location?: Target;
  private pendingScroll?: ScrollAnchor;
  protected shown?: { path: string; text: string };
  protected previousText?: string;
  protected plainPatch = false;
  protected diff?: import("@pierre/diffs").FileDiff;
  protected center = false;
  constructor() {
    this.root.addEventListener("pointerdown", () => this.clear());
    new ResizeObserver(() => this.position()).observe(this.root);
  }
  clear() {
    this.pendingScroll = undefined;
    this.center = false;
    this.location = undefined;
    this.marker?.remove();
    this.marker = undefined;
  }
  get pointing() {
    return !!this.marker;
  }
  // The line that a waiting scroll or pointer still has to find on the screen.
  protected get wanted() {
    return this.pendingScroll?.line ?? (this.center ? this.location?.from : undefined);
  }
  // Whatever was looked for has been looked for once.
  protected settle() {
    this.pendingScroll = undefined;
    this.center = false;
  }
  protected plainToken(event: MouseEvent) {
    const text = this.shown?.text;
    const pre = this.root.querySelector("pre.plain");
    if (!text || !pre) return;
    const hit = document.caretPositionFromPoint(event.clientX, event.clientY);
    if (!hit || hit.offsetNode !== pre.firstChild) return;
    let at = hit.offset;
    const word = /[\p{L}\p{N}_$]/u;
    if (!word.test(text[at] ?? "")) at--;
    if (at < 0 || !word.test(text[at] ?? "")) return;
    return { line: countLines(text, at) + 1, column: at - text.lastIndexOf("\n", at) };
  }
  lineBounds(line: number) {
    const pre = this.root.querySelector<HTMLElement>("pre.plain");
    if (pre) {
      const { start, height } = plainMetrics(pre);
      const top = start + (line - 1) * height;
      return { top, bottom: top + height };
    }
    return this.shadow
      ?.querySelector(`[data-content] [data-line="${line}"]`)
      ?.getBoundingClientRect();
  }
  capture(): ScrollAnchor {
    if (this.pendingScroll) return this.pendingScroll;
    const top = this.root.getBoundingClientRect().top;
    const result: ScrollAnchor = { top: this.root.scrollTop, left: this.root.scrollLeft };
    const plain = [...this.root.querySelectorAll("pre.plain")];
    const pre = plain.find((p) => p.getBoundingClientRect().bottom > top);
    if (pre instanceof HTMLElement) {
      const { start, height } = plainMetrics(pre);
      const row = Math.max(0, Math.floor((top - start) / height));
      result.offset = start + row * height - top;
      if (this.plainPatch) {
        const lines = (pre.textContent ?? "").split("\n", row + 1);
        result.old = lines[row]?.startsWith("-");
        result.line = patchRows(lines, !!result.old, { row })?.number;
      } else {
        result.line = row + 1;
        result.old = plain.length > 1 && pre === plain[0];
      }
      return result;
    }
    // A long split hunk may show blank space on one side. Prefer the
    // earliest visible row across both columns, with the new side winning ties.
    for (const column of this.shadow?.querySelectorAll("[data-content]") ?? []) {
      const rows = column.querySelectorAll<HTMLElement>("[data-line]");
      let first = 0,
        end = rows.length;
      while (first < end) {
        const mid = (first + end) >>> 1;
        if (rows[mid]!.getBoundingClientRect().bottom <= top) first = mid + 1;
        else end = mid;
      }
      const node = rows[first];
      if (!node) continue;
      const offset = node.getBoundingClientRect().top - top;
      if (
        result.offset == null ||
        offset < result.offset ||
        (offset === result.offset && !oldSide(node))
      ) {
        result.line = Number(node.dataset.line);
        result.old = oldSide(node);
        result.offset = offset;
      }
    }
    return result;
  }
  private get shadow() {
    return this.root.querySelector("diffs-container")?.shadowRoot;
  }
  restore(saved: ScrollAnchor) {
    const anchor = { ...saved };
    if (anchor.line && this.shown && this.previousText != null)
      anchor.line = moved(this.previousText, this.shown.text, anchor.line);
    this.previousText = undefined;
    this.pendingScroll = anchor;
    this.position();
  }
  protected position() {
    const saved = this.pendingScroll;
    if (saved && this.root.clientHeight) {
      const pres = this.root.querySelectorAll<HTMLElement>("pre.plain");
      const pre = pres[saved.old ? 0 : pres.length - 1];
      const shadow = this.shadow;
      if (pre || shadow?.querySelector("[data-content] [data-line]")) {
        this.pendingScroll = undefined;
        let y: number | undefined;
        if (saved.line && pre) {
          const { start, height } = plainMetrics(pre);
          const row = this.plainPatch
            ? patchRows((pre.textContent ?? "").split("\n"), !!saved.old, {
                from: saved.line,
                to: saved.line,
              })?.first
            : saved.line - 1;
          if (row != null) y = start + row * height;
        } else if (saved.line && shadow) {
          const nodes = shadow.querySelectorAll<HTMLElement>(
            `[data-content] [data-line="${saved.line}"], [data-content] [data-alt-line="${saved.line}"]`,
          );
          for (const node of nodes) {
            if (sourceLine(node, !!saved.old) !== saved.line && this.diff) continue;
            y = node.getBoundingClientRect().top;
            break;
          }
        }
        this.root.scrollTop =
          y == null
            ? saved.top
            : this.root.scrollTop + y - this.root.getBoundingClientRect().top - (saved.offset ?? 0);
        this.root.scrollLeft = saved.left ?? 0;
      }
    }
    this.point();
  }
  show(target: Target) {
    this.pendingScroll = undefined;
    this.location = target;
    this.center = true;
    requestAnimationFrame(() => this.position());
  }
  private point() {
    const target = this.location;
    if (!target?.from) return;
    const host = this.root.getBoundingClientRect();
    const matches: DOMRect[] = [];
    let words: DOMRect[] = [];
    const { startColumn, endColumn } = target;
    const side = target.side === "old";
    const pre = this.root.querySelector("pre");
    if (pre) {
      const body = pre.firstChild;
      if (!body) return;
      const range = document.createRange(),
        lines = (body.textContent ?? "").split("\n");
      const end = target.to ?? target.from;
      const rows =
        target.kind === "file"
          ? { first: target.from - 1, last: end - 1 }
          : patchRows(lines, side, { from: target.from, to: end });
      if (!rows || rows.last >= lines.length) {
        if (this.center) report("Open the file to see all lines.");
        this.center = false;
        return;
      }
      const { first, last } = rows;
      const before = lines.slice(0, first).join("\n").length + Number(first > 0);
      range.setStart(body, before);
      range.setEnd(body, before + lines.slice(first, last + 1).join("\n").length);
      matches.push(range.getBoundingClientRect());
      if (startColumn != null && endColumn != null)
        words = phrase(pre, before + startColumn, before + endColumn);
    } else {
      for (const node of this.shadow?.querySelectorAll<HTMLElement>("[data-content] [data-line]") ??
        []) {
        const line = sourceLine(node, side);
        if (line >= target.from && line <= (target.to ?? target.from)) {
          matches.push(node.getBoundingClientRect());
          if (startColumn != null && endColumn != null)
            words = phrase(node, startColumn, endColumn);
        }
      }
    }
    if (!matches.length) {
      if (this.center && this.diff && this.shadow?.querySelector("[data-content] [data-line]")) {
        report("Open the file to see all lines.");
        this.center = false;
      }
      return;
    }
    const bounds = words.length ? words : matches;
    const y = Math.min(...bounds.map((r) => r.top)) - host.top + this.root.scrollTop;
    const height = Math.max(...bounds.map((r) => r.bottom)) - Math.min(...bounds.map((r) => r.top));
    const marker = (this.marker ??= el("div", "pointer"));
    marker.title = target.agent || say(target.at ? "An agent pointed here." : "Code navigation");
    marker.classList.toggle("navigation", !target.at);
    marker.setAttribute("aria-label", marker.title);
    if (target.agent) marker.dataset.agent = target.agent.slice(0, 32);
    marker.style.top = y - 2 + "px";
    marker.style.height = height + 4 + "px";
    marker.replaceChildren(
      ...words.map((rect) => {
        const spot = el("span", "phrase");
        spot.style.left = rect.left - host.left + this.root.scrollLeft - 5 + "px";
        spot.style.top = rect.top - host.top + this.root.scrollTop - y + 2 + "px";
        spot.style.width = rect.width + "px";
        spot.style.height = rect.height + "px";
        return spot;
      }),
    );
    if (!marker.parentNode) this.root.append(marker);
    if (this.center && height > 0 && this.root.clientHeight > 0) {
      this.root.scrollTop = y - this.root.clientHeight * 0.35;
      if (words[0] && (words[0].left < host.left || words[0].right > host.right))
        this.root.scrollLeft += words[0].left - host.left - 48;
      this.center = false;
    }
  }
  find(text: string, next: number) {
    const body = this.root.querySelector("pre")?.firstChild;
    if (body && body.nodeType === Node.TEXT_NODE) {
      const value = body.textContent ?? "";
      const escaped = text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const search = new RegExp(escaped, "giu");
      const matches: number[] = [];
      for (const match of value.matchAll(search)) {
        matches.push(match.index);
        if (matches.length >= 10000) break;
      }
      if (!matches.length) {
        report("No matches");
        return;
      }
      const start = matches[((next % matches.length) + matches.length) % matches.length]!;
      const range = document.createRange();
      range.setStart(body, start);
      range.setEnd(body, start + text.length);
      window.getSelection()?.removeAllRanges();
      window.getSelection()?.addRange(range);
      this.root.scrollTop +=
        range.getBoundingClientRect().top -
        this.root.getBoundingClientRect().top -
        this.root.clientHeight / 2;
      return;
    }
    const hits = Array.from(
      this.shadow?.querySelectorAll<HTMLElement>("[data-content] [data-line]") ?? [],
    ).filter((n) => n.textContent?.toLocaleLowerCase().includes(text.toLocaleLowerCase()));
    if (!hits.length) {
      report("No matches");
      return;
    }
    const node = hits[((next % hits.length) + hits.length) % hits.length]!;
    node.scrollIntoView({ block: "center" });
    const accent = getComputedStyle(this.root).getPropertyValue("--accent").trim();
    node.animate(
      [
        { backgroundColor: `color-mix(in srgb, ${accent} 40%, transparent)` },
        { backgroundColor: "transparent" },
      ],
      900,
    );
  }
}
