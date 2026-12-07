export type LineKind =
  | "text"
  | "h1"
  | "h2"
  | "h3"
  | "ul"
  | "ol"
  | "open"
  | "done"
  | "quote"
  | "hr"
  | "code"
  | "table"
  | "ink"
  | "file";

export interface Line {
  readonly kind: LineKind;
  readonly text: string;
  readonly indent?: number;
  readonly ordinal?: number;
  readonly lang?: string;
}

export interface Place {
  readonly line: number;
  readonly at: number;
}

export interface Change {
  readonly lines: readonly Line[];
  readonly caret: Place;
}

const OPEN = "[ ] ";
const DONE = "[x] ";
const DRAWING = /^!\[\]\(ink:([A-Za-z0-9-]+)\)$/;
const ATTACHMENT = /^!\[\]\(file:([A-Za-z0-9-]+)\)$/;
const TYPED_TASK = /^(?:[-*] )?\[( |x|X)?\] /;
const TYPED_OL = /^(\d+)\. /;
const TABLE_ROW = /^\s*\|.+\|\s*$/;
const HR_LINE = /^(?:---+|\*\*\*+|___+)$/;
const FENCE_LINE = /^```(.*)$/;
const MAX_INDENT = 4;

const BLANK: Line = { kind: "text", text: "" };

function leadIndent(raw: string): { indent: number; rest: string } {
  let spaces = 0;
  let i = 0;
  while (i < raw.length && (raw[i] === " " || raw[i] === "\t")) {
    spaces += raw[i] === "\t" ? 2 : 1;
    i += 1;
  }
  const indent = Math.min(MAX_INDENT, Math.floor(spaces / 2));
  return { indent, rest: raw.slice(i) };
}

function withIndent(line: Line, indent: number): Line {
  return indent > 0 ? { ...line, indent } : { kind: line.kind, text: line.text };
}

function parseSingleLine(raw: string, tasks: boolean): Line {
  const drawing = DRAWING.exec(raw);
  if (drawing?.[1]) return { kind: "ink", text: drawing[1] };
  const file = ATTACHMENT.exec(raw);
  if (file?.[1]) return { kind: "file", text: file[1] };

  if (tasks) {
    const { indent, rest } = leadIndent(raw);
    if (rest.startsWith(OPEN))
      return withIndent({ kind: "open", text: rest.slice(OPEN.length) }, indent);
    if (rest.startsWith(DONE))
      return withIndent({ kind: "done", text: rest.slice(DONE.length) }, indent);
    if (rest.startsWith("- [ ] ") || rest.startsWith("* [ ] "))
      return withIndent({ kind: "open", text: rest.slice(6) }, indent);
    if (
      rest.startsWith("- [x] ") ||
      rest.startsWith("- [X] ") ||
      rest.startsWith("* [x] ") ||
      rest.startsWith("* [X] ")
    )
      return withIndent({ kind: "done", text: rest.slice(6) }, indent);
    if (rest.startsWith("- ") || rest.startsWith("* ")) {
      return withIndent({ kind: "ul", text: rest.slice(2) }, indent);
    }
    const ol = TYPED_OL.exec(rest);
    if (ol?.[1]) {
      const ordinal = Math.max(1, Number.parseInt(ol[1], 10));
      const base: Line = { kind: "ol", text: rest.slice(ol[0].length), ordinal };
      return indent > 0 ? { ...base, indent } : base;
    }
  }

  if (raw.startsWith("### ")) return { kind: "h3", text: raw.slice(4) };
  if (raw.startsWith("## ")) return { kind: "h2", text: raw.slice(3) };
  if (raw.startsWith("# ")) return { kind: "h1", text: raw.slice(2) };
  if (raw.startsWith("> ")) return { kind: "quote", text: raw.slice(2) };
  if (HR_LINE.test(raw.trim())) return { kind: "hr", text: "" };
  if (TABLE_ROW.test(raw)) return { kind: "table", text: raw.trim() };

  return { kind: "text", text: raw };
}

export function printSingleLine(line: Line): string {
  const pad = line.indent ? "  ".repeat(line.indent) : "";
  switch (line.kind) {
    case "open":
      return pad + OPEN + line.text;
    case "done":
      return pad + DONE + line.text;
    case "ul":
      return `${pad}- ${line.text}`;
    case "ol":
      return `${pad}${line.ordinal ?? 1}. ${line.text}`;
    case "h1":
      return `# ${line.text}`;
    case "h2":
      return `## ${line.text}`;
    case "h3":
      return `### ${line.text}`;
    case "quote":
      return `> ${line.text}`;
    case "hr":
      return "---";
    case "table":
      return line.text;
    case "ink":
      return `![](ink:${line.text})`;
    case "file":
      return `![](file:${line.text})`;
    case "code":
      return `\`\`\`${line.lang ?? ""}\n${line.text}\n\`\`\``;
    default:
      return line.text;
  }
}

