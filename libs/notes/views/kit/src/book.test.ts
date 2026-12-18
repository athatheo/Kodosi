import { expect, jest, test } from "bun:test";
import { type Body, MOST_FRAME_BYTES, type ToNotes } from "@notes/contract";
import { Book } from "./book";
import { canonicalPage } from "./editor";

function notebook(
  post: (frame: ToNotes) => void,
  overrides: Partial<{
    changed(leaf: string): void;
    full(leaf: string): void;
    missingFiles(leaf: string): void;
    unsaved(leaf: string): void;
  }> = {},
): Book {
  const ignore = () => {};
  return new Book(post, {
    listed: ignore,
    changed: overrides.changed ?? ignore,
    arrived: ignore,
    full: overrides.full ?? ignore,
    missingFiles: overrides.missingFiles ?? ignore,
    unsaved: overrides.unsaved ?? ignore,
    room: ignore,
    held: ignore,
    fileLoaded: ignore,
    artwork: ignore,
    searched: ignore,
  });
}

function opened(body: Body) {
  const sent: Extract<ToNotes, { type: "edit" }>[] = [];
  const book = notebook((m) => {
    if (m.type === "edit") sent.push(m);
  });
  const leaf = "page:ideas";
  book.take({
    type: "book",
    epoch: "original",
    to: book.view,
    rev: 1,
    pages: [],
    categories: [],
    days: [],
    full: false,
    reach: "here",
    unsent: false,
    leaves: [{ leaf, rev: 5, body }],
  });
  return { book, leaf, sent };
}

test("editing a large leaf sends just the changed Unicode range or new stroke", () => {
  const strokes = Array.from({ length: 500 }, (_, id) => ({ id, width: 3, points: [10, 4, 1] }));
  const ink = { s: { height: 240, strokes } };
  const words = "x".repeat(300 * 1024);
  const before = `🖊${words}\n![](ink:s)`;
  const after = `🖋${words}\n![](ink:s)`;
  const { book, leaf, sent } = opened({ text: before, ink, files: {} });
  expect(book.edited(leaf, after, ink, {})).toBe(true);
  book.flush(leaf);
  const first = sent[0]!;
  expect(first.change).toEqual({ text: { at: 0, remove: 2, insert: "🖋" } });
  book.take({ type: "saved", epoch: "original", to: book.view, seq: first.seq, leaf, rev: 6 });
  const added = { id: 501, width: 4, points: [12, 4, 1] };
  expect(book.edited(leaf, after, { s: { height: 240, strokes: [...strokes, added] } }, {})).toBe(
    true,
  );
  book.flush(leaf);
  const second = sent[1]!;
  expect(second.change).toEqual({ ink: { s: { height: 240, insert: [[500, added]] } } });
  book.take({ type: "saved", epoch: "original", to: book.view, leaf, rev: 7, seq: second.seq });
  expect(book.body(leaf).ink.s?.strokes).toHaveLength(501);
  book.close();
});

test("ink goes to local storage on lift even with no cloud space, and pending strokes stay ordered", () => {
  const { book, leaf, sent } = opened({ text: "", ink: {}, files: {} });
  book.take({ type: "room", full: true });
  const one = { id: 1, width: 2, points: [128, 64, 42], subunits: 64 };
  const two = { id: 2, width: 2, points: [384, 125, 40], subunits: 64 };
  book.edited(leaf, "", { "page:": { height: 1000, strokes: [one] } }, {});
  expect(sent).toHaveLength(1);
  book.edited(leaf, "", { "page:": { height: 1000, strokes: [one, two] } }, {});
  book.take({ type: "saved", to: book.view, leaf, seq: sent[0]!.seq, epoch: "original", rev: 6 });
  expect(sent[1]?.change.ink?.["page:"]?.insert).toEqual([[1, two]]);
  book.take({ type: "saved", to: book.view, leaf, seq: sent[1]!.seq, epoch: "original", rev: 7 });
  expect(book.body(leaf).ink["page:"]?.strokes).toEqual([one, two]);
  book.close();
});

