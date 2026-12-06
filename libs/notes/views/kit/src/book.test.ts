import { expect, jest, test } from "bun:test";
import type { ToNotes } from "@notes/contract";
import { Book } from "./book";

function notebook(post: (frame: ToNotes) => void): Book {
  const ignore = () => {};
  return new Book(post, {
    listed: ignore,
    changed: ignore,
    arrived: ignore,
    full: ignore,
    room: ignore,
    held: ignore,
    fileLoaded: ignore,
    searched: ignore,
  });
}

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
      leaves: [{ leaf, rev: 3, body: { text: "Keep Saturday's writing", ink: {}, files: {} } }],
    });
    expect(book.has(leaf)).toBe(true);
    expect(book.body(leaf).text).toBe("Keep Saturday's writing");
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
      book.edited(leaf, words, {}, {}, false);
      jest.advanceTimersByTime(100);
    }
    expect(sent).toHaveLength(1);
    const first = sent[0];
    if (!first) throw new Error("No edit reached the notebook during typing.");
    expect(first.text.length).toBeLessThan(words.length);
    book.take({ type: "saved", to: book.view, leaf, seq: first.seq, rev: 2 });
    expect(sent).toHaveLength(2);
    expect(sent[1]).toMatchObject({ leaf, base: 2, text: words });
  } finally {
    jest.clearAllTimers();
    jest.useRealTimers();
  }
});
