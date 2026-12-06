import { say } from "@notes/words";
import { button, icon, label, make } from "./dom";

export interface ShareTarget {
  readonly id: string;
  readonly name: string;
  readonly subtitle?: string | undefined;
  readonly kind?: "dosi" | "session" | undefined;
  readonly state?: "working" | "waiting" | "done" | "idle" | undefined;
}

export interface SharePayload {
  readonly title: string;
  readonly text: string;
  readonly plainText: string;
  readonly immediate?: boolean | undefined;
}

interface Hooks {
  getPayload(scope: "note" | "selection"): SharePayload;
  hasSelection(): boolean;
  canSend: boolean;
  canExport: boolean;
  sendToTarget(target: ShareTarget, payload: SharePayload): void;
  copyMarkdown(payload: SharePayload): void;
  copyPlain(payload: SharePayload): void;
  exportMarkdown(payload: SharePayload): void;
  systemShare?(payload: SharePayload): void;
}

export class SharePopover {
  readonly root = make("div", "popover share-popover");
  private targets: readonly ShareTarget[] = [];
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

  setTargets(targets: readonly ShareTarget[]): void {
    this.targets = targets;
    if (this.root.matches(":popover-open")) this.render();
  }

  openForSelection(): void {
    this.scope = "selection";
    this.render();
    if (!this.root.matches(":popover-open")) this.root.showPopover();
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

    if (this.hooks.canSend || this.targets.length > 0) {
      const agentSec = make("div", "pop-section");
      agentSec.append(make("div", "pop-heading", say("Send to agent")));

      if (this.targets.length === 0) {
        agentSec.append(make("p", "pop-empty", say("No open sessions right now.")));
      } else {
        const list = make("div", "target-list");
        for (const target of this.targets) {
          const row = make("div", "target-row");

          const main = button("target-main");
          const badge = make("span", `target-badge ${target.kind === "dosi" ? "dosi" : "session"}`);
          badge.append(icon(target.kind === "dosi" ? "spark" : "terminal"));

          const info = make("span", "target-info");
          info.append(make("span", "target-name", target.name));
          if (target.subtitle) info.append(make("span", "target-sub", target.subtitle));

          main.append(badge, info);
          if (target.state && target.state !== "idle") {
            main.append(make("span", `target-dot ${target.state}`));
          }
          main.addEventListener("click", () => {
            const payload = this.hooks.getPayload(this.scope);
            this.root.hidePopover();
            this.hooks.sendToTarget(target, { ...payload, immediate: false });
          });

          const sendNow = button("target-now");
          sendNow.append(icon("send"));
          label(sendNow, say("Send now to {name}", { name: target.name }));
          sendNow.addEventListener("click", (e) => {
            e.stopPropagation();
            const payload = this.hooks.getPayload(this.scope);
            this.root.hidePopover();
            this.hooks.sendToTarget(target, { ...payload, immediate: true });
          });

          row.append(main, sendNow);
          list.append(row);
        }
        agentSec.append(list);
      }
      parts.push(agentSec);
      parts.push(make("hr", "rule"));
    }

    const actionSec = make("div", "pop-section");
    const actionRow = (glyph: Parameters<typeof icon>[0], text: string, run: () => void) => {
      const btn = button("share-action");
      btn.append(icon(glyph), make("span", "", text));
      btn.addEventListener("click", () => {
        this.root.hidePopover();
        run();
      });
      return btn;
    };

    actionSec.append(
      actionRow("copy", say("Copy as Markdown"), () =>
        this.hooks.copyMarkdown(this.hooks.getPayload(this.scope)),
      ),
      actionRow("file", say("Copy plain text"), () =>
        this.hooks.copyPlain(this.hooks.getPayload(this.scope)),
      ),
    );
    if (this.hooks.canExport) {
      actionSec.append(
        actionRow("download", say("Export Markdown (.md)"), () =>
          this.hooks.exportMarkdown(this.hooks.getPayload(this.scope)),
        ),
      );
    }

    if (this.hooks.systemShare) {
      const sys = this.hooks.systemShare;
      actionSec.append(
        actionRow("share", say("Share…"), () => sys(this.hooks.getPayload(this.scope))),
      );
    }
    parts.push(actionSec);

    this.root.replaceChildren(...parts);
  }
}
