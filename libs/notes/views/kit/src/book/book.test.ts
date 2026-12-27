import { afterEach, beforeEach, expect, jest, test } from "bun:test";
import {
  type Body,
  type Edit,
  type LeafState,
  MOST_FRAME_BYTES,
  type PageEntry,
  type ToNotes,
  type ToView,
} from "@notes/contract";
import { canonicalPage } from "../page/page";
import { Book } from "./book";
import { Answer, framesOf } from "./frames";

type Says<T> = T extends { to: string } ? Omit<T, "to"> : T;

const LEAF = "page:ideas";
const DAY = "day:2026-12-15";
const MONDAY = "2026-12-14";
const words = (text: string): Body => ({ text, ink: {}, files: {} });
const entry = (id: string, name = ""): PageEntry => ({
  id,
  name,
  kind: "notes",
  createdAt: 1,
  updatedAt: 1,
  pinned: false,
  category: "",
});

/** A view, what it sent, and the notebook's answers by hand. */
class Desk {
  readonly sent: ToNotes[] = [];
  readonly changed: string[] = [];
  readonly lost: string[] = [];
  readonly book = new Book((message) => this.sent.push(message), {
    opened: () => {},
    listed: () => {},
    changed: (leaf) => this.changed.push(leaf),
    lost: (leaf) => this.lost.push(leaf),
    standing: () => {},
    fileLoaded: () => {},
    targets: () => {},
    asked: () => {},
    answered: () => {},
    tools: () => {},
    searched: () => {},
  });

  constructor(body = words(""), epoch = "one") {
    this.book.open(DAY.slice(4));
    this.open(epoch, [entry("ideas")], [{ leaf: LEAF, rev: 5, body }]);
  }

  open(epoch: string, pages: PageEntry[], leaves: LeafState[] = []): void {
    const state = { full: false, reach: "here", unsent: false } as const;
    const list = { rev: 1, pages, categories: [] };
    this.say({ type: "book", epoch, days: [], leaves, previews: {}, ...list, ...state });
  }

  say(message: Says<ToView>): void {
    this.book.take({ to: this.book.view, ...message } as ToView);
  }

  write(body: Body, leaf = LEAF): void {
    this.book.edited(leaf, body);
    this.book.drafts.flush(leaf);
  }

  all<T extends ToNotes["type"]>(type: T): Extract<ToNotes, { type: T }>[] {
    return this.sent.filter((m): m is Extract<ToNotes, { type: T }> => m.type === type);
  }

  get last(): Edit {
    return this.all("edit").at(-1)!;
  }

  save({ epoch, leaf, seq }: Edit, rev: number, body?: Body): void {
    this.say({ type: "saved", epoch, leaf, seq, rev, lost: false, ...(body && { body }) });
  }

  refuse({ leaf, seq }: Edit, body: Body, more: Partial<{ epoch: string; seen: number }> = {}) {
    const why = { epoch: "one", seen: 0, full: !more.epoch, ...more };
    this.say({ type: "refused", leaf, seq, rev: 20, body, ...why });
  }
}

beforeEach(() => void jest.useFakeTimers());
afterEach(() => {
  jest.clearAllTimers();
  jest.useRealTimers();
});

test("an edit carries only changed text and preserves character boundaries", () => {
  const glyphs = ["α", "🖊", "🖋", "漢", "e\u0301"];
  const before = glyphs.join("");
  for (let left = 0; left <= glyphs.length; left++) {
    for (let right = left; right <= glyphs.length; right++) {
      const after = `${glyphs.slice(0, left).join("")}🖌${glyphs.slice(right).join("")}`;
      const desk = new Desk(words(before));
      desk.write(words(after));
      const { at, remove, insert } = desk.last.change.text!;
      const parts = [before.slice(0, at), insert, before.slice(at + remove)];
      expect(parts.every((part) => part.isWellFormed())).toBe(true);
      expect(parts.join("")).toBe(after);
    }
  }
  const strokes = Array.from({ length: 500 }, (_, id) => ({ id, width: 3, points: [10, 4, 1] }));
  const page = { ...words("![](ink:s)"), ink: { s: { height: 240, strokes } } };
  const added = { id: 501, width: 4, points: [12, 4, 1] };
  const desk = new Desk(page);
  desk.write({ ...page, ink: { s: { height: 240, strokes: [...strokes, added] } } });
  expect(desk.last.change).toEqual({ ink: { s: { height: 240, insert: [[500, added]] } } });
});

