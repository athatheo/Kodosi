import type { EditorView } from "@tiptap/pm/view";

const IN_PAGE = new Set(["javascript:", "data:", "blob:", "vbscript:", "about:"]);

export function followLink(address: string): void {
  if (!passesOn(address)) return;
  const link = document.createElement("a");
  link.href = address;
  link.target = "_blank";
  link.rel = "noopener";
  link.click();
}

export function passesOn(address: string): boolean {
  if (!URL.canParse(address)) return false;
  const url = new URL(address);
  return !IN_PAGE.has(url.protocol) && url.origin !== globalThis.location?.origin;
}

export function opensLink(
  keys: Pick<MouseEvent, "metaKey" | "ctrlKey">,
  editing: boolean,
  touch = globalThis.matchMedia?.("(pointer: coarse)").matches === true,
): boolean {
  return !editing || touch || keys.metaKey || keys.ctrlKey;
}

export function clickedLink(view: EditorView, event: MouseEvent) {
  if (!opensLink(event, view.editable) || !(event.target instanceof Element)) return;
  const link = event.target.closest("a[data-link]");
  if (!link || !view.dom.contains(link)) return;
  // At the first glyph the caret can belong to the preceding text or link.
  // Read the mark on the text inside the anchor that was actually clicked.
  const start = view.posAtDOM(link, 0, 1);
  return view.state.doc.nodeAt(start)?.marks.find((mark) => mark.type.name === "link");
}
