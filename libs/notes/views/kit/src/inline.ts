import { button } from "./dom";

export interface InlineHooks {
  onLink(url: string): void;
}

const TOKEN =
  /(\*\*[^*\n]+?\*\*|~~[^~\n]+?~~|`[^`\n]+`|\*[^*\n]+?\*|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|https?:\/\/[^\s<>()]+)/g;

function appendHighlighted(parent: Node, text: string, query: string): void {
  if (!query) {
    parent.appendChild(document.createTextNode(text));
    return;
  }
  const lower = text.toLowerCase();
  const needle = query.toLowerCase();
  let at = 0;
  while (at < text.length) {
    const found = lower.indexOf(needle, at);
    if (found < 0) {
      parent.appendChild(document.createTextNode(text.slice(at)));
      break;
    }
    if (found > at) parent.appendChild(document.createTextNode(text.slice(at, found)));
    const mark = document.createElement("mark");
    mark.className = "match";
    mark.textContent = text.slice(found, found + needle.length);
    parent.appendChild(mark);
    at = found + needle.length;
  }
}

/** Builds Trusted-Types-safe rich inline DOM nodes for a read-only preview line. */
export function renderInline(text: string, hooks: InlineHooks, query = ""): DocumentFragment {
  const frag = document.createDocumentFragment();
  if (!text) {
    frag.appendChild(document.createElement("br"));
    return frag;
  }
  let last = 0;
  TOKEN.lastIndex = 0;
  for (const match of text.matchAll(TOKEN)) {
    const start = match.index ?? 0;
    const raw = match[0];
    if (start > last) appendHighlighted(frag, text.slice(last, start), query);
    if (raw.startsWith("**") && raw.endsWith("**") && raw.length > 4) {
      const strong = document.createElement("strong");
      appendHighlighted(strong, raw.slice(2, -2), query);
      frag.appendChild(strong);
    } else if (raw.startsWith("~~") && raw.endsWith("~~") && raw.length > 4) {
      const del = document.createElement("del");
      appendHighlighted(del, raw.slice(2, -2), query);
      frag.appendChild(del);
    } else if (raw.startsWith("`") && raw.endsWith("`") && raw.length > 2) {
      const code = document.createElement("code");
      code.className = "md-code";
      appendHighlighted(code, raw.slice(1, -1), query);
      frag.appendChild(code);
    } else if (raw.startsWith("*") && raw.endsWith("*") && raw.length > 2) {
      const em = document.createElement("em");
      appendHighlighted(em, raw.slice(1, -1), query);
      frag.appendChild(em);
    } else if (raw.startsWith("[")) {
      const splitAt = raw.indexOf("](");
      const label = raw.slice(1, splitAt);
      const url = raw.slice(splitAt + 2, -1);
      const link = button("md-link");
      appendHighlighted(link, label, query);
      link.title = url;
      link.addEventListener("mousedown", (e) => e.preventDefault());
      link.addEventListener("click", (e) => {
        e.stopPropagation();
        hooks.onLink(url);
      });
      frag.appendChild(link);
    } else if (raw.startsWith("http://") || raw.startsWith("https://")) {
      const link = button("md-link");
      appendHighlighted(link, raw, query);
      link.title = raw;
      link.addEventListener("mousedown", (e) => e.preventDefault());
      link.addEventListener("click", (e) => {
        e.stopPropagation();
        hooks.onLink(raw);
      });
      frag.appendChild(link);
    }
    last = start + raw.length;
  }
  if (last < text.length) appendHighlighted(frag, text.slice(last), query);
  return frag;
}
