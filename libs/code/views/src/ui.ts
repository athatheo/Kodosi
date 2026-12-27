import { icons } from "./generated/icons";
import { say, type Word } from "./words";

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") {
  const node = document.createElement(tag);
  node.className = cls;
  node.textContent = text;
  return node;
}
export function button(text: string, fn: () => void, cls = "") {
  const node = el("button", cls, text);
  node.type = "button";
  node.addEventListener("click", fn);
  return node;
}
export function action(label: Word, fn: () => void, cls = "") {
  return button(say(label), fn, cls);
}
export function icon(name: keyof typeof icons, label: Word, fn: () => void) {
  const node = action(label, fn, "icon");
  node.title = say(label);
  node.setAttribute("aria-label", say(label));
  node.replaceChildren(glyph(name));
  return node;
}

export function glyph(name: keyof typeof icons) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", icons[name]);
  svg.append(path);
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("symbol");
  return svg;
}

const tints = {
  source: "var(--source-blue)",
  script: "var(--script)",
  config: "var(--config)",
  doc: "var(--document)",
  test: "var(--ready)",
  plain: "var(--ink-soft)",
};
function kind(path: string): keyof typeof tints {
  if (/(^|[.\/_-])(spec|test|tests)[.\/_-]/i.test(path)) return "test";
  if (/\.(md|mdx|txt|rst|pdf)$/i.test(path)) return "doc";
  if (/\.(json|toml|xml|ya?ml|env|ini|lock)$/i.test(path)) return "config";
  if (/\.(sh|bash|js|mjs|jsx|py|rb|swift|rs|kt)$/i.test(path)) return "script";
  return /\.(ts|tsx|mts|c|h|hh|cpp|hpp|cc|go|cs|java|qml|css|html|vue)$/i.test(path)
    ? "source"
    : "plain";
}
export function sheet(path: string) {
  const symbol = glyph("file");
  symbol.style.color = tints[kind(path)];
  return symbol;
}

// Only the three Kodosi symbols used by the virtual tree enter its shadow root.
export const treeAppearance = {
  icons: {
    set: "none" as const,
    folder: { open: "k-folderOpen", closed: "k-folder" },
    remap: { "file-tree-icon-file": "k-file" },
    spriteSheet:
      '<svg width="0" height="0" aria-hidden="true">' +
      (["folder", "folderOpen", "file"] as const)
        .map(
          (name) =>
            `<symbol id="k-${name}" viewBox="0 0 24 24"><path fill="currentColor" d="${icons[name]}"/></symbol>`,
        )
        .join("") +
      "</svg>",
  },
  getRowAttributes: (row: { path: string; kind: string }) => ({
    "data-kind": row.kind === "file" ? kind(row.path) : "directory",
  }),
  unsafeCSS: `
    [data-item-section="spacing-item"]{opacity:.6}
    [data-item-section="spacing-item"] + [data-item-section="spacing-item"]{margin-left:7px}
    [data-kind="directory"] [data-item-section="icon"] svg{color:var(--folder)}
    [data-kind="directory"] [data-item-section="content"]{font-weight:500}
    ${Object.entries(tints)
      .map(
        ([name, value]) =>
          `[data-kind="${name}"] [data-item-section="icon"] svg{color:${value}!important}`,
      )
      .join("")}
    [data-item-selected="true"] {box-shadow:inset 3px 0 var(--trees-accent),0 1px 3px #0001}
    [data-item-git-status] > [data-item-section="content"]{color:var(--ink)}
    [data-item-git-status] [data-item-section="git"]>span{font-size:0;width:5px;height:5px;border-radius:50%;background:currentColor}
  `,
};

export const panel = document.querySelector("dialog")!;
export function modal(title: Word, children: HTMLElement[], buttons: HTMLButtonElement[] = []) {
  panel.close();
  const top = el("div", "row");
  top.append(
    el("strong", "grow", say(title)),
    icon("close", "Close", () => panel.close()),
  );
  panel.replaceChildren(top, ...children);
  if (buttons.length) {
    const actions = el("div", "actions");
    actions.append(...buttons);
    panel.append(actions);
  }
  panel.showModal();
}
panel.addEventListener("click", (event) => {
  if (event.target !== panel) return;
  const r = panel.getBoundingClientRect();
  if (
    event.clientX < r.left ||
    event.clientX > r.right ||
    event.clientY < r.top ||
    event.clientY > r.bottom
  )
    panel.close();
});

const failures: Record<string, Word> = {
  committing: "Committing changes…",
  missing: "The file is missing.",
  changed: "The repository changed. Refresh and try again.",
  tooLarge: "This file is too large to open.",
  binary: "This is a binary file.",
  git: "Git could not finish this action.",
  conflict: "Resolve conflicts before committing.",
  offline: "The connection was lost. Check the result before trying again.",
  busy: "This action took too long. Try again.",
  noServer: "No language server is installed for this file.",
  unsupported: "This action is unavailable.",
};
export function explain(error: unknown): Word {
  return (error instanceof Error && failures[error.message]) || "Could not complete the action.";
}
const notice = document.querySelector<HTMLElement>("#notice")!;
export function report(message?: Word, ...buttons: HTMLButtonElement[]) {
  notice.hidden = !message;
  const clear = () => {
    notice.hidden = true;
  };
  notice.replaceChildren(
    el("span", "grow", message ? say(message) : ""),
    ...buttons,
    icon("close", "Close", clear),
  );
}
export function attempt(job: () => Promise<unknown>) {
  return () => void job().catch((error) => report(explain(error)));
}
export const nameOf = (path: string) => path.split("/").at(-1) ?? path;
