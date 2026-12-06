import { expect, jest, test } from "bun:test";
import type { ToNotes } from "@notes/contract";
import { Book } from "./book";

test("continuous typing saves a revision and keeps the edits made before its acknowledgement", () => {
  jest.useFakeTimers();
  try {
    const sent: Extract<ToNotes, { type: "edit" }>[] = [];
    const ignore = () => {};
    const book = new Book(
      (frame) => {
        if (frame.type === "edit") sent.push(frame);
      },
      {
        listed: ignore,
        changed: ignore,
        arrived: ignore,
        full: ignore,
        room: ignore,
        held: ignore,
        fileLoaded: ignore,
        searched: ignore,
      },
    );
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
