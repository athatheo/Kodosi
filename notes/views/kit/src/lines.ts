// A page's text as lines, and the edits that keys make to them. Pure functions; no DOM.

export type LineKind = "text" | "open" | "done" | "ink";

/** For an ink line, `text` holds the drawing's ID. */
export interface Line {
  readonly kind: LineKind;
  readonly text: string;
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
const TYPED_TASK = /^(?:[-*] )?\[( |x|X)?\] /;

const BLANK: Line = { kind: "text", text: "" };

function parseLine(text: string, tasks: boolean): Line {
  if (tasks && text.startsWith(OPEN)) return { kind: "open", text: text.slice(OPEN.length) };
  if (tasks && text.startsWith(DONE)) return { kind: "done", text: text.slice(DONE.length) };
  const drawing = DRAWING.exec(text);
  return drawing?.[1] ? { kind: "ink", text: drawing[1] } : { kind: "text", text };
}

function printLine(line: Line): string {
  if (line.kind === "open") return OPEN + line.text;
  if (line.kind === "done") return DONE + line.text;
  return line.kind === "ink" ? `![](ink:${line.text})` : line.text;
}

/**
 * Empty text parses to one empty line, so a page always has a line to type on. Without `tasks`, as on a page of
 * things to copy, a task prefix stays part of the line's text.
 */
export function parse(text: string, tasks = true): Line[] {
  return text.split("\n").map((line) => parseLine(line, tasks));
}

export function print(lines: readonly Line[]): string {
  return lines.map(printLine).join("\n");
}

/**
 * Converts a typed task prefix (`[] `, `[ ] `, `- [ ] `, `[x] `) into a task. On a line that is already a task,
 * such as the one Return just created, the prefix only sets whether it is done.
 */
export function typed(line: Line): Line {
  if (line.kind === "ink") return line;
  const task = TYPED_TASK.exec(line.text);
  if (!task) return line;
  const done = task[1] === "x" || task[1] === "X";
  return { kind: done ? "done" : "open", text: line.text.slice(task[0].length) };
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

/**
 * Return starts a new line, continuing a task list. On an empty task it ends the list instead, and at the start of a
 * line it opens a line above and leaves the line as it is.
 */
export function split(lines: readonly Line[], caret: Place): Change {
  const line = at(lines, caret.line);
  if (line.kind === "ink") {
    return {
      lines: replaced(lines, caret.line + 1, 0, BLANK),
      caret: { line: caret.line + 1, at: 0 },
    };
  }
  if (isTask(line) && line.text === "") {
    return { lines: replaced(lines, caret.line, 1, BLANK), caret: { line: caret.line, at: 0 } };
  }
  if (caret.at === 0 && line.text !== "") {
    const above: Line = { kind: isTask(line) ? "open" : "text", text: "" };
    return {
      lines: replaced(lines, caret.line, 0, above),
      caret: { line: caret.line + 1, at: 0 },
    };
  }
  const head = { kind: line.kind, text: line.text.slice(0, caret.at) };
  const tail: Line = { kind: isTask(line) ? "open" : "text", text: line.text.slice(caret.at) };
  return {
    lines: replaced(lines, caret.line, 1, head, tail),
    caret: { line: caret.line + 1, at: 0 },
  };
}

/** Backspace at the start of a line turns a task into a plain line, then joins a plain line to the one above. */
export function joinBack(lines: readonly Line[], index: number): Change | undefined {
  const line = at(lines, index);
  if (isTask(line)) {
    return {
      lines: replaced(lines, index, 1, { kind: "text", text: line.text }),
      caret: { line: index, at: 0 },
    };
  }
  const before = lines[index - 1];
  if (!before || before.kind === "ink" || line.kind === "ink") return undefined;
  const joined = { kind: before.kind, text: before.text + line.text };
  return {
    lines: replaced(lines, index - 1, 2, joined),
    caret: { line: index - 1, at: before.text.length },
  };
}

/** Forward delete at the end of a line joins the next line to it. */
export function joinForward(lines: readonly Line[], index: number): Change | undefined {
  const line = at(lines, index);
  const next = lines[index + 1];
  if (!next || next.kind === "ink" || line.kind === "ink") return undefined;
  return {
    lines: replaced(lines, index, 2, { kind: line.kind, text: line.text + next.text }),
    caret: { line: index, at: line.text.length },
  };
}

function ordered(one: Place, other: Place): [Place, Place] {
  const first = one.line < other.line || (one.line === other.line && one.at <= other.at);
  return first ? [one, other] : [other, one];
}

/**
 * Where an edit of the selection from `from` to `to` ends. A selection that stops at the start of a later line, as a
 * triple click leaves it, covers the lines before it only, so typing over it does not pull that line up.
 */
export function ended(lines: readonly Line[], from: Place, to: Place): Place {
  if (to.at !== 0 || to.line <= from.line) return to;
  const before = at(lines, to.line - 1);
  return { line: to.line - 1, at: before.kind === "ink" ? 0 : before.text.length };
}

/** Removes everything between two positions. */
export function cut(lines: readonly Line[], one: Place, other: Place): Change {
  const [from, to] = ordered(one, other);
  const first = at(lines, from.line);
  const last = at(lines, to.line);
  const head = first.kind === "ink" ? "" : first.text.slice(0, from.at);
  const tail = last.kind === "ink" ? "" : last.text.slice(to.at);
  const kind = first.kind === "ink" ? "text" : first.kind;
  return {
    lines: replaced(lines, from.line, to.line - from.line + 1, { kind, text: head + tail }),
    caret: { line: from.line, at: head.length },
  };
}

/**
 * Inserts text at a position. Multi-line text becomes several lines. With `tasks`, a task prefix at the start of a
 * line makes it a task, as when a person types it.
 */
export function insert(lines: readonly Line[], caret: Place, text: string, tasks = true): Change {
  const pieces = text.replaceAll("\r\n", "\n").replaceAll("\r", "\n").split("\n");
  const line = at(lines, caret.line);
  if (line.kind === "ink")
    return insert(split(lines, caret).lines, { line: caret.line + 1, at: 0 }, text, tasks);
  const head = line.text.slice(0, caret.at);
  const tail = line.text.slice(caret.at);
  const first = pieces[0] ?? "";
  const whole = (piece: string): Line => {
    const pasted = parseLine(piece, tasks);
    return tasks ? typed(pasted) : pasted;
  };
  const start = (text: string): Line => {
    const begun: Line = { kind: line.kind, text };
    return tasks && head === "" ? typed(begun) : begun;
  };
  if (pieces.length === 1) {
    const only = start(head + first + tail);
    return {
      lines: replaced(lines, caret.line, 1, only),
      caret: { line: caret.line, at: only.text.length - tail.length },
    };
  }
  const end = whole(pieces.at(-1) ?? "");
  const put = [
    start(head + first),
    ...pieces.slice(1, -1).map(whole),
    { kind: end.kind, text: end.text + tail },
  ];
  return {
    lines: replaced(lines, caret.line, 1, ...put),
    caret: { line: caret.line + put.length - 1, at: end.kind === "ink" ? 0 : end.text.length },
  };
}

/** Cycles a line: plain to open task, open to done, done back to open. */
export function toggled(lines: readonly Line[], index: number): Line[] {
  const line = at(lines, index);
  if (line.kind === "ink") return [...lines];
  return replaced(lines, index, 1, {
    kind: line.kind === "open" ? "done" : "open",
    text: line.text,
  });
}

/** The line equal to `line` that is nearest to index `from`, or -1 when the lines have none. */
export function nearest(lines: readonly Line[], line: Line, from: number): number {
  let found = -1;
  lines.forEach((other, index) => {
    if (other.kind !== line.kind || other.text !== line.text) return;
    if (found < 0 || Math.abs(index - from) < Math.abs(found - from)) found = index;
  });
  return found;
}

/** The text between two positions as copying yields it, without task prefixes. */
export function words(lines: readonly Line[], from: Place, to: Place): string {
  const [start, end] = ordered(from, to);
  return lines
    .slice(start.line, end.line + 1)
    .map((line, index, all) => {
      if (line.kind === "ink") return "";
      const head = index === 0 ? start.at : 0;
      const tail = index === all.length - 1 ? end.at : line.text.length;
      return line.text.slice(head, tail);
    })
    .join("\n");
}

/** On a copy page, consecutive non-empty lines form one block: a name line followed by the text to copy. */
export interface Block {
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
    if (line.kind === "ink" || line.text.trim() === "") close(index);
    else if (start < 0) start = index;
  });
  close(lines.length);
  return found;
}
