import { expect, test } from "bun:test";
import { gunzipSync, gzipSync } from "node:zlib";
import { decodeFrame, encodeAssetRequest, encodeMessage } from "./frame";

test("large edits use gzip and damaged input rejects without leaking stream errors", async () => {
  const message = { type: "change", seq: 1, base: 0, body: "資料".repeat(4096) } as const;
  const frame = await encodeMessage(message);
  expect(frame[0]).toBe(1);
  expect(JSON.parse(gunzipSync(frame.subarray(1)).toString())).toEqual(message);

  const reply = {
    type: "changed",
    seq: 1,
    author: "Pat",
    client: "a",
    rev: 1,
    body: message.body,
  } as const;
  const incoming = Buffer.concat([Buffer.of(1), gzipSync(JSON.stringify(reply))]);
  await expect(decodeFrame(incoming.subarray(0, -5))).rejects.toThrow();
  await expect(decodeFrame(Uint8Array.of(1, 2, 3))).rejects.toThrow();
  expect(await decodeFrame(incoming)).toEqual({ kind: "message", message: reply });
});

test("empty assets need a complete hash", async () => {
  const hash = "01af".repeat(16);
  const frame = encodeAssetRequest(hash);
  await expect(decodeFrame(frame.subarray(0, -1))).rejects.toThrow();
  expect(await decodeFrame(frame)).toEqual({ kind: "asset", hash, bytes: new Uint8Array() });
});

test("an invalid asset identifier cannot request a different hash", () => {
  for (const hash of ["01", "gg".repeat(32), "a".repeat(65)]) {
    expect(() => encodeAssetRequest(hash)).toThrow();
  }
});

test("corrupt UTF-8 cannot turn into a different edit", async () => {
  const damaged = Uint8Array.of(0x22, 0xff, 0x22);
  for (const frame of [Uint8Array.of(0, ...damaged), Uint8Array.of(1, ...gzipSync(damaged))]) {
    await expect(decodeFrame(frame)).rejects.toThrow();
  }
});
