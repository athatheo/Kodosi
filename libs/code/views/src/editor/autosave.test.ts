import { expect, test } from "bun:test";
import { Autosave, type Written } from "./autosave";

// An editor and a host under the test's control. Each write waits for the
// test to answer it.
function desk() {
  const state = { text: "one" as string | undefined, writes: [] as string[] };
  let started!: () => void;
  const secondWrite = new Promise<void>((resolve) => {
    started = resolve;
  });
  let answer: (result: Written | Error) => void = () => {};
  const autosave = new Autosave(
    () => state.text,
    (text) => {
      state.writes.push(text);
      if (state.writes.length === 2) started();
      return new Promise<Written>((accept, reject) => {
        answer = (result) => (result instanceof Error ? reject(result) : accept(result));
      });
    },
    () => {},
  );
  const type = (text: string) => {
    state.text = text;
    autosave.edited();
  };
  return {
    state,
    autosave,
    type,
    secondWrite,
    answer: (result: Written | Error) => answer(result),
  };
}

// A key during a write must not count as written with it: nothing else holds
// that key.
test("keys typed while a write runs go with the next write", async () => {
  const { state, autosave, type, answer } = desk();
  type("one a");
  const first = autosave.save();
  type("one ab");
  answer("written");
  expect(await first).toBe("written");
  expect(autosave.typed).toBe(true);
  const second = autosave.save();
  answer("written");
  await second;
  expect(state.writes).toEqual(["one a", "one ab"]);
  expect(autosave.typed).toBe(false);
});

test("a write that cannot be done keeps the keys owed, and so does a failed one", async () => {
  const { autosave, type, answer } = desk();
  type("one a");
  const waiting = autosave.settle();
  answer("kept");
  expect(await waiting).toBe(false);
  expect([autosave.typed, autosave.failed]).toEqual([true, false]);
  const failing = autosave.flush();
  answer(Error("no room"));
  expect(await failing).toBe(false);
  expect([autosave.typed, autosave.failed]).toEqual([true, true]);
  autosave.forget();
});

// The save shortcut says "Saved" only for "written".
test("the disk winning is not reported as written, also to a save that waited behind it", async () => {
  const { state, autosave, type, answer } = desk();
  type("one a");
  const first = autosave.save();
  const behind = autosave.save();
  answer("lost");
  expect([await first, await behind]).toEqual(["lost", "lost"]);
  expect(autosave.typed).toBe(false);
  expect(state.writes).toEqual(["one a"]);
});

test("leaving writes what is typed during the last write as well", async () => {
  const { state, autosave, type, answer, secondWrite } = desk();
  type("one a");
  const leaving = autosave.flush();
  type("one ab");
  answer("written");
  await secondWrite;
  answer("written");
  expect(await leaving).toBe(true);
  expect(state.writes).toEqual(["one a", "one ab"]);
});

test("close waits for the save shortcut to finish the last edit", async () => {
  const { state, autosave, type, answer, secondWrite } = desk();
  type("a");
  const closing = autosave.flush();
  type("ab");
  const shortcut = autosave.save();
  answer("written");
  await secondWrite;
  answer("failed");
  expect(await shortcut).toBe("failed");
  expect(await closing).toBe(false);
  expect(state.writes).toEqual(["a", "ab"]);
  autosave.forget();
});

test("two callers share the same refusal", async () => {
  const { state, autosave, type, answer } = desk();
  type("a");
  const save = autosave.save();
  const close = autosave.flush();
  answer("kept");
  expect(await save).toBe("kept");
  expect(await close).toBe(false);
  expect(state.writes).toEqual(["a"]);
  autosave.forget();
});

test("a key during the write before a file gives way keeps the file", async () => {
  const { autosave, type, answer } = desk();
  type("one a");
  const leaving = autosave.settle();
  type("one ab");
  answer("written");
  expect(await leaving).toBe(false);
  autosave.forget();
});

// The editor is built again when lines wrap. Its text is out of reach for
// that moment.
test("keys stay owed while there is no editor to take them from", async () => {
  const { state, autosave, type, answer } = desk();
  type("one a");
  state.text = undefined;
  expect(await autosave.save()).toBe("kept");
  expect(autosave.typed).toBe(true);
  expect(state.writes).toEqual([]);
  state.text = "one a";
  const again = autosave.save();
  answer("written");
  expect(await again).toBe("written");
  expect(state.writes).toEqual(["one a"]);
});
