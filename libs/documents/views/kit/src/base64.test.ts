import { expect, test } from "bun:test";
import { base64Of, bytesOf } from "./base64";

test("the native bridge transfers only the frame, including partial base64 groups", () => {
  const source = Uint8Array.from({ length: 65540 }, (_, i) => i);
  for (const size of [0, 1, 2, 3, 32767, 32768, 32769, 65537]) {
    const frame = source.subarray(2, 2 + size);
    const encoded = Buffer.from(frame).toString("base64");
    expect(base64Of(frame)).toBe(encoded);
    expect(bytesOf(encoded)).toEqual(frame);
  }
  expect(() => bytesOf("bad!")).toThrow();
});
