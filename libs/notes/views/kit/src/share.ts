import { say } from "@notes/words";
import { button, type IconName, icon, iconButton, make } from "./dom";

export interface ShareTarget {
  readonly id: string;
  readonly name: string;
  readonly subtitle?: string | undefined;
  readonly kind?: "dosi" | "session" | undefined;
  readonly state?: "working" | "waiting" | "done" | "idle" | undefined;
  readonly draftOnly?: boolean;
}

export interface SharePayload {
  readonly title: string;
  readonly text: string;
  readonly plainText: string;
  readonly immediate?: boolean | undefined;
  readonly ink?: string | undefined;
}

export function targetSection(
  heading: string,
  targets: readonly ShareTarget[],
  choose: (target: ShareTarget, immediate: boolean) => void,
  options: { draftOnly?: boolean; newSession?: (() => void) | undefined } = {},
): HTMLElement {
  const section = make("div", "pop-section");
  section.append(make("div", "pop-heading", heading));
  if (!targets.length && !options.newSession) {
    section.append(
      make(
        "p",
        "pop-empty",
        options.draftOnly
          ? say("Sign in to Kodosi on this device and a computer to use agent chats.")
          : say("No open sessions right now."),
      ),
    );
    return section;
  }

  const list = make("div", "target-list");
  for (const target of targets) {
    const row = make("div", "target-row");
    const main = button("target-main");
    const badge = make("span", "target-badge");
    const dosi = target.kind === "dosi";
    badge.classList.toggle("dosi", dosi);
    badge.append(icon(dosi ? "dosi" : "terminal"));
    const info = make("span", "target-info");
    info.append(make("span", "target-name", target.name));
    if (target.subtitle) info.append(make("span", "target-sub", target.subtitle));
    main.append(badge, info);
    if (target.state && target.state !== "idle")
      main.append(make("span", `target-dot ${target.state}`));
    main.addEventListener("click", () => choose(target, false));

    row.append(main);
    if (options.draftOnly || target.draftOnly) main.append(icon("after"));
    else {
      const send = iconButton(
        "target-now",
        "send",
        say("Send now to {name}", { name: target.name }),
      );
      send.addEventListener("click", () => choose(target, true));
      row.append(send);
    }
    list.append(row);
  }
  if (options.newSession) {
    const start = button("target-main new-session");
    const badge = make("span", "target-badge");
    badge.append(icon("plus"));
    const info = make("span", "target-info");
    info.append(
      make("span", "target-name", say("New session…")),
      make("span", "target-sub", say("Start an agent in Chat, then choose it here.")),
    );
    start.append(badge, info, icon("after"));
    start.addEventListener("click", options.newSession);
    list.insertBefore(start, list.children.item(1));
  }
  section.append(list);
  return section;
}

interface Hooks {
  getPayload(scope: "note" | "selection"): SharePayload;
  hasSelection(): boolean;
  targets(): readonly ShareTarget[] | undefined;
  newSession?: (() => void) | undefined;
  hasInk(): boolean;
  inkOnly(): boolean;
  saveInk(): void;
  sendToTarget(target: ShareTarget, payload: SharePayload): void;
  copyMarkdown(payload: SharePayload): void;
  copyPlain(payload: SharePayload): void;
  exportMarkdown(payload: SharePayload): void;
  systemShare?(payload: SharePayload): void;
}

export class SharePopover {
  readonly root = make("div", "popover share-popover");
  private scope: "note" | "selection" = "note";
  private readonly hooks: Hooks;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.root.id = "notes-share";
    this.root.popover = "auto";
    this.root.setAttribute("role", "dialog");
    this.root.setAttribute("aria-label", say("Share"));
    this.root.addEventListener("beforetoggle", (event) => {
      if (event.newState === "open") {
        this.scope = this.hooks.hasSelection() ? "selection" : "note";
        this.render();
      }
    });
  }

  refresh(): void {
    if (this.root.matches(":popover-open")) this.render();
  }

  openForSelection(): void {
    this.scope = "selection";
    if (this.root.matches(":popover-open")) this.render();
    else this.root.showPopover();
  }

  private render(): void {
    const parts: HTMLElement[] = [];

    if (this.hooks.hasSelection()) {
      const seg = make("div", "scope-seg");
      const selBtn = button("scope-btn", say("Selection"));
      selBtn.setAttribute("aria-pressed", String(this.scope === "selection"));
      selBtn.addEventListener("click", () => {
        this.scope = "selection";
        this.render();
      });
      const noteBtn = button("scope-btn", say("Whole note"));
      noteBtn.setAttribute("aria-pressed", String(this.scope === "note"));
      noteBtn.addEventListener("click", () => {
        this.scope = "note";
        this.render();
      });
      seg.append(selBtn, noteBtn);
      parts.push(seg);
    }

    const targets = this.hooks.targets();
    const inkOnly = this.scope === "note" && this.hooks.inkOnly();
    if (!inkOnly && targets) {
      parts.push(
        targetSection(
          say("Send to agent"),
          targets,
          (target, immediate) => {
            const payload = this.hooks.getPayload(this.scope);
            this.root.hidePopover();
            this.hooks.sendToTarget(target, { ...payload, immediate });
          },
          { newSession: this.hooks.newSession },
        ),
        make("hr", "rule"),
      );
    }

    const actionSec = make("div", "pop-section");
    const actionRow = (glyph: IconName, text: string, run: () => void) => {
      const btn = button("share-action");
      btn.append(icon(glyph), make("span", "", text));
      btn.addEventListener("click", () => {
        this.root.hidePopover();
        run();
      });
      return btn;
    };

    if (this.scope === "note" && this.hooks.hasInk()) {
      actionSec.append(actionRow("save", say("Save ink as PNG"), this.hooks.saveInk));
    }
    if (!inkOnly) {
      actionSec.append(
        actionRow("copy", say("Copy as Markdown"), () =>
          this.hooks.copyMarkdown(this.hooks.getPayload(this.scope)),
        ),
        actionRow("file", say("Copy plain text"), () =>
          this.hooks.copyPlain(this.hooks.getPayload(this.scope)),
        ),
        actionRow("save", say("Export Markdown (.md)"), () =>
          this.hooks.exportMarkdown(this.hooks.getPayload(this.scope)),
        ),
      );
    }

    if (!inkOnly && this.hooks.systemShare) {
      const sys = this.hooks.systemShare;
      actionSec.append(
        actionRow("share", say("Share…"), () => sys(this.hooks.getPayload(this.scope))),
      );
    }
    parts.push(actionSec);

    this.root.replaceChildren(...parts);
  }
}