test("a refused ink save keeps the visible draft and retries it with the next edit", () => {
  const original = { text: "Notes", ink: {}, files: {} };
  const { book, leaf, sent } = opened(original);
  const first = { id: 1, width: 2, points: [12, 24, 127] };
  const ink = { "page:": { height: 1000, strokes: [first] } };
  book.edited(leaf, original.text, ink, {});
  book.flush(leaf);
  book.take({
    type: "full",
    to: book.view,
    leaf,
    epoch: "original",
    rev: 5,
    seq: sent[0]!.seq,
    seen: 0,
    body: original,
  });
  expect(book.body(leaf).ink).toEqual(ink);
  expect(book.hasFailed(leaf)).toBe(true);
  book.edited(leaf, "Notes!", ink, {});
  book.flush(leaf);
  expect(sent[1]?.change.ink?.["page:"]?.insert).toEqual([[0, first]]);
  book.take({ type: "saved", to: book.view, leaf, seq: sent[1]!.seq, epoch: "original", rev: 6 });
  expect(book.hasFailed(leaf)).toBe(false);
  book.close();
});

test("edits across every Unicode boundary reconstruct the note without a split surrogate", () => {
  const glyphs = ["α", "🖊", "🖋", "漢", "e\u0301"];
  const before = glyphs.join("");
  for (let left = 0; left <= glyphs.length; left++) {
    for (let right = left; right <= glyphs.length; right++) {
      const after = glyphs.slice(0, left).join("") + "🖌" + glyphs.slice(right).join("");
      const { book, leaf, sent } = opened({ text: before, ink: {}, files: {} });
      book.edited(leaf, after, {}, {});
      book.flush(leaf);
      const splice = sent[0]?.change.text;
      if (!splice) throw new Error("No text edit");
      const { at, remove, insert } = splice;
      const start = before.slice(0, at);
      const end = before.slice(at + remove);
      expect([start, insert, end].every((part) => part.isWellFormed())).toBe(true);
      expect(start + insert + end).toBe(after);
      book.close();
    }
  }
});

test("close rebases edits after a lost receipt", () => {
  const body = { text: "start", ink: {}, files: {} };
  const { book, leaf, sent } = opened(body);
  book.edited(leaf, "start one", {}, {});
  book.flush(leaf);
  book.edited(leaf, "start one two", {}, {});
  book.close();
  const settled = jest.fn();
  book.afterSaves(settled);
  expect(settled).not.toHaveBeenCalled();
  const [first, second] = sent;
  if (!first || !second) throw new Error("The view did not flush both edits on close.");
  expect(second.base).toEqual({ after: first.seq });
  book.take({
    type: "rebase",
    to: book.view,
    leaf,
    epoch: "reopened",
    seq: second.seq,
    seen: first.seq,
    rev: 1,
    body: { ...body, text: "new\nstart one" },
  });
  expect(sent[2]).toMatchObject({
    base: 1,
    epoch: "reopened",
    restore: { text: { at: 0, remove: 4, insert: "" } },
    change: { text: { at: 9, remove: 0, insert: " two" } },
  });
  expect(book.body(leaf).text).toBe("start one two");
  expect(settled).not.toHaveBeenCalled();
  book.take({
    type: "saved",
    epoch: "reopened",
    to: book.view,
    leaf,
    seq: second.seq,
    rev: 2,
    body: { ...body, text: "new\nstart one two" },
  });
  expect(book.body(leaf).text).toBe("new\nstart one two");
  expect(settled).toHaveBeenCalledTimes(1);
});

test("disposal waits for each leaf and ignores duplicate or unrelated receipts", () => {
  const { book, leaf, sent } = opened({ text: "before", ink: {}, files: {} });
  const other = "page:later";
  book.take({ type: "leaf", leaf: other, rev: 1, body: { text: "old", ink: {}, files: {} } });
  for (const target of [leaf, other]) book.edited(target, "kept", {}, {});
  book.close();
  const settled = jest.fn();
  book.afterSaves(settled);
  expect(sent).toHaveLength(2);
  const receipt = (at: number, to = book.view) => {
    const edit = sent[at]!;
    book.take({ type: "saved", to, epoch: "original", leaf: edit.leaf, seq: edit.seq, rev: 6 });
  };
  receipt(1);
  receipt(0, crypto.randomUUID());
  receipt(1);
  expect(settled).not.toHaveBeenCalled();
  receipt(0);
  receipt(0);
  expect(settled).toHaveBeenCalledTimes(1);
  const idle = jest.fn();
  book.afterSaves(idle);
  expect(idle).toHaveBeenCalledTimes(1);
});

