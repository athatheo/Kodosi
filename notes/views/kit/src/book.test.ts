import { expect, test } from "bun:test";
import { MOST_FRAME_BYTES, type ToNotes } from "@notes/contract";
import { Book } from "./book";

const DAY = "day:2026-11-28";

test("an edit too long for one message is refused once, and what comes after it goes out", () => {
  const sent: ToNotes[] = [];
  const book = new Book((message) => sent.push(message), {
    listed() {},
    changed() {},
    arrived() {},
    full() {},
    room() {},
  });
  book.open("2026-11-28");
  book.take({
    type: "book",
    to: book.view,
    rev: 1,
    pages: [],
    suggestions: [],
    leaves: [],
    full: false,
  });

  expect(book.edited(DAY, "Finish the total", {}, false)).toBe(true);
  expect(book.edited(DAY, "x".repeat(MOST_FRAME_BYTES), {}, false)).toBe(false);
  expect(book.body(DAY).text).toBe("Finish the total");
  expect(book.edited(DAY, "Finish the total\n[ ] Ask Leo", {}, false)).toBe(true);
  book.flush(DAY);
  expect(sent.filter((message) => message.type === "edit")).toEqual([
    expect.objectContaining({ text: "Finish the total\n[ ] Ask Leo" }),
  ]);
  book.close();
});
