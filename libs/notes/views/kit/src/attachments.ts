import { type FileMeta, MOST_FILE_BYTES } from "@notes/contract";
import { say } from "@notes/words";
import { button, composingKey, icon, label, make } from "./dom";

export interface PickedFile {
  readonly name: string;
  readonly mime: string;
  readonly size: number;
  readonly data?: string | undefined;
  readonly localPath?: string | undefined;
}

export interface PreparedAttachment {
  readonly id: string;
  readonly meta: FileMeta;
  readonly data: string;
  readonly synced: boolean;
}

const IMAGE_TARGET_BYTES = Math.min(20 * 1024, MOST_FILE_BYTES);

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function isImageMime(mime: string, name: string): boolean {
  if (mime.startsWith("image/")) return true;
  return /\.(png|jpe?g|webp|gif|heic|bmp|avif)$/i.test(name);
}

export function fileBadge(mime: string, name: string): string {
  const ext = name.includes(".") ? name.split(".").pop()?.toUpperCase().slice(0, 4) : "";
  if (ext) return ext;
  if (mime.includes("pdf")) return "PDF";
  if (mime.startsWith("image/")) return "IMG";
  if (mime.startsWith("text/")) return "TXT";
  return "FILE";
}

export function bytesToBase64(bytes: Uint8Array): string {
  if (typeof bytes.toBase64 === "function") return bytes.toBase64();
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    const slice = bytes.subarray(i, i + chunk);
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

export function base64ToBytes(base64: string): Uint8Array<ArrayBuffer> {
  if (typeof Uint8Array.fromBase64 === "function") return Uint8Array.fromBase64(base64);
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

async function compressImageBlob(
  blob: Blob,
): Promise<{ mime: string; data: string; size: number } | undefined> {
  let bitmap: ImageBitmap | undefined;
  try {
    bitmap = await createImageBitmap(blob);
  } catch {
    return undefined;
  }
  const widths = [1080, 820, 600, 420];
  const formats: readonly [string, readonly number[]][] = [
    ["image/webp", [0.8, 0.65, 0.5]],
    ["image/jpeg", [0.78, 0.62, 0.45]],
  ];
  try {
    for (const maxDim of widths) {
      const scale = Math.min(1, maxDim / Math.max(bitmap.width, bitmap.height));
      const w = Math.max(1, Math.round(bitmap.width * scale));
      const h = Math.max(1, Math.round(bitmap.height * scale));
      const canvas = document.createElement("canvas");
      canvas.width = w;
      canvas.height = h;
      const ctx = canvas.getContext("2d");
      if (!ctx) return undefined;
      ctx.drawImage(bitmap, 0, 0, w, h);
      for (const [mime, qualities] of formats) {
        for (const quality of qualities) {
          const encoded = await new Promise<Blob | null>((resolve) =>
            canvas.toBlob((out) => resolve(out), mime, quality),
          );
          if (!encoded || encoded.type !== mime) continue;
          if (encoded.size <= IMAGE_TARGET_BYTES) {
            const buf = new Uint8Array(await encoded.arrayBuffer());
            return { mime, data: bytesToBase64(buf), size: buf.length };
          }
        }
      }
    }
    return undefined;
  } finally {
    bitmap.close();
  }
}

export async function prepareAttachment(file: File | PickedFile): Promise<PreparedAttachment> {
  const id = crypto.randomUUID().slice(0, 10);
  const picked = "mime" in file;
  const mime = (picked ? file.mime : file.type) || "application/octet-stream";
  const meta: FileMeta = {
    name: file.name,
    mime,
    size: file.size,
    ...(picked && file.localPath ? { localPath: file.localPath } : {}),
  };
  if (picked && !file.data) return { id, meta, data: "", synced: false };
  if (file.size > IMAGE_TARGET_BYTES && isImageMime(mime, file.name)) {
    const blob = picked ? new Blob([base64ToBytes(file.data!)], { type: mime }) : file;
    const compressed = await compressImageBlob(blob);
    if (compressed) {
      return {
        id,
        meta: { ...meta, mime: compressed.mime, size: compressed.size },
        data: compressed.data,
        synced: true,
      };
    }
  }
  if (file.size > MOST_FILE_BYTES) return { id, meta, data: "", synced: false };
  const data = picked ? file.data! : bytesToBase64(new Uint8Array(await file.arrayBuffer()));
  return { id, meta, data, synced: true };
}

export function showLightbox(name: string, src: string, onSave: () => void): void {
  const backdrop = make("div", "lightbox");
  backdrop.setAttribute("role", "dialog");
  backdrop.setAttribute("aria-label", name);

  const bar = make("div", "lightbox-bar");
  const title = make("span", "lightbox-title", name);
  const save = button("lightbox-btn");
  save.append(icon("download"));
  label(save, say("Save file"));
  save.addEventListener("click", (e) => {
    e.stopPropagation();
    onSave();
  });
  const close = button("lightbox-btn");
  close.append(icon("close"));
  label(close, say("Close"));

  const dismiss = () => {
    document.removeEventListener("keydown", onKey);
    backdrop.remove();
  };
  const onKey = (e: KeyboardEvent) => {
    if (!composingKey(e) && e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      dismiss();
    }
  };
  close.addEventListener("click", dismiss);
  backdrop.addEventListener("click", (e) => {
    if (e.target === backdrop) dismiss();
  });
  document.addEventListener("keydown", onKey);

  const img = document.createElement("img");
  img.className = "lightbox-img";
  img.src = src;
  img.alt = name;

  bar.append(title, save, close);
  backdrop.append(bar, img);
  document.body.append(backdrop);
}
