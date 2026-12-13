import { expect, test } from "bun:test";
import { MOST_FILE_BYTES } from "@notes/contract";
import { base64ToBytes, bytesToBase64, prepareBrowserFile } from "./attachments";

test("binary attachments keep every byte across the native bridge", async () => {
  const bytes = Uint8Array.from({ length: MOST_FILE_BYTES }, (_, i) => i);
  const file = new File([bytes], "sample.bin");
  const attachment = await prepareBrowserFile(file);
  expect(attachment.synced).toBe(true);
  expect(attachment.data).toBe(Buffer.from(bytes).toString("base64"));
  expect(base64ToBytes(attachment.data)).toEqual(bytes);
  const larger = await prepareBrowserFile(new File([bytes, "x"], file.name));
  expect(larger.synced).toBe(false);
  expect(larger.data).toBe("");
});

test("Markdown exports use padded base64 of the complete UTF-8 text", () => {
  const text = "# Σημείωση\n\n🥐 茶";
  expect(bytesToBase64(new TextEncoder().encode(text))).toBe(Buffer.from(text).toString("base64"));
});
