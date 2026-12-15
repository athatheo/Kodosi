import { expect, test } from "bun:test";
import { MOST_FILE_BYTES } from "@notes/contract";
import { base64ToBytes, bytesToBase64, prepareAttachment } from "./attachments";

test("binary attachments keep every byte across the native bridge", async () => {
  const bytes = Uint8Array.from({ length: MOST_FILE_BYTES }, (_, i) => i);
  const file = new File([bytes], "sample.bin");
  const attachment = await prepareAttachment(file);
  expect(attachment.synced).toBe(true);
  expect(attachment.data).toBe(Buffer.from(bytes).toString("base64"));
  expect(base64ToBytes(attachment.data)).toEqual(bytes);
  const larger = await prepareAttachment(new File([bytes, "x"], file.name));
  expect(larger.synced).toBe(false);
  expect(larger.data).toBe("");
});

test("a native file without bytes stays local", async () => {
  const localPath = "/reports/notes.txt";
  const file = { name: "notes.txt", mime: "text/plain", size: 3, localPath };
  const local = await prepareAttachment(file);
  expect(local.synced).toBe(false);
  expect(local.meta.localPath).toBe(localPath);
  const copied = await prepareAttachment({ ...file, data: btoa("abc") });
  expect(copied.synced).toBe(true);
  expect(atob(copied.data)).toBe("abc");
});

test("Markdown exports use padded base64 of the complete UTF-8 text", () => {
  const text = "# Σημείωση\n\n🥐 茶";
  expect(bytesToBase64(new TextEncoder().encode(text))).toBe(Buffer.from(text).toString("base64"));
});
