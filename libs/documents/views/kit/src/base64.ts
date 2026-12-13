const BASE64_STEP = 0x8000;

export function base64Of(frame: Uint8Array): string {
  if (typeof frame.toBase64 === "function") return frame.toBase64();
  let text = "";
  for (let at = 0; at < frame.length; at += BASE64_STEP) {
    text += String.fromCharCode(...frame.subarray(at, at + BASE64_STEP));
  }
  return btoa(text);
}

export function bytesOf(data: string): Uint8Array<ArrayBuffer> {
  if (typeof Uint8Array.fromBase64 === "function") return Uint8Array.fromBase64(data);
  const text = atob(data);
  const bytes = new Uint8Array(text.length);
  for (let at = 0; at < text.length; at++) bytes[at] = text.charCodeAt(at);
  return bytes;
}