test("dismissing a view while a file is being saved keeps both the upload and the page edit alive", async () => {
  const { book, leaf, sent } = opened({ text: "start", ink: {}, files: {} });
  const settled = jest.fn();
  const work = book.transfer(
    (async () => {
      expect(await book.putFile("small", "one.txt", "text/plain", 1, "YQ==")).toBe(true);
      const result = await book.saveAndWait(leaf, "with attachment", {}, {});
      expect(result).toBe("saved");
    })(),
  );
  book.close();
  book.afterSaves(settled);
  expect(settled).not.toHaveBeenCalled();
  book.take({ type: "fileSaved", to: book.view, id: "small", ok: true });
  await Promise.resolve();
  expect(sent).toHaveLength(1);
  expect(settled).not.toHaveBeenCalled();
  book.take({ type: "saved", to: book.view, epoch: "original", leaf, seq: sent[0]!.seq, rev: 6 });
  await work;
  expect(settled).toHaveBeenCalledTimes(1);
});

test("a late transfer cannot close a reopened notebook or keep a hidden one subscribed forever", async () => {
  jest.useFakeTimers();
  try {
    const closed = jest.fn();
    const book = notebook((m) => {
      if (m.type === "close") closed();
    });
    book.open("2026-12-12");
    const first = Promise.withResolvers<void>();
    const accepted = book.transfer(first.promise);
    book.close();
    expect(closed).not.toHaveBeenCalled();
    book.open("2026-12-12");
    first.resolve();
    await accepted;
    jest.advanceTimersByTime(2000);
    expect(closed).not.toHaveBeenCalled();

    const stalled = Promise.withResolvers<void>();
    const waiting = book.transfer(stalled.promise);
    book.close();
    jest.advanceTimersByTime(1000);
    expect(closed).toHaveBeenCalledTimes(1);
    stalled.resolve();
    await waiting;
    expect(closed).toHaveBeenCalledTimes(1);
  } finally {
    jest.clearAllTimers();
    jest.useRealTimers();
  }
});

test("an unconfirmed import can still be saved after its waiter times out", async () => {
  jest.useFakeTimers();
  try {
    const { book, leaf, sent } = opened({ text: "", ink: {}, files: {} });
    const result = book.saveAndWait(leaf, "imported", {}, {}, 100);
    book.close();
    jest.advanceTimersByTime(100);
    expect(await result).toBe("pending");
    book.take({ type: "saved", to: book.view, epoch: "original", leaf, rev: 6, seq: sent[0]!.seq });
    expect(book.body(leaf).text).toBe("imported");
    const failed = book.saveAndWait(leaf, "too big", {}, {});
    book.take({
      type: "full",
      to: book.view,
      epoch: "original",
      leaf,
      rev: 6,
      seq: sent[1]!.seq,
      seen: sent[0]!.seq,
      body: { text: "imported", ink: {}, files: {} },
    });
    expect(await failed).toBe("rejected");
    expect(book.body(leaf).text).toBe("imported");
  } finally {
    jest.clearAllTimers();
    jest.useRealTimers();
  }
});

test("distant edits remain separate when a single splice would exceed the frame limit", () => {
  const text = "p".repeat(300 * 1024);
  const { book, leaf, sent } = opened({ text, ink: {}, files: {} });
  const start = `!${text}`;
  expect(
    book.edited(
      leaf,
      start,
      {},
      {},
      {
        before: text,
        splice: { at: 0, remove: 0, insert: "!" },
      },
    ),
  ).toBe(true);
  expect(
    book.edited(
      leaf,
      `${start}?`,
      {},
      {},
      {
        before: start,
        splice: { at: start.length, remove: 0, insert: "?" },
      },
    ),
  ).toBe(true);
  const first = sent[0]!;
  expect(first.change.text).toEqual({ at: 0, remove: 0, insert: "!" });
  book.take({ type: "saved", to: book.view, leaf, seq: first.seq, epoch: "original", rev: 6 });
  const second = sent[1]!;
  expect(second.change.text).toEqual({ at: start.length, remove: 0, insert: "?" });
  book.take({ type: "saved", to: book.view, leaf, seq: second.seq, epoch: "original", rev: 7 });
  expect(book.body(leaf).text).toBe(`${start}?`);
  book.close();
});

