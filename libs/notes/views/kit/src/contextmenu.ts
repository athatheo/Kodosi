import { say } from "@notes/words";
import { button, composingKey, type IconName, icon, label, make, moveFocus } from "./dom";
import type { SharePayload, ShareTarget } from "./share";

export interface ContextAction {
  readonly icon: IconName;
  readonly label: string;
  readonly danger?: boolean | undefined;
  run(): void;
}

export interface ContextMenuRequest {
  readonly source?: HTMLElement | undefined;
  readonly x: number;
  readonly y: number;
  readonly heading: string;
  readonly payload: SharePayload;
  readonly targets: readonly ShareTarget[];
  readonly canSend?: boolean | undefined;
  readonly onSend: (target: ShareTarget, payload: SharePayload) => void;
  readonly actions: readonly ContextAction[];
}

export class ContextMenu {
  readonly root = make("div", "ctx-menu");
  private isOpen = false;
  private source: HTMLElement | undefined;
  private readonly onToggle: (() => void) | undefined;
  private readonly onOutside = (event: PointerEvent) => {
    if (!this.isOpen) return;
    if (event.target instanceof Node && this.root.contains(event.target)) return;
    this.hide(false);
  };
  private readonly onKey = (event: KeyboardEvent) => {
    if (!this.isOpen || composingKey(event)) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      this.hide();
      return;
    }
    if (!this.source) return;
    if (event.key === "Tab") {
      this.hide();
      return;
    }
    moveFocus(event, this.root, "button");
  };
  private readonly onClose = () => this.hide();

  constructor(onToggle?: () => void) {
    this.onToggle = onToggle;
    this.root.hidden = true;
    this.root.setAttribute("role", "menu");
    this.root.addEventListener("contextmenu", (e) => e.preventDefault());
    document.addEventListener("pointerdown", this.onOutside, true);
    document.addEventListener("keydown", this.onKey, true);
    addEventListener("blur", this.onClose);
    addEventListener("resize", this.onClose);
  }

  get open(): boolean {
    return this.isOpen;
  }

  show(req: ContextMenuRequest): void {
    const parts: HTMLElement[] = [];

    if (req.canSend !== false || req.targets.length > 0) {
      const agentSec = make("div", "pop-section");
      agentSec.append(make("div", "pop-heading", req.heading));

      if (req.targets.length === 0) {
        agentSec.append(make("p", "pop-empty", say("No open sessions right now.")));
      } else {
        const list = make("div", "target-list");
        for (const target of req.targets) {
          const row = make("div", "target-row");

          const main = button("target-main");
          main.setAttribute("role", "menuitem");
          const badge = make("span", `target-badge ${target.kind === "dosi" ? "dosi" : "session"}`);
          badge.append(icon(target.kind === "dosi" ? "spark" : "terminal"));

          const info = make("span", "target-info");
          info.append(make("span", "target-name", target.name));
          if (target.subtitle) info.append(make("span", "target-sub", target.subtitle));

          main.append(badge, info);
          if (target.state && target.state !== "idle") {
            main.append(make("span", `target-dot ${target.state}`));
          }
          main.addEventListener("mousedown", (e) => e.preventDefault());
          main.addEventListener("click", () => {
            this.hide();
            req.onSend(target, { ...req.payload, immediate: false });
          });

          const sendNow = button("target-now");
          sendNow.setAttribute("role", "menuitem");
          sendNow.append(icon("send"));
          label(sendNow, say("Send now to {name}", { name: target.name }));
          sendNow.addEventListener("mousedown", (e) => e.preventDefault());
          sendNow.addEventListener("click", (e) => {
            e.stopPropagation();
            this.hide();
            req.onSend(target, { ...req.payload, immediate: true });
          });

          row.append(main, sendNow);
          list.append(row);
        }
        agentSec.append(list);
      }
      parts.push(agentSec);
      if (req.actions.length > 0) parts.push(make("hr", "rule"));
    }

    if (req.actions.length > 0) {
      const actSec = make("div", "pop-section");
      for (const act of req.actions) {
        const btn = button(`share-action ${act.danger ? "danger" : ""}`.trim());
        btn.setAttribute("role", "menuitem");
        btn.append(icon(act.icon), make("span", "", act.label));
        btn.addEventListener("mousedown", (e) => e.preventDefault());
        btn.addEventListener("click", () => {
          this.hide();
          act.run();
        });
        actSec.append(btn);
      }
      parts.push(actSec);
    }

    this.source?.setAttribute("aria-expanded", "false");
    this.source = req.source;
    this.source?.setAttribute("aria-expanded", "true");
    this.root.replaceChildren(...parts);
    this.root.hidden = false;
    this.isOpen = true;

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const w = this.root.offsetWidth;
    const h = this.root.offsetHeight;

    const flipX = req.x + w > vw - 10;
    const flipY = req.y + h > vh - 10;
    const left = Math.max(8, Math.min(vw - w - 8, flipX ? req.x - w : req.x));
    const top = Math.max(8, Math.min(vh - h - 8, flipY ? req.y - h : req.y));

    this.root.style.left = `${left}px`;
    this.root.style.top = `${top}px`;
    this.root.style.transformOrigin = `${flipY ? "bottom" : "top"} ${flipX ? "right" : "left"}`;
    this.root.dataset.open = "true";
    if (this.source) this.root.querySelector("button")?.focus({ preventScroll: true });
    this.onToggle?.();
  }

  hide(returnFocus = true): void {
    if (!this.isOpen) return;
    this.isOpen = false;
    this.source?.setAttribute("aria-expanded", "false");
    if (returnFocus) this.source?.focus({ preventScroll: true });
    this.source = undefined;
    delete this.root.dataset.open;
    this.root.hidden = true;
    this.onToggle?.();
  }
}
