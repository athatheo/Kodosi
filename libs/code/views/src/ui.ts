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
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", icons[name]);
  svg.append(path);
  node.replaceChildren(svg);
  return node;
}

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
  node: "Node.js 20 or newer and npm are required.",
  install: "The tools could not be installed.",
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