test("a day omitted from a partial opening is not writable as an empty note", () => {
  const sent: ToNotes[] = [];
  const book = notebook((frame) => sent.push(frame));
  const day = "2026-11-28";
  const monday = "2026-11-23";
  const leaf = `day:${day}`;
  try {
    book.open(day);
    book.take({
      type: "book",
      to: book.view,
      epoch: "store",
      rev: 1,
      pages: [],
      categories: [],
      days: [],
      leaves: [],
      full: false,
      reach: "synced",
      unsent: false,
    });
    expect(book.has(leaf)).toBe(false);
    book.week(monday);
    expect(sent.filter((m) => m.type === "week")).toEqual([
      { type: "week", view: book.view, monday },
    ]);
    book.take({
      type: "week",
      to: book.view,
      monday,
      deferred: [],
      leaves: [{ leaf, rev: 3, body: { text: "Keep Saturday's writing", ink: {}, files: {} } }],
    });
    expect(book.has(leaf)).toBe(true);
    expect(book.body(leaf).text).toBe("Keep Saturday's writing");
  } finally {
    book.close();
  }
});

test("a deferred day stays read-only through a broken reply until all of its ink arrives", async () => {
  const sent: ToNotes[] = [];
  const book = notebook((message) => sent.push(message));
  const leaf = "day:2026-12-15";
  book.open(leaf.slice(4));
  try {
    book.take({
      type: "book",
      to: book.view,
      epoch: "store",
      rev: 1,
      pages: [],
      categories: [],
      days: [],
      leaves: [],
      full: false,
      reach: "here",
      unsent: false,
    });
    const loaded = book.ensureLoaded(leaf);
    book.take({
      type: "week",
      to: book.view,
      monday: "2026-12-14",
      leaves: [],
      deferred: [leaf],
    });
    expect(sent.at(-1)).toEqual({ type: "getLeaf", view: book.view, leaf });
    expect(book.has("day:2026-12-14")).toBe(true);
    const strokes = [{ id: 7, width: 4, points: [16, 64, 100] }];
    const body = { text: "Roof", ink: { "page:": { strokes, height: 1000 } }, files: {} };
    const frame = JSON.stringify({ type: "leaf", leaf, rev: 2, body });
    const first = { type: "part", id: 1, total: 2, index: 0, part: frame.slice(0, 53) } as const;
    const last = { ...first, index: 1, part: frame.slice(53) };
    book.take(first);
    book.take({ ...last, id: 2 });
    expect(book.has(leaf)).toBe(false);
    book.take({ ...first, id: 3 });
    expect(book.isLoaded(leaf)).toBe(false);
    book.take({ ...last, id: 3 });
    expect(await loaded).toBe(true);
    expect(book.has(leaf)).toBe(true);
    expect(book.body(leaf)).toEqual(body);
  } finally {
    book.close();
  }
});

test("continuous typing saves a revision and keeps the edits made before its acknowledgement", () => {
  jest.useFakeTimers();
  try {
    const sent: Extract<ToNotes, { type: "edit" }>[] = [];
    const book = notebook((frame) => {
      if (frame.type === "edit") sent.push(frame);
    });
    const leaf = "day:2026-12-05";
    let words = "";
    for (let at = 0; at < 35; at++) {
      words += "x";
      book.edited(leaf, words, {}, {});
      jest.advanceTimersByTime(100);
    }
    expect(sent).toHaveLength(1);
    const first = sent[0];
    if (!first) throw new Error("No edit reached the notebook during typing.");
    const written = first.change.text?.insert ?? "";
    expect(written.length).toBeLessThan(words.length);
    book.take({ type: "saved", epoch: "", to: book.view, leaf, seq: first.seq, rev: 2 });
    expect(sent).toHaveLength(2);
    expect(sent[1]).toMatchObject({
      leaf,
      base: 2,
      change: { text: { at: written.length, remove: 0, insert: words.slice(written.length) } },
    });
  } finally {
    jest.clearAllTimers();
    jest.useRealTimers();
  }
});

