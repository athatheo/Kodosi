import type { ToClient, ToDocument } from "@documents/contract";

const JSON_FRAME = 0;
const GZIP_FRAME = 1;
const ASSET_FRAME = 2;
const HASH_BYTES = 32;
const GZIP_FROM = 16 * 1024;
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });

type Frame =
  { kind: "message"; message: ToClient } | { kind: "asset"; hash: string; bytes: Uint8Array };

function hexOf(bytes: Uint8Array): string {
  if (typeof bytes.toHex === "function") return bytes.toHex();
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

async function transformed(bytes: Uint8Array, stream: GenericTransformStream): Promise<Uint8Array> {
  const writer = stream.writable.getWriter();
  // Drain while writing. A damaged input can reject both sides of the transform.
  const [result] = await Promise.all([
    new Response(stream.readable).arrayBuffer(),
    writer.write(bytes),
    writer.close(),
  ]);
  return new Uint8Array(result);
}

function prefixed(kind: number, body: Uint8Array): Uint8Array {
  const frame = new Uint8Array(body.length + 1);
  frame[0] = kind;
  frame.set(body, 1);
  return frame;
}

export async function encodeMessage(message: ToDocument): Promise<Uint8Array> {
  const json = encoder.encode(JSON.stringify(message));
  if (json.length < GZIP_FROM) return prefixed(JSON_FRAME, json);
  return prefixed(GZIP_FRAME, await transformed(json, new CompressionStream("gzip")));
}

export function encodeAssetRequest(hash: string): Uint8Array {
  if (hash.length !== 2 * HASH_BYTES || /[^0-9a-f]/.test(hash)) {
    throw new Error("The frame is not valid.");
  }
  const frame = new Uint8Array(1 + HASH_BYTES);
  frame[0] = ASSET_FRAME;
  const bytes = frame.subarray(1);
  if (typeof bytes.setFromHex === "function") bytes.setFromHex(hash);
  else {
    for (let index = 0; index < HASH_BYTES; index++) {
      bytes[index] = Number.parseInt(hash.slice(index * 2, index * 2 + 2), 16);
    }
  }
  return frame;
}

export async function decodeFrame(frame: Uint8Array): Promise<Frame> {
  const body = frame.subarray(1);
  switch (frame[0]) {
    case JSON_FRAME:
    case GZIP_FRAME: {
      const json =
        frame[0] === GZIP_FRAME ? await transformed(body, new DecompressionStream("gzip")) : body;
      return { kind: "message", message: JSON.parse(decoder.decode(json)) };
    }
    case ASSET_FRAME:
      if (body.length < HASH_BYTES) throw new Error("The frame is not valid.");
      return {
        kind: "asset",
        hash: hexOf(body.subarray(0, HASH_BYTES)),
        bytes: body.subarray(HASH_BYTES),
      };
    default:
      throw new Error("The frame is not valid.");
  }
}