export function parse(text: string, tasks = true): Line[] {
  const rawLines = text.split("\n");
  const out: Line[] = [];
  let i = 0;
  while (i < rawLines.length) {
    const raw = rawLines[i] ?? "";
    const fence = FENCE_LINE.exec(raw);
    if (fence) {
      const lang = (fence[1] ?? "").trim();
      const body: string[] = [];
      let j = i + 1;
      let closed = false;
      while (j < rawLines.length) {
        const candidate = rawLines[j] ?? "";
        if (candidate.trim() === "```") {
          closed = true;
          break;
        }
        body.push(candidate);
        j += 1;
      }
      if (closed) {
        out.push(
          lang
            ? { kind: "code", text: body.join("\n"), lang }
            : { kind: "code", text: body.join("\n") },
        );
        i = j + 1;
        continue;
      }
    }
    out.push(parseSingleLine(raw, tasks));
    i += 1;
  }
  return out.length ? out : [BLANK];
}

export function print(lines: readonly Line[]): string {
  return lines.map(printSingleLine).join("\n");
}

export function isNonEditableBlock(line: Line | undefined): boolean {
  return line?.kind === "ink" || line?.kind === "file" || line?.kind === "hr";
}

export function isListKind(kind: LineKind): boolean {
  return kind === "open" || kind === "done" || kind === "ul" || kind === "ol";
}

export function typed(line: Line, tasks = true): Line {
  if (line.kind !== "text") return line;
  if (tasks) {
    const task = TYPED_TASK.exec(line.text);
    if (task) {
      const done = task[1] === "x" || task[1] === "X";
      return { kind: done ? "done" : "open", text: line.text.slice(task[0].length) };
    }
    if (line.text.startsWith("- ") || line.text.startsWith("* ")) {
      return { kind: "ul", text: line.text.slice(2) };
    }
    const ol = TYPED_OL.exec(line.text);
    if (ol?.[1]) {
      return {
        kind: "ol",
        text: line.text.slice(ol[0].length),
        ordinal: Math.max(1, Number.parseInt(ol[1], 10)),
      };
    }
  }
  if (line.text.startsWith("### ")) return { kind: "h3", text: line.text.slice(4) };
  if (line.text.startsWith("## ")) return { kind: "h2", text: line.text.slice(3) };
  if (line.text.startsWith("# ")) return { kind: "h1", text: line.text.slice(2) };
  if (line.text.startsWith("> ")) return { kind: "quote", text: line.text.slice(2) };
  if (line.text === "---") return { kind: "hr", text: "" };
  if (line.text.startsWith("```") && line.text.endsWith(" ") && line.text.length >= 4) {
    const lang = line.text.slice(3).trim();
    return lang ? { kind: "code", text: "", lang } : { kind: "code", text: "" };
  }
  return line;
}

function isTask(line: Line): boolean {
  return line.kind === "open" || line.kind === "done";
}

function at(lines: readonly Line[], index: number): Line {
  return lines[index] ?? BLANK;
}

function replaced(lines: readonly Line[], from: number, count: number, ...put: Line[]): Line[] {
  return [...lines.slice(0, from), ...put, ...lines.slice(from + count)];
}