test("a note that the notebook does not acknowledge shows as unsaved until it is kept", () => {
  jest.useFakeTimers();
  try {
    const { book, leaf, sent } = opened({ text: "", ink: {}, files: {} });
    book.edited(leaf, "kept only in this view", {}, {});
    book.flush(leaf);
    expect(book.hasFailed(leaf)).toBe(false);
    jest.advanceTimersByTime(4000);
    expect(book.hasFailed(leaf)).toBe(false);
    jest.advanceTimersByTime(4000);
    expect(book.hasFailed(leaf)).toBe(true);
    book.edited(leaf, "kept only in this view, and more", {}, {});
    expect(book.hasFailed(leaf)).toBe(true);
    const first = sent[0];
    if (!first) throw new Error("No edit reached the notebook.");
    book.take({ type: "saved", epoch: "original", to: book.view, leaf, seq: first.seq, rev: 6 });
    expect(book.hasFailed(leaf)).toBe(false);
  } finally {
    jest.clearAllTimers();
    jest.useRealTimers();
  }
});

test("pruning attachments preserves the undo snapshot", () => {
  const stroke = { id: 1, width: 3, points: [0, 0, 1] };
  const fileMeta = { name: "doc.txt", mime: "text/plain", size: 5 };
  const before = canonicalPage(
    [
      { kind: "text", text: "Hello" },
      { kind: "ink", text: "d1" },
      { kind: "file", text: "f1" },
    ],
    { d1: { height: 200, strokes: [stroke] } },
    { f1: fileMeta },
  );
  const after = canonicalPage([{ kind: "text", text: "Hello" }], before.inks, before.files);
  expect(after.inks).toEqual({});
  expect(after.files).toEqual({});
  expect(before.inks.d1?.strokes).toEqual([stroke]);
  expect(before.files.f1).toEqual(fileMeta);
});

test("a picture keeps its marks through text edits without a second drawing block", () => {
  const file = { name: "studio.svg", mime: "image/svg+xml", size: 340 };
  const stroke = { id: 7, width: 3, points: [200, 400, 128] };
  const picture = { kind: "file", text: "studio" } as const;
  const lines = [{ kind: "text", text: "East wall" } as const, picture];
  const files = { studio: file };
  const inks = { "file:studio": { height: 600, strokes: [stroke] } };
  const page = canonicalPage(lines, inks, files);
  expect(page.inks).toEqual(inks);
  expect(canonicalPage(lines.slice(0, 1), page.inks, page.files).inks).toEqual({});
  const cleared = canonicalPage(lines, { "file:studio": { height: 600, strokes: [] } }, files);
  expect(cleared).toEqual({ lines, files, inks: {} });
  expect(page.inks["file:studio"]?.strokes).toEqual([stroke]);
});

