import {
  File as CodeFile,
  FileDiff,
  i18n,
  parsePatchFiles,
  registerCustomTheme,
  VirtualizedFile,
  Virtualizer,
} from "@pierre/diffs";
import type { Editor } from "@pierre/diffs/edit";
import type { Target, Theme } from "./bridge";
import { el, report } from "./ui";
import { messages, say } from "./words";

const themes = { light: "code-light", dark: "code-dark" };
export function configure(language: string) {
  i18n.set({ locale: language, messages: messages() });
  for (const appearance of ["light", "dark"] as const) {
    const light = appearance === "light";
    const color = light
      ? [
          "#25160e",
          "#faf6ee",
          "#b05320",
          "#2f7d54",
          "#b23a32",
          "#913764",
          "#246683",
          "#66509d",
          "#4e702d",
          "#7c6556",
        ]
      : [
          "#f1e9e3",
          "#15110f",
          "#db8a62",
          "#7dbb99",
          "#e77a75",
          "#dc9dbd",
          "#8ab7ce",
          "#b8ade3",
          "#a8c397",
          "#988578",
        ];
    const [ink, bg, accent, created, deleted, keyword, name, constant, string, comment] = color as [
      string,
      string,
      string,
      string,
      string,
      string,
      string,
      string,
      string,
      string,
    ];
    const syntax = Object.fromEntries(
      Object.entries({
        keyword,
        operator: ink,
        function: name,
        property: ink,
        type: name,
        constructor: name,
        number: constant,
        constant,
        string,
        comment,
        variable: ink,
      }).map(([key, color]) => [key, { color }]),
    );
    const themeName = themes[appearance];
    registerCustomTheme(
      themeName,
      async () => ({
        default: {
          name: themeName,
          appearance,
          style: {
            syntax,
            text: ink,
            background: bg,
            "editor.foreground": ink,
            "editor.background": bg,
            created,
            deleted,
            modified: accent,
            players: [{ cursor: accent, selection: accent + "44" }],
          },
        },
      }),
      "zed",
    );
  }
}

// Standalone read-only rows retain a browser selection when scrolling. For a
// large source keep one selectable text node, without thousands of token spans.
const MAX_LINES = 1600;
const MAX_BYTES = 160 * 1024;
export function small(text: string) {
  return (
    text.length <= MAX_BYTES &&
    text.split("\n", MAX_LINES + 1).every((line, index) => index < MAX_LINES && line.length <= 4096)
  );
}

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