export function split(lines: readonly Line[], caret: Place): Change {
  const line = at(lines, caret.line);
  if (isNonEditableBlock(line) || line.kind === "table" || line.kind === "code") {
    return {
      lines: replaced(lines, caret.line + 1, 0, BLANK),
      caret: { line: caret.line + 1, at: 0 },
    };
  }
  if ((isListKind(line.kind) || line.kind === "quote") && line.text === "") {
    if (line.indent && line.indent > 0) {
      const next: Line = { ...line, indent: line.indent - 1 };
      return {
        lines: replaced(lines, caret.line, 1, next),
        caret: { line: caret.line, at: 0 },
      };
    }
    return { lines: replaced(lines, caret.line, 1, BLANK), caret: { line: caret.line, at: 0 } };
  }
  if (caret.at === 0 && line.text !== "") {
    const above: Line = isTask(line)
      ? withIndent({ kind: "open", text: "" }, line.indent ?? 0)
      : line.kind === "ul"
        ? withIndent({ kind: "ul", text: "" }, line.indent ?? 0)
        : line.kind === "ol"
          ? {
              kind: "ol",
              text: "",
              ordinal: line.ordinal ?? 1,
              ...(line.indent ? { indent: line.indent } : {}),
            }
          : BLANK;
    return {
      lines: replaced(lines, caret.line, 0, above),
      caret: { line: caret.line + 1, at: 0 },
    };
  }
  const head: Line = { ...line, text: line.text.slice(0, caret.at) };
  const tailText = line.text.slice(caret.at);
  let tail: Line;
  if (isTask(line)) {
    tail = withIndent({ kind: "open", text: tailText }, line.indent ?? 0);
  } else if (line.kind === "ul") {
    tail = withIndent({ kind: "ul", text: tailText }, line.indent ?? 0);
  } else if (line.kind === "ol") {
    tail = {
      kind: "ol",
      text: tailText,
      ordinal: (line.ordinal ?? 1) + 1,
      ...(line.indent ? { indent: line.indent } : {}),
    };
  } else if (line.kind === "quote") {
    tail = tailText ? { kind: "quote", text: tailText } : BLANK;
  } else {
    tail = { kind: "text", text: tailText };
  }
  return {
    lines: replaced(lines, caret.line, 1, head, tail),
    caret: { line: caret.line + 1, at: 0 },
  };
}

export function indentLine(
  lines: readonly Line[],
  index: number,
  delta: 1 | -1,
): Change | undefined {
  const line = at(lines, index);
  if (!isListKind(line.kind)) return undefined;
  const current = line.indent ?? 0;
  const next = Math.max(0, Math.min(MAX_INDENT, current + delta));
  if (next === current) return undefined;
  const updated: Line =
    next > 0
      ? { ...line, indent: next }
      : {
          kind: line.kind,
          text: line.text,
          ...(line.ordinal !== undefined ? { ordinal: line.ordinal } : {}),
        };
  return {
    lines: replaced(lines, index, 1, updated),
    caret: { line: index, at: line.text.length },
  };
}

export function joinBack(lines: readonly Line[], index: number): Change | undefined {
  const line = at(lines, index);
  if (line.indent && line.indent > 0 && isListKind(line.kind)) {
    const next = line.indent - 1;
    const updated: Line =
      next > 0
        ? { ...line, indent: next }
        : {
            kind: line.kind,
            text: line.text,
            ...(line.ordinal !== undefined ? { ordinal: line.ordinal } : {}),
          };
    return { lines: replaced(lines, index, 1, updated), caret: { line: index, at: 0 } };
  }
  if (
    isListKind(line.kind) ||
    line.kind === "h1" ||
    line.kind === "h2" ||
    line.kind === "h3" ||
    line.kind === "quote"
  ) {
    return {
      lines: replaced(lines, index, 1, { kind: "text", text: line.text }),
      caret: { line: index, at: 0 },
    };
  }
  const before = lines[index - 1];
  if (
    !before ||
    isNonEditableBlock(before) ||
    isNonEditableBlock(line) ||
    before.kind === "table" ||
    before.kind === "code" ||
    line.kind === "table" ||
    line.kind === "code"
  ) {
    return undefined;
  }
  const joined: Line = { ...before, text: before.text + line.text };
  return {
    lines: replaced(lines, index - 1, 2, joined),
    caret: { line: index - 1, at: before.text.length },
  };
}

export function joinForward(lines: readonly Line[], index: number): Change | undefined {
  const line = at(lines, index);
  const next = lines[index + 1];
  if (
    !next ||
    isNonEditableBlock(next) ||
    isNonEditableBlock(line) ||
    next.kind === "table" ||
    next.kind === "code" ||
    line.kind === "table" ||
    line.kind === "code"
  ) {
    return undefined;
  }
  return {
    lines: replaced(lines, index, 2, { ...line, text: line.text + next.text }),
    caret: { line: index, at: line.text.length },
  };
}

function ordered(one: Place, other: Place): [Place, Place] {
  const first = one.line < other.line || (one.line === other.line && one.at <= other.at);
  return first ? [one, other] : [other, one];
}