test("a long message goes in pieces that fit, and counts only when all of them came", () => {
  const insert = '漢🖊"\\\n'.repeat(150_000);
  const change = { text: { at: 0, remove: 0, insert } };
  const edit = { view: "v", leaf: LEAF, seq: 1, epoch: "one", base: 5, change };
  const frames = framesOf(edit)!;
  const parts = frames.map((frame) => (frame.type === "editPart" ? frame.part : ""));
  expect(parts.length).toBeGreaterThan(2);
  for (const frame of frames)
    expect(Buffer.byteLength(JSON.stringify(frame))).toBeLessThanOrEqual(MOST_FRAME_BYTES);
  expect(parts.every((part) => part.isWellFormed())).toBe(true);
  expect(JSON.parse(parts.join(""))).toEqual({ type: "edit", ...edit });

  const answer = new Answer();
  const piece = (id: number, index: number) =>
    answer.add({
      type: "part",
      id,
      index,
      total: 2,
      part: ['{"type":"room",', '"full":true}'][index]!,
    });
  expect([piece(1, 0), piece(2, 1), piece(3, 0), piece(3, 1)]).toEqual([
    undefined,
    undefined,
    undefined,
    { type: "room", full: true },
  ]);
});

test("one edit is on its way at a time, and the next counts from what became of it", () => {
  const desk = new Desk();
  for (let text = "x"; text.length <= 25; text += "x") {
    desk.book.edited(LEAF, words(text));
    jest.advanceTimersByTime(100);
  }
  expect(desk.all("edit")).toHaveLength(1); // Also while somebody types without a pause.
  const first = desk.last;
  jest.advanceTimersByTime(8000); // Nobody answers. It goes again as it was, and the page says so.
  expect(desk.all("edit").every((edit) => edit.seq === first.seq)).toBe(true);
  expect(desk.book.drafts.trouble(LEAF)).toBe("silent");
  desk.save(first, 6);
  expect(desk.book.drafts.trouble(LEAF)).toBeUndefined();
  const typed = first.change.text!.insert.length;
  const rest = { at: typed, remove: 0, insert: "x".repeat(25 - typed) };
  expect(desk.last).toMatchObject({ base: 6, change: { text: rest } });
  // A line of somebody else is on the page now. The view goes on from what it had.
  desk.book.edited(LEAF, words(`${"x".repeat(25)}!`));
  desk.save(desk.last, 7, words(`${"x".repeat(25)}\nelsewhere`));
  expect(desk.last.base).toEqual({ after: desk.last.seq - 1 });
  expect(desk.changed).toEqual([]);
  desk.save(desk.last, 8, words(`${"x".repeat(25)}!\nelsewhere`));
  expect(desk.changed).toEqual([LEAF]);
  expect(desk.book.body(LEAF).text).toBe(`${"x".repeat(25)}!\nelsewhere`);
});

test("a notebook that started anew gets what the view had, and only what it has not seen", () => {
  const desk = new Desk(words("start"));
  desk.write(words("start one"));
  desk.book.edited(LEAF, words("start one two"));
  desk.book.close();
  const settled = jest.fn();
  desk.book.afterSaves(settled);
  const [first, second] = desk.all("edit");
  expect(second!.base).toEqual({ after: first!.seq });
  const now = words("new\nstart one");
  desk.refuse(first!, now, { epoch: "two", seen: first!.seq }); // The answer to the last one counts.
  desk.refuse(second!, now, { epoch: "two", seen: first!.seq });
  expect(desk.last).toMatchObject({
    epoch: "two",
    base: 20,
    restore: { text: { at: 0, remove: 4, insert: "" } },
    change: { text: { at: 9, remove: 0, insert: " two" } },
  });
  expect(desk.book.body(LEAF).text).toBe("start one two");
  expect(settled).not.toHaveBeenCalled();
  desk.save(desk.last, 21, words("new\nstart one two"));
  desk.save(desk.last, 21, words("new\nstart one two"));
  expect(desk.book.body(LEAF).text).toBe("new\nstart one two");
  expect(settled).toHaveBeenCalledTimes(1);
});

test("what has no room stays on the page, and goes once it fits", async () => {
  const desk = new Desk(words("Notes"));
  desk.write(words("Notes and much more"));
  desk.book.edited(LEAF, words("Notes and more"));
  desk.refuse(desk.last, words("Notes"));
  expect(desk.last.change.text!.insert).toBe(" and more"); // It is shorter by now.
  const saved = desk.book.drafts.saved(LEAF);
  desk.refuse(desk.last, words("Notes"));
  expect(await saved).toBe(false);
  expect(desk.book.drafts.trouble(LEAF)).toBe("full");
  expect(desk.book.body(LEAF).text).toBe("Notes and more");
  desk.write(words("Notes!"));
  expect(desk.last.change.text!.insert).toBe("!");
  desk.save(desk.last, 21);
  expect(desk.book.drafts.trouble(LEAF)).toBeUndefined();
  expect(await desk.book.drafts.saved(LEAF)).toBe(true);
});