test("a large rebase fits the wire limit and accepts later edits", () => {
  const sent: ToNotes[] = [];
  const fullCalls: string[] = [];
  const unsavedCalls: string[] = [];
  const book = notebook((m) => sent.push(m), {
    full: (l) => fullCalls.push(l),
    unsaved: (l) => unsavedCalls.push(l),
  });
  const leaf = "page:large";
  const size = 2_359_296;
  const initialBody = `Title\n${"a".repeat(size)}`;
  const remoteBody = `RemoteTitle\n${"b".repeat(size)}`;
  book.take({
    type: "book",
    epoch: "e1",
    to: book.view,
    rev: 1,
    pages: [],
    categories: [],
    days: [],
    full: false,
    reach: "here",
    unsent: false,
    leaves: [{ leaf, rev: 1, body: { text: initialBody, ink: {}, files: {} } }],
  });

  expect(book.edited(leaf, `!${initialBody}`, {}, {})).toBe(true);
  book.flush(leaf);
  const first = sent.find((m) => m.type === "edit");
  if (!first) throw new Error("Missing local edit");
  expect(first.change.text?.insert).toBe("!");

  sent.length = 0;
  book.take({
    type: "rebase",
    to: book.view,
    leaf,
    epoch: "e1",
    seq: first.seq,
    seen: 0,
    rev: 16,
    body: { text: remoteBody, ink: {}, files: {} },
  });

  expect(fullCalls).toEqual([]);
  expect(unsavedCalls).toEqual([]);
  const parts = sent.filter(
    (m): m is Extract<ToNotes, { type: "editPart" }> => m.type === "editPart",
  );
  expect(parts.length).toBeGreaterThanOrEqual(2);
  for (const [i, part] of parts.entries()) {
    expect(part.seq).toBe(first.seq);
    expect(part.index).toBe(i);
    expect(part.total).toBe(parts.length);
    expect(new TextEncoder().encode(JSON.stringify(part)).length).toBeLessThanOrEqual(
      MOST_FRAME_BYTES,
    );
  }
  const assembled = JSON.parse(parts.map((p) => p.part).join("")) as Extract<
    ToNotes,
    { type: "edit" }
  >;
  expect(assembled.type).toBe("edit");
  expect(assembled.base).toBe(16);
  expect(assembled.restore).toBeDefined();

  const merged = `RemoteTitle\n!Title\n${"b".repeat(size)}`;
  book.take({
    type: "saved",
    to: book.view,
    epoch: "e1",
    leaf,
    seq: first.seq,
    rev: 17,
    body: { text: merged, ink: {}, files: {} },
  });
  expect(book.body(leaf).text).toBe(merged);

  sent.length = 0;
  expect(book.edited(leaf, `${merged}?`, {}, {})).toBe(true);
  book.flush(leaf);
  expect(sent).toHaveLength(1);
  expect(sent[0]?.type).toBe("edit");
  expect(fullCalls).toEqual([]);
  book.close();
});

test("a remote change between two pending edits rebases as one sequence", () => {
  const sent: ToNotes[] = [];
  const book = notebook((m) => sent.push(m));
  const leaf = "page:ends";
  const middle = Array.from({ length: 3000 }, (_, i) => `line-${i}-${"x".repeat(95)}`).join("\n");
  const initial = `first\n${middle}\nlast`;
  book.take({
    type: "book",
    epoch: "e1",
    to: book.view,
    rev: 1,
    pages: [],
    categories: [],
    days: [],
    full: false,
    reach: "here",
    unsent: false,
    leaves: [{ leaf, rev: 1, body: { text: initial, ink: {}, files: {} } }],
  });

  const withStart = `!${initial}`;
  expect(book.edited(leaf, withStart, {}, {})).toBe(true);
  const withBoth = `${withStart}?`;
  expect(book.edited(leaf, withBoth, {}, {})).toBe(true);
  book.flush(leaf, true);
  const edits = sent.filter((m): m is Extract<ToNotes, { type: "edit" }> => m.type === "edit");
  expect(edits).toHaveLength(2);

  sent.length = 0;
  const remoteLines = initial.split("\n");
  remoteLines[1500] = "remote-middle-edit";
  const remoteText = remoteLines.join("\n");
  book.take({
    type: "rebase",
    to: book.view,
    leaf,
    epoch: "e1",
    seq: edits[1]!.seq,
    seen: 0,
    rev: 20,
    body: { text: remoteText, ink: {}, files: {} },
  });

  const parts = sent.filter(
    (m): m is Extract<ToNotes, { type: "editPart" }> => m.type === "editPart",
  );
  expect(parts.length).toBeGreaterThanOrEqual(2);
  for (const part of parts) {
    expect(part.seq).toBe(edits[1]!.seq);
    expect(new TextEncoder().encode(JSON.stringify(part)).length).toBeLessThanOrEqual(
      MOST_FRAME_BYTES,
    );
  }
  book.close();
});

