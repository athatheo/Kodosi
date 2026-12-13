// Only codes this tab submitted are shown, so a URL cannot show one while another device links.
const KEY = "kodosi.code";
const FRESH_MS = 15 * 60 * 1000;
const SHAPE = /^[A-Za-z0-9]{4}-?[A-Za-z0-9]{4}$/;

function shaped(code: string | null | undefined): string | null {
  const trimmed = code?.trim() ?? "";
  if (!SHAPE.test(trimmed)) return null;
  const letters = trimmed.toUpperCase();
  return letters.includes("-") ? letters : `${letters.slice(0, 4)}-${letters.slice(4)}`;
}

export function codeFromApp(): string | null {
  try {
    return shaped(decodeURIComponent(location.hash.slice(1)));
  } catch {
    return null;
  }
}

export function keepCode(code: string | null | undefined) {
  const kept = shaped(code);
  if (!kept) return dropCode();
  try {
    sessionStorage.setItem(KEY, JSON.stringify({ code: kept, t: Date.now() }));
  } catch {}
}

export function heldCode(): string | null {
  try {
    const stored = JSON.parse(sessionStorage.getItem(KEY) ?? "null") as {
      code?: string;
      t?: number;
    } | null;
    if (typeof stored?.t !== "number" || typeof stored.code !== "string") return null;
    const age = Date.now() - stored.t;
    if (age >= 0 && age < FRESH_MS) return shaped(stored.code);
  } catch {}
  return null;
}

export function dropCode() {
  try {
    sessionStorage.removeItem(KEY);
  } catch {}
}
