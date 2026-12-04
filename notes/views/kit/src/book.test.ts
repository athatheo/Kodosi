import { expect, test } from "bun:test";
import { type LeafState, MOST_FRAME_BYTES, type PageEntry, type ToNotes } from "@notes/contract";
import { Book } from "./book";

const DAY = "day:2026-11-28";

function opened(sent: ToNotes[], leaves: LeafState[] = []): Book {
  const book = new Book((message) => sent.push(message), {
    listed() {},
    changed() {},
    arrived() {},
    full() {},
    room() {},
    held() {},
  });
  book.open("2026-11-28");
  book.take({
    type: "book",
    to: book.view,
    rev: 1,
    pages: [],
    suggestions: [],
    leaves,
    full: false,
    reach: "synced",
    unsent: false,
  });
  return book;
}

function of<T extends ToNotes["type"]>(sent: ToNotes[], type: T): Extract<ToNotes, { type: T }>[] {
  return sent.filter((message): message is Extract<ToNotes, { type: T }> => message.type === type);
}

test("an edit too long for one message is refused once, and what comes after it goes out", () => {
  const sent: ToNotes[] = [];
  const book = opened(sent);

  expect(book.edited(DAY, "Finish the total", {}, false)).toBe(true);
  expect(book.edited(DAY, "x".repeat(MOST_FRAME_BYTES), {}, false)).toBe(false);
  expect(book.body(DAY).text).toBe("Finish the total");
  expect(book.edited(DAY, "Finish the total\n[ ] Ask Leo", {}, false)).toBe(true);
  book.flush(DAY);
  expect(of(sent, "edit")).toEqual([
    expect.objectContaining({ text: "Finish the total\n[ ] Ask Leo" }),
  ]);
  book.close();
});

test("a view back in sight is written on at once, against what it had, after its last edit landed", () => {
  const sent: ToNotes[] = [];
  const book = opened(sent, [{ leaf: DAY, rev: 3, body: { text: "Finish the total", ink: {} } }]);
  book.edited(DAY, "Finish the total\n[ ] Ask Leo", {}, false);
  book.close();
  const [last] = of(sent, "edit");
  expect(last).toMatchObject({ base: 3, text: "Finish the total\n[ ] Ask Leo" });
  book.take({ type: "saved", to: book.view, leaf: DAY, seq: last?.seq ?? 0, rev: 4 });

  book.open("2026-11-28");
  expect(book.has(DAY)).toBe(true);
  expect(book.body(DAY).text).toBe("Finish the total\n[ ] Ask Leo");
  book.edited(DAY, "Finish the total\n[x] Ask Leo", {}, false);
  book.flush(DAY);
  expect(of(sent, "edit").at(-1)).toMatchObject({ base: 4, text: "Finish the total\n[x] Ask Leo" });
  book.close();
});

test("a name typed on a page goes out once, against the list it changed, and stays until the notebook joins both", () => {
  const sent: ToNotes[] = [];
  const book = opened(sent);
  const plan = (name: string): PageEntry => ({ id: "plan", name, kind: "notes" });
  book.list([plan("")]);
  book.take({ type: "pages", rev: 2, pages: [plan("")] });
  book.list([plan("La")], true);
  book.list([plan("Launch")], true);
  expect(of(sent, "pages")).toHaveLength(1);

  const others: PageEntry[] = [plan(""), { id: "ideas", name: "Ideas", kind: "notes" }];
  book.take({ type: "pages", rev: 3, pages: others });
  expect(of(sent, "pages").at(-1)).toEqual({
    type: "pages",
    view: book.view,
    base: 2,
    pages: [plan("Launch")],
  });
  expect(book.pages).toEqual([plan("Launch")]);
  const joined = [plan("Launch"), ...others.slice(1)];
  book.take({ type: "pages", rev: 4, pages: joined });
  expect(book.pages).toEqual(joined);
  book.close();
  expect(of(sent, "pages")).toHaveLength(2);
});