export function ended(lines: readonly Line[], from: Place, to: Place): Place {
  if (to.at !== 0 || to.line <= from.line) return to;
  const before = at(lines, to.line - 1);
  return { line: to.line - 1, at: isNonEditableBlock(before) ? 0 : before.text.length };
}

export function cut(lines: readonly Line[], one: Place, other: Place): Change {
  const [from, to] = ordered(one, other);
  const first = at(lines, from.line);
  const last = at(lines, to.line);
  const head = isNonEditableBlock(first) ? "" : first.text.slice(0, from.at);
  const tail = isNonEditableBlock(last) ? "" : last.text.slice(to.at);
  const reset = isNonEditableBlock(first) || first.kind === "table" || first.kind === "code";
  const merged: Line = reset
    ? { kind: "text", text: head + tail }
    : { ...first, text: head + tail };
  return {
    lines: replaced(lines, from.line, to.line - from.line + 1, merged),
    caret: { line: from.line, at: head.length },
  };
}

export function insert(lines: readonly Line[], caret: Place, text: string, tasks = true): Change {
  const normalized = text.replaceAll("\r\n", "\n").replaceAll("\r", "\n");
  const pieces = normalized.split("\n");
  const line = at(lines, caret.line);
  if (isNonEditableBlock(line) || line.kind === "table" || line.kind === "code") {
    return insert(split(lines, caret).lines, { line: caret.line + 1, at: 0 }, text, tasks);
  }
  const head = line.text.slice(0, caret.at);
  const tail = line.text.slice(caret.at);
  const first = pieces[0] ?? "";
  const whole = (piece: string): Line => {
    const pasted = parseSingleLine(piece, tasks);
    return typed(pasted, tasks);
  };
  const start = (val: string): Line => {
    const begun: Line = { ...line, text: val };
    return head === "" ? typed(begun, tasks) : begun;
  };
  if (pieces.length === 1) {
    const only = start(head + first + tail);
    return {
      lines: replaced(lines, caret.line, 1, only),
      caret: { line: caret.line, at: Math.max(0, only.text.length - tail.length) },
    };
  }
  const parsedMulti = parse(normalized, tasks);
  if (head === "" && tail === "") {
    const put = parsedMulti;
    const end = put.at(-1) ?? BLANK;
    return {
      lines: replaced(lines, caret.line, 1, ...put),
      caret: {
        line: caret.line + put.length - 1,
        at: isNonEditableBlock(end) ? 0 : end.text.length,
      },
    };
  }
  const end = whole(pieces.at(-1) ?? "");
  const put = [
    start(head + first),
    ...pieces.slice(1, -1).map(whole),
    { ...end, text: end.text + tail },
  ];
  return {
    lines: replaced(lines, caret.line, 1, ...put),
    caret: { line: caret.line + put.length - 1, at: isNonEditableBlock(end) ? 0 : end.text.length },
  };
}

export function toggled(lines: readonly Line[], index: number): Line[] {
  const line = at(lines, index);
  if (isNonEditableBlock(line) || line.kind === "table" || line.kind === "code") return [...lines];
  return replaced(lines, index, 1, {
    kind: line.kind === "open" ? "done" : "open",
    text: line.text,
    ...(line.indent ? { indent: line.indent } : {}),
  });
}

export function setLineKind(lines: readonly Line[], index: number, kind: LineKind): Line[] {
  const line = at(lines, index);
  if (isNonEditableBlock(line)) return [...lines];
  const nextKind = line.kind === kind ? "text" : kind;
  if (nextKind === "hr") {
    return replaced(lines, index, 1, { kind: "hr", text: "" }, BLANK);
  }
  if (nextKind === "code") {
    return replaced(lines, index, 1, { kind: "code", text: line.text });
  }
  if (nextKind === "ol") {
    return replaced(lines, index, 1, { kind: "ol", text: line.text, ordinal: 1 });
  }
  return replaced(lines, index, 1, { kind: nextKind, text: line.text });
}

export function nearest(lines: readonly Line[], line: Line, from: number): number {
  let found = -1;
  lines.forEach((other, index) => {
    if (other.kind !== line.kind || other.text !== line.text) return;
    if (found < 0 || Math.abs(index - from) < Math.abs(found - from)) found = index;
  });
  return found;
}

export function words(lines: readonly Line[], from: Place, to: Place): string {
  const [start, end] = ordered(from, to);
  return lines
    .slice(start.line, end.line + 1)
    .map((line, index, all) => {
      if (isNonEditableBlock(line)) return "";
      const head = index === 0 ? start.at : 0;
      const tail = index === all.length - 1 ? end.at : line.text.length;
      return line.text.slice(head, tail);
    })
    .join("\n");
}