test("close flushes typing held by backpressure", () => {
  const { book, leaf, sent } = opened({ text: "", ink: {}, files: {} });
  let text = "";
  for (let i = 0; i < 100; i += 1) {
    text += String(i % 10);
    expect(book.edited(leaf, text, {}, {})).toBe(true);
    book.flush(leaf, true);
  }
  expect(sent.length).toBeLessThan(text.length);
  expect(book.body(leaf).text).toBe(text);
  book.close();
  let received = "";
  for (const edit of sent) {
    const { at, remove, insert } = edit.change.text!;
    received = received.slice(0, at) + insert + received.slice(at + remove);
  }
  expect(received).toBe(text);
});

test("undo restores files before their links and rolls back on missing bytes", () => {
  const sent: ToNotes[] = [];
  const missing: string[] = [];
  const book = notebook((m) => sent.push(m), { missingFiles: (l) => missing.push(l) });
  const leaf = "page:manyfiles";
  const files: Record<string, { name: string; mime: string; size: number }> = {};
  const lines: string[] = [];
  for (let i = 0; i < 13; i += 1) {
    const id = `f${i}`;
    files[id] = { name: `${id}.txt`, mime: "text/plain", size: 4 };
    lines.push(`![](file:${id})`);
  }
  const initialText = lines.join("\n");
  book.take({
    type: "book",
    epoch: "e1",
    to: book.view,
    rev: 1,
    pages: [],
    categories: [],
    days: [],
    full: false,
    reach: "here",
    unsent: false,
    leaves: [{ leaf, rev: 1, body: { text: initialText, ink: {}, files } }],
  });
  for (const [id, meta] of Object.entries(files)) {
    book.take({
      type: "file",
      to: book.view,
      id,
      ...meta,
      data: btoa("data"),
    });
  }

  sent.length = 0;
  expect(book.edited(leaf, "", {}, {})).toBe(true);
  book.flush(leaf);
  const del = sent[0] as Extract<ToNotes, { type: "edit" }>;
  book.take({ type: "saved", to: book.view, epoch: "e1", leaf, seq: del.seq, rev: 2 });

  sent.length = 0;
  expect(book.edited(leaf, initialText, {}, files)).toBe(true);
  book.flush(leaf);
  const puts = sent.filter((m): m is Extract<ToNotes, { type: "putFile" }> => m.type === "putFile");
  expect(puts.map((put) => put.id).sort()).toEqual(Object.keys(files).sort());
  const undoEdit = sent.at(-1) as Extract<ToNotes, { type: "edit" }>;
  expect(undoEdit.type).toBe("edit");

  book.take({
    type: "missingFiles",
    to: book.view,
    leaf,
    seq: undoEdit.seq,
    epoch: "e1",
    seen: del.seq,
    rev: 2,
    body: { text: "", ink: {}, files: {} },
  });
  expect(missing).toEqual([leaf]);
  expect(book.body(leaf).text).toBe("");
  book.close();
});

test("a full sketch batch keeps unsaved typing until a smaller draft saves", () => {
  const original = { text: "Notes", ink: {}, files: {} };
  const { book, leaf, sent } = opened(original);
  const text = "Notes\nKeep this sentence.";
  const sketch = [{ d: "M0 0L100 100", rgb: 0x282523, tenths: 15 }];
  const mixed = {
    text: `${text}\n![](ink:s)\n`,
    ink: { s: { height: 640, strokes: [], sketch } },
    files: {},
  };
  book.edited(leaf, text, {}, {});
  book.edited(leaf, mixed.text, mixed.ink, {});
  book.take({
    type: "full",
    to: book.view,
    leaf,
    epoch: "original",
    rev: 5,
    seq: sent[0]!.seq,
    seen: 0,
    body: original,
  });
  expect(book.body(leaf)).toEqual(mixed);
  expect(book.hasFailed(leaf)).toBe(true);
  book.edited(leaf, text, {}, {});
  book.flush(leaf);
  expect(sent[1]?.change).toEqual({ text: { at: 5, remove: 0, insert: "\nKeep this sentence." } });
  book.take({ type: "saved", to: book.view, epoch: "original", leaf, rev: 6, seq: sent[1]!.seq });
  expect(book.body(leaf).text).toBe(text);
  expect(book.hasFailed(leaf)).toBe(false);
  book.close();
});