test("news waits while something is under the person's hands", () => {
  const desk = new Desk(words("Plan"));
  const { drafts } = desk.book;
  drafts.hold(LEAF);
  desk.say({ type: "leaf", leaf: LEAF, rev: 6, body: words("Plan\nfrom elsewhere") });
  expect(desk.book.body(LEAF).text).toBe("Plan");
  const stroke = { id: 1, width: 2, points: [128, 64, 42], subunits: 64 };
  const drawn = { ...words("Plan"), ink: { "page:": { height: 1000, strokes: [stroke] } } };
  desk.book.edited(LEAF, drawn);
  drafts.release();
  expect(desk.last).toMatchObject({
    base: 5,
    change: { ink: { "page:": { insert: [[0, stroke]] } } },
  });
  expect(desk.changed).toEqual([]);
  const both = { ...drawn, text: "Plan\nfrom elsewhere" };
  desk.save(desk.last, 7, both);
  expect(desk.changed).toEqual([LEAF]);
  expect(desk.book.body(LEAF)).toBe(both);
  // Nothing came of it, so there is nothing to send, and the news can show.
  drafts.hold(LEAF);
  desk.say({ type: "leaf", leaf: LEAF, rev: 8, body: words("Another plan") });
  drafts.release();
  expect(desk.all("edit")).toHaveLength(1);
  expect(desk.changed).toEqual([LEAF, LEAF]);
  expect(desk.book.body(LEAF).text).toBe("Another plan");
  // The person goes on with another page before this one is free.
  drafts.hold(LEAF);
  drafts.hold(DAY);
  desk.say({ type: "leaf", leaf: LEAF, rev: 9, body: words("The last plan") });
  expect(desk.book.body(LEAF).text).toBe("The last plan");
});

test("an answer that was taken off does not come back with what the person writes", () => {
  const desk = new Desk(words("Plan\n![](space:)\n> Three birds.\n"));
  desk.book.drafts.hold(LEAF);
  desk.book.takeOff({ type: "answered", leaf: LEAF, rev: 5, name: "Dosi" });
  desk.say({ type: "leaf", leaf: LEAF, rev: 6, body: words("Plan") });
  desk.write(words("Plan B\n![](space:)\n> Three birds.\n"));
  expect(desk.last).toMatchObject({ base: 5, change: { text: { at: 4, insert: " B" } } });
});

test("the list keeps what was done here, whatever comes from elsewhere", () => {
  const desk = new Desk();
  const { book } = desk;
  const names = () => book.pages.map(({ id, name }) => `${id}:${name}`);
  const told = (epoch: string, rev: number, pages: PageEntry[], by = "other") =>
    desk.say({ type: "pages", epoch, rev, by, pages, categories: [] });
  book.add([entry("new")]);
  book.edited("page:new", words("first words"));
  told("one", 2, [entry("ideas", "Ideas"), entry("far")]); // Another view was faster.
  expect(names()).toEqual(["new:", "ideas:Ideas", "far:"]);
  // The notebook starts anew without the new page. Another device removed one meanwhile.
  const theirs = entry("ideas", "Ideas");
  desk.open("two", [theirs]);
  expect(names()).toEqual(["new:", "ideas:Ideas"]);
  expect(book.body("page:new").text).toBe("first words");
  const last = () => desk.all("pages").at(-1)!;
  expect(last()).toMatchObject({ epoch: "two", base: 1, pages: [{ id: "new" }, { id: "ideas" }] });
  // What the person does before the answer goes after it.
  book.change("page:new", { name: "New" });
  expect(desk.all("pages")).toHaveLength(2);
  told("two", 2, [entry("new"), theirs], book.view);
  expect(names()).toEqual(["new:New", "ideas:Ideas"]);
  expect(last()).toMatchObject({ base: 2, pages: [{ name: "New" }, {}] });
  told("two", 3, [entry("new", "New"), theirs], book.view);
  told("one", 9, []); // That notebook is gone.
  expect(names()).toEqual(["new:New", "ideas:Ideas"]);
  told("two", 4, [entry("ideas")]);
  expect(names()).toEqual(["ideas:"]);
  expect(book.drafts.has("page:new")).toBe(false);
});