interface Block {
  readonly name: number;
  readonly text: string;
}

export function blocks(lines: readonly Line[]): Block[] {
  const found: Block[] = [];
  let start = -1;
  const close = (end: number) => {
    if (start < 0) return;
    const body = lines.slice(start + 1, end).map((line) => line.text);
    found.push({ name: start, text: (body.length ? body : [at(lines, start).text]).join("\n") });
    start = -1;
  };
  lines.forEach((line, index) => {
    if (isNonEditableBlock(line) || line.text.trim() === "") close(index);
    else if (start < 0) start = index;
  });
  close(lines.length);
  return found;
}

function stripInlineMarkdown(text: string): string {
  return text
    .replace(/\*\*(.+?)\*\*/g, "$1")
    .replace(/__(.+?)__/g, "$1")
    .replace(/\*(.+?)\*/g, "$1")
    .replace(/~~(.+?)~~/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .trim();
}

export function extractPreview(
  text: string,
  explicitTitle = "",
): {
  title: string;
  summary: string;
  openTasks: number;
  doneTasks: number;
} {
  const lines = parse(text);
  let title = explicitTitle.trim();
  let summary = "";
  let openTasks = 0;
  let doneTasks = 0;

  for (const line of lines) {
    if (line.kind === "open") openTasks += 1;
    if (line.kind === "done") doneTasks += 1;
    if (title && summary) continue;
    if (line.kind === "ink" || line.kind === "file" || line.kind === "hr") continue;
    const raw =
      line.kind === "table" ? line.text.replaceAll("|", " ").replace(/-+/g, " ") : line.text;
    const clean = stripInlineMarkdown(raw).replace(/\s+/g, " ").trim();
    if (!clean) continue;
    if (!title) {
      title = clean.slice(0, 120);
    } else if (!summary && clean !== title) {
      summary = clean.slice(0, 160);
    }
  }
  return {
    title,
    summary,
    openTasks,
    doneTasks,
  };
}

export function parseImportedMarkdown(
  filename: string,
  rawText: string,
): { title: string; body: string } {
  let content = rawText.replaceAll("\r\n", "\n").replaceAll("\r", "\n");
  if (content.startsWith("---\n")) {
    const end = content.indexOf("\n---\n", 4);
    if (end > 0) content = content.slice(end + 5);
  }
  const lines = content.split("\n");
  let title = "";
  let bodyStart = 0;
  while (bodyStart < lines.length && (lines[bodyStart] ?? "").trim() === "") {
    bodyStart += 1;
  }
  const first = lines[bodyStart] ?? "";
  if (first.startsWith("# ")) {
    title = first.slice(2).trim();
    bodyStart += 1;
    while (bodyStart < lines.length && (lines[bodyStart] ?? "").trim() === "") {
      bodyStart += 1;
    }
  } else {
    title = filename.replace(/\.(md|markdown|txt)$/i, "").trim();
  }
  return {
    title,
    body: lines.slice(bodyStart).join("\n").trimEnd(),
  };
}

const wordsPerLine = new WeakMap<Line, number>();

export function countWords(lines: readonly Line[]): { words: number; chars: number } {
  let wordCount = 0;
  let chars = 0;
  for (const line of lines) {
    if (isNonEditableBlock(line)) continue;
    let words = wordsPerLine.get(line);
    if (words === undefined) {
      const trimmed = line.text.trim();
      words = trimmed ? trimmed.split(/\s+/).length : 0;
      wordsPerLine.set(line, words);
    }
    if (words) chars += line.text.length;
    wordCount += words;
  }
  return { words: wordCount, chars };
}

export function plainTextOf(text: string): string {
  return parse(text)
    .filter((line) => !isNonEditableBlock(line))
    .map((line) => {
      if (line.kind === "ul") return `• ${stripInlineMarkdown(line.text)}`;
      if (line.kind === "ol") return `${line.ordinal ?? 1}. ${stripInlineMarkdown(line.text)}`;
      if (line.kind === "open") return `☐ ${stripInlineMarkdown(line.text)}`;
      if (line.kind === "done") return `☑ ${stripInlineMarkdown(line.text)}`;
      return stripInlineMarkdown(line.text);
    })
    .join("\n")
    .trim();
}