test("a full page rolls back just the sketch and its editor-inserted blank line", () => {
  const ink = { s: { height: 640, strokes: [], sketch: [{ d: "M0 0L1 1", rgb: 0, tenths: 15 }] } };
  for (const text of ["Notes\nMore", "Notes\n   \nMore"]) {
    const original = { text, ink: {}, files: {} };
    const { book, leaf, sent } = opened(original);
    book.edited(leaf, "Notes\n![](ink:s)\n\nMore", ink, {});
    book.take({
      type: "full",
      to: book.view,
      leaf,
      seq: sent[0]!.seq,
      epoch: "original",
      rev: 5,
      seen: 0,
      body: original,
    });
    expect(book.hasFailed(leaf)).toBe(false);
    expect(book.body(leaf)).toEqual(original);
    book.close();
  }
});

test("a refused sketch above handwriting rolls back only its own anchor shift", () => {
  const stroke = { id: 1, row: 1, width: 2, points: [10, 10, 120] };
  const page = { height: 1000, strokes: [stroke] };
  const original = { text: "Notes\nMore", ink: { "page:": page }, files: {} };
  for (const row of [3, 4]) {
    const { book, leaf, sent } = opened(original);
    const ink = {
      "page:": { ...page, strokes: [{ ...stroke, row }] },
      s: { height: 640, strokes: [], sketch: [{ d: "M0 0L1 1", rgb: 0, tenths: 15 }] },
    };
    const text = "Notes\n![](ink:s)\n\nMore";
    book.edited(leaf, text, ink, {});
    book.take({
      type: "full",
      to: book.view,
      leaf,
      seq: sent[0]!.seq,
      epoch: "original",
      rev: 5,
      seen: 0,
      body: original,
    });
    expect(book.hasFailed(leaf)).toBe(row !== 3);
    expect(book.body(leaf)).toEqual(row === 3 ? original : { text, ink, files: {} });
    book.close();
  }
});

test("a refused sketch insertion or replacement rolls back cleanly and reports the page as full", async () => {
  const sent: ToNotes[] = [];
  const fullCalls: string[] = [];
  const unsavedCalls: string[] = [];
  const changedCalls: string[] = [];
  const book = notebook((m) => sent.push(m), {
    full: (leaf) => fullCalls.push(leaf),
    unsaved: (leaf) => unsavedCalls.push(leaf),
    changed: (leaf) => changedCalls.push(leaf),
  });
  const leaf = "page:sketch";
  const stroke = { id: 1, width: 2, points: [10, 10, 120] };
  const initial = {
    text: "Notes\n![](ink:s1)",
    ink: { s1: { height: 240, strokes: [stroke] } },
    files: {},
  };
  book.take({
    type: "book",
    to: book.view,
    epoch: "e1",
    rev: 1,
    pages: [],
    categories: [],
    days: [],
    full: false,
    reach: "here",
    unsent: false,
    leaves: [{ leaf, rev: 1, body: initial }],
  });

  // Replace sketch on existing drawing (keeping pen strokes identical) -> refused as full.
  const sketch = [{ d: "M0 0L100 100", rgb: 0x282523, tenths: 15 }];
  const replacing = book.saveAndWait(
    leaf,
    initial.text,
    { s1: { height: 640, strokes: [stroke], sketch } },
    {},
  );
  const edit = sent.at(-1) as Extract<ToNotes, { type: "edit" }>;
  book.take({
    type: "full",
    to: book.view,
    leaf,
    epoch: "e1",
    rev: 1,
    seq: edit.seq,
    seen: 0,
    body: initial,
  });

  expect(await replacing).toBe("rejected");
  expect(book.hasFailed(leaf)).toBe(false);
  expect(fullCalls).toEqual([leaf]);
  expect(unsavedCalls).toEqual([]);
  expect(changedCalls).toEqual([leaf]);
  expect(book.body(leaf)).toEqual(initial);
  book.close();
});