test("an attachment that was taken off comes back with what is in it", () => {
  const desk = new Desk();
  const ids = Array.from({ length: 13 }, (_, i) => `f${i}`);
  const meta = { name: "one.txt", mime: "text/plain", size: 4 };
  const files = Object.fromEntries(ids.map((id) => [id, meta]));
  const page = { text: ids.map((id) => `![](file:${id})`).join("\n"), ink: {}, files };
  for (const id of ids) desk.book.files.keep({ id, ...meta, data: btoa(id) });
  desk.write(page);
  const bytes = Object.fromEntries(ids.map((id) => [id, btoa(id)]));
  expect(desk.last.bytes).toEqual(bytes);
  desk.save(desk.last, 6);
  desk.write(words(""));
  expect(desk.last.bytes).toBeUndefined();
  desk.save(desk.last, 7);
  desk.write(page);
  expect(desk.last.bytes).toEqual(bytes);
  // Request an attachment this view has not shown before the notebook releases it.
  const far = { ...words("![](file:far)"), files: { far: meta } };
  const other = new Desk(far);
  other.write(words(""));
  expect(other.sent.slice(-2).map((message) => message.type)).toEqual(["getFile", "edit"]);
  other.say({ type: "file", id: "far", ...meta, data: btoa("far") });
  other.save(other.last, 6);
  other.write(far);
  expect(other.last.bytes).toEqual({ far: btoa("far") });
  const { epoch, leaf, seq } = other.last;
  other.say({ type: "saved", epoch, leaf, seq, rev: 7, lost: true, body: words("") });
  expect([other.lost, other.changed]).toEqual([[LEAF], [LEAF]]);
});

test("a view that goes says when everything is saved, also what a file still had to bring", async () => {
  const desk = new Desk();
  const read = Promise.withResolvers<void>();
  const work = desk.book.transfer(read.promise.then(() => desk.write(words("attached"))));
  desk.write(words("kept"), DAY);
  desk.book.close();
  expect(desk.sent.at(-1)!.type).toBe("close");
  const settled = jest.fn();
  desk.book.afterSaves(settled);
  desk.save(desk.last, 6);
  expect(settled).not.toHaveBeenCalled();
  read.resolve();
  await work;
  expect(desk.last.change.text!.insert).toBe("attached");
  expect(settled).not.toHaveBeenCalled();
  desk.save(desk.last, 6);
  expect(settled).toHaveBeenCalledTimes(1);
});

test("a page that is not here cannot be written on, and a lost question is asked again", async () => {
  const desk = new Desk();
  const { book } = desk;
  const asked = (type: "week" | "getLeaf") => desk.all(type).length;
  expect(book.has(DAY)).toBe(false);
  expect(asked("week")).toBe(1);
  desk.open("two", [entry("ideas"), entry("far")]);
  expect(asked("week")).toBe(2);
  const [day, page] = [book.read(DAY), book.read("page:far")];
  desk.say({ type: "week", monday: MONDAY, leaves: [], deferred: [DAY] });
  expect(book.has("day:2026-12-16")).toBe(true);
  expect(book.has(DAY)).toBe(false);
  expect(asked("getLeaf")).toBe(2);
  desk.say({ type: "leaf", leaf: DAY, rev: 2, body: words("Roof") });
  expect(await day).toBe(true);
  expect(book.body(DAY).text).toBe("Roof");
  desk.say({ type: "pages", epoch: "two", rev: 2, categories: [], pages: [entry("ideas")] });
  desk.say({ type: "leaf", leaf: "page:far", rev: 1, body: words("removed") });
  expect(await page).toBe(false);
  expect(book.isLoaded("page:far")).toBe(false);
});

test("a page keeps the ink and the attachments that it shows, and undo keeps the others", () => {
  const file = { name: "studio.svg", mime: "image/svg+xml", size: 340 };
  const strokes = [{ id: 7, width: 3, points: [200, 400, 128] }];
  const lines = [
    { kind: "text", text: "East wall" },
    { kind: "ink", text: "d1" },
    { kind: "file", text: "studio" },
  ] as const;
  const inks = { d1: { height: 200, strokes }, "file:studio": { height: 600, strokes } };
  const page = canonicalPage(lines, inks, { studio: file });
  expect(page).toEqual({ lines, inks, files: { studio: file } });
  const less = canonicalPage(lines.slice(0, 1), page.inks, page.files);
  expect([less.inks, less.files]).toEqual([{}, {}]);
  expect(page).toEqual({ lines, inks, files: { studio: file } });
});