export class Surface {
  private file?: CodeFile;
  private diff?: FileDiff;
  private editor?: Editor<"file">;
  private virtualizer?: Virtualizer;
  private finish?: () => void;
  private generation = 0;
  readonly root = document.getElementById("source")!;
  private marker?: HTMLElement;
  private dark = true;
  private location?: Target;
  private pendingScroll?: ScrollAnchor;
  private shown?: { path: string; text: string };
  private previousText?: string;
  private plainPatch = false;
  private center = false;
  private waitForMount?: () => void;
  split = false;
  wrap = true;
  onToken?: (line: number, column: number, implementation?: boolean) => void;
  onEdit?: (text: string) => void;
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
  topLine() {
    return this.capture().line;
  }
  get editing() {
    return this.editor != null;
  }
  jump(implementation: boolean) {
    const selection = this.editor?.getViewState().selections?.at(-1);
    if (!selection) return;
    const caret = selection.direction === -1 ? selection.start : selection.end;
    this.onToken?.(caret.line + 1, caret.character + 1, implementation);
  }
  get content() {
    return this.editor?.getText();
  }
  constructor() {
    this.root.addEventListener("pointerdown", () => this.clear());
    this.root.addEventListener("contextmenu", (event) => {
      if (!this.file || this.editing || window.getSelection()?.toString()) return;
      const token = event
        .composedPath()
        .find((part) => part instanceof HTMLElement && part.hasAttribute("data-char"));
      if (!(token instanceof HTMLElement) || !/[\p{L}_$]/u.test(token.textContent ?? "")) return;
      const line = Number(token.closest<HTMLElement>("[data-line]")?.dataset.line);
      const column = Number(token.dataset.char) + 1;
      if (!line || !column) return;
      event.preventDefault();
      this.onToken?.(line, column);
    });
    this.root.addEventListener(
      "paste",
      (e) => {
        if (!this.editing || !e.clipboardData) return;
        const addition = e.clipboardData.getData("text/plain");
        if (addition.length + (this.content?.length ?? 0) > 2 * 1024 * 1024) {
          e.stopImmediatePropagation();
          e.preventDefault();
          report("This file is too large to open.");
        }
      },
      true,
    );
    new ResizeObserver(() => this.position()).observe(this.root);
  }
  theme(theme: Theme) {
    const style = document.documentElement;
    this.dark = theme.scheme !== "light";
    style.dataset.scheme = this.dark ? "dark" : "light";
    style.dataset.typeface = theme.typeface ?? "system";
    for (const [name, value] of Object.entries(theme)) {
      if (/^[a-z-]+$/.test(name) && typeof value === "string")
        style.style.setProperty("--" + name, value);
    }
    this.file?.setThemeType(this.dark ? "dark" : "light");
    this.diff?.setThemeType(this.dark ? "dark" : "light");
  }
  reset() {
    this.generation++;
    this.waitForMount?.();
    this.waitForMount = undefined;
    this.pendingScroll = undefined;
    this.shown = undefined;
    this.previousText = undefined;
    this.plainPatch = false;
    this.clear();
    this.finish?.();
    this.finish = undefined;
    this.editor = undefined;
    this.file?.cleanUp();
    this.diff?.cleanUp();
    this.virtualizer?.cleanUp();
    this.virtualizer = undefined;
    this.file = undefined;
    this.diff = undefined;
    this.root.replaceChildren();
    this.root.scrollTop = 0;
  }
  clear() {
    this.center = false;
    this.location = undefined;
    this.marker?.remove();
    this.marker = undefined;
  }
  private options() {
    return {
      preferredHighlighter: "highlights" as const,
      theme: themes,
      themeType: this.dark ? ("dark" as const) : ("light" as const),
      disableFileHeader: true,
      overflow: this.wrap ? ("wrap" as const) : ("scroll" as const),
      disableErrorHandling: true,
      onPostRender: () => this.position(),
    };
  }
  fileView(path: string, text: string, plain = false) {
    const previous = this.shown?.path === path ? this.shown.text : undefined;
    const simple = plain || !small(text);
    const reuse = previous != null && !simple && this.file;
    if (!reuse) this.reset();
    else {
      this.generation++;
      this.pendingScroll = undefined;
      this.clear();
    }
    this.shown = { path, text };
    this.previousText = previous !== text ? previous : undefined;
    if (simple) {
      this.root.append(el("pre", "plain", text));
      return;
    }
    try {
      // The old rows remain visible until Pierre has the new tokens. Clearing
      // the renderer here briefly shows the start of the file during refresh.
      if (reuse) {
        reuse.setOptions({ ...reuse.options, ...this.options() });
        reuse.render({
          file: { name: path, contents: text },
          containerWrapper: this.root,
          forceRender: true,
        });
        return;
      }
      this.file = new CodeFile({
        ...this.options(),
        onTokenClick: (token, event) => {
          if (
            (event.metaKey || event.ctrlKey) &&
            !this.editing &&
            !window.getSelection()?.toString() &&
            /[\p{L}_$]/u.test(token.tokenText)
          )
            this.onToken?.(token.lineNumber, token.lineCharStart + 1, event.altKey);
        },
      });
      this.file.render({ file: { name: path, contents: text }, containerWrapper: this.root });
    } catch {
      this.reset();
      this.root.append(el("pre", "plain", text));
    }
  }
  patchView(patch: string) {
    this.reset();
    if (!patch) {
      this.root.append(el("p", "empty", say("No changes in this file.")));
      return;
    }
    if (small(patch)) {
      try {
        const fileDiff = parsePatchFiles(patch).flatMap((p) => p.files);
        if (fileDiff.length === 1 && fileDiff[0]?.hunks.length) {
          this.diff = new FileDiff({
            ...this.options(),
            diffStyle: this.split ? "split" : "unified",
            hunkSeparators: "line-info",
          });
          this.diff.render({ fileDiff: fileDiff[0], containerWrapper: this.root });
          return;
        }
      } catch {
        this.reset();
      }
    }
    this.plainPatch = true;
    this.root.append(el("pre", "plain", patch));
  }
  async edit(path: string, text: string) {
    // The edit chunk can still be loading when the first key arrives. Buffer
    // typing in this view only, and hand it off to the attached document.
    const input = el("textarea", "opening");
    input.setAttribute("aria-label", say("Loading…"));
    input.maxLength = 1024 * 1024;
    this.root.before(input);
    input.focus({ preventScroll: true });
    try {
      await this.attach(path, text, input);
    } finally {
      input.remove();
    }
  }
  private async attach(path: string, text: string, input: HTMLTextAreaElement) {
    const generation = this.generation;
    const { Editor } = await import("@pierre/diffs/edit");
    if (generation !== this.generation) return;
    const place = this.capture();
    const firstLine = place.line ?? 1;
    this.reset();
    const current = this.generation;
    const options = { ...this.options(), useTokenTransformer: true };
    if (small(text)) this.file = new CodeFile(options);
    else {
      this.virtualizer = new Virtualizer();
      this.virtualizer.setup(this.root);
      this.file = new VirtualizedFile(options, this.virtualizer);
    }
    this.file.render({ file: { name: path, contents: text }, containerWrapper: this.root });
    try {
      await this.file.prepareForEditing();
      if (this.generation !== current) return;
      // Large files may still have an empty virtual viewport when edit()
      // returns. Compare the first attached buffer, never a placeholder.
      const attached = new Promise<void>((ready, reject) => {
        const timer = window.setTimeout(() => reject(Error("busy")), 8000);
        this.waitForMount = () => {
          clearTimeout(timer);
          ready();
        };
      });
      const editor = new Editor("file", {
        onAttach: this.waitForMount,
        historyMaxEntries: 60,
        onChange: () => {
          if (this.editor === editor) this.onEdit?.(editor.getText());
        },
      });
      this.finish = editor.edit(this.file);
      await attached;
      if (current !== this.generation) return;
      this.waitForMount = undefined;
      if (editor.getText() !== text) throw Error("unsupported");
      if (this.file instanceof VirtualizedFile && firstLine > 1) {
        const file = this.file;
        await new Promise<void>((resolve) =>
          file.scrollToLine(firstLine, "start", () => resolve()),
        );
        if (this.generation !== current) return;
      }
      this.restore(place);
      this.editor = editor;
      if (input.value) {
        const anchor = { line: firstLine - 1, character: 0 };
        editor.applyEdits([{ range: { start: anchor, end: anchor }, newText: input.value }]);
        const lines = input.value.split("\n");
        editor.focus({ lineNumber: firstLine + lines.length - 1, character: lines.at(-1)!.length });
      } else if (document.activeElement === input || document.activeElement === document.body) {
        editor.focus({ preventScroll: true, lineNumber: firstLine });
      }
    } catch (error) {
      this.waitForMount?.();
      if (current === this.generation) this.fileView(path, text, true);
      throw error;
    }
  }
  compare(name: string, saved: string, draft: string) {
    this.reset();
    if (!small(saved) || !small(draft)) {
      this.root.append(el("pre", "plain", saved), el("hr"), el("pre", "plain", draft));
      return;
    }
    this.diff = new FileDiff({ ...this.options(), diffStyle: "unified" });
    this.diff.render({
      oldFile: { name, contents: saved },
      newFile: { name, contents: draft },
      containerWrapper: this.root,
    });
  }
  private get shadow() {
    return this.root.querySelector("diffs-container")?.shadowRoot;
  }
  restore(saved: number | ScrollAnchor) {
    const anchor = typeof saved === "number" ? { top: saved } : { ...saved };
    if (anchor.line && this.shown && this.previousText != null)
      anchor.line = moved(this.previousText, this.shown.text, anchor.line);
    this.previousText = undefined;
    this.pendingScroll = anchor;
    this.position();
  }
  private position() {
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
    marker.title = target.agent || say("An agent pointed here.");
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
    node.animate([{ backgroundColor: "#e29b5666" }, { backgroundColor: "transparent" }], 900);
  }
}
