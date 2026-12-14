import type { ClosedReason, Peer } from "@documents/contract";
import { say } from "@documents/words";

// The native clients use the same palette and FNV-1a hash, so a person has one color in every app.
const PEOPLE_COLORS = ["#3c8db5", "#8573d1", "#2f92a3", "#c2659a", "#b58428", "#b362b6", "#607fcc"];
const HASH_START = 0xcbf29ce484222325n;
const HASH_PRIME = 0x100000001b3n;

export function colorOf(person: string): string {
  let hash = HASH_START;
  for (const byte of new TextEncoder().encode(person)) {
    hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * HASH_PRIME);
  }
  return PEOPLE_COLORS[Number(hash % BigInt(PEOPLE_COLORS.length))] ?? "#3c8db5";
}

export function initialsOf(name: string): string {
  const letters = name
    .trim()
    .split(/\s+/)
    .filter((word) => word.length > 0)
    .slice(0, 2)
    .map((word) => String.fromCodePoint(word.codePointAt(0) ?? 0))
    .join("")
    .toUpperCase();
  return letters || "·";
}

export class Status {
  readonly element = document.createElement("div");
  private readonly state = document.createElement("span");
  private readonly people = document.createElement("div");
  private readonly root: HTMLElement;
  private readonly marks = new Map<string, { name: string; person: string; mark: HTMLElement }>();
  private readonly reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
  private readonly notice = document.createElement("div");

  constructor(root: HTMLElement) {
    this.root = root;
    this.element.className = "document-status";
    this.state.className = "document-state";
    this.people.className = "document-peers";
    this.notice.setAttribute("role", "status");
    this.element.append(this.state, this.people);
  }

  peers(peers: readonly Peer[]): void {
    // Most peer messages move a caret. Keep the existing badges and their
    // activity feedback unless the roster or an identity actually changed.
    const present = new Set(peers.map((peer) => peer.id));
    for (const [id, { mark }] of this.marks) {
      if (present.has(id)) continue;
      mark.remove();
      this.marks.delete(id);
    }
    for (const { id, person, name } of peers) {
      const existing = this.marks.get(id);
      if (existing?.name === name && existing.person === person) continue;
      const mark = existing?.mark ?? this.people.appendChild(document.createElement("span"));
      const agent = id.startsWith("agent-");
      mark.className = agent ? "document-peer document-agent" : "document-peer";
      mark.title = agent ? say("Agent · {name}", { name }) : name;
      mark.setAttribute("aria-label", mark.title);
      mark.textContent = initialsOf(name);
      mark.style.background = colorOf(person);
      this.marks.set(id, { name, person, mark });
    }
  }

  edited(id: string): void {
    const mark = this.marks.get(id)?.mark;
    if (!mark || this.root.dataset.motion === "reduce" || this.reducedMotion.matches) return;
    if (mark.getAnimations().length) return;
    mark.animate([{ outlineColor: mark.style.backgroundColor }, { outlineColor: "transparent" }], {
      duration: 1200,
      easing: "ease-out",
    });
  }

  saved(waits: boolean): void {
    this.state.textContent = waits ? say("Waiting to save") : say("Saved");
  }

  joined(recovery: boolean): void {
    if (recovery) {
      this.showNotice(
        "document-recovery",
        say("Edits couldn’t be restored. You’re viewing the last saved version."),
      );
      return;
    }
    this.notice.remove();
    this.state.textContent = "";
  }

  away(): void {
    // A host closure is followed by a transport disconnect.
    if (this.notice.classList.contains("document-closed") && this.notice.parentNode) return;
    this.showNotice(
      "document-away",
      say("The computer with this file is offline. Your edits wait here."),
    );
  }

  closed(reason: ClosedReason): void {
    this.showNotice("document-closed", closedText(reason));
  }

  private showNotice(kind: string, text: string): void {
    this.state.textContent = "";
    this.notice.className = kind;
    this.notice.textContent = text;
    this.root.append(this.notice);
  }

  kept(text: string): void {
    const notice = this.root.appendChild(document.createElement("div"));
    notice.className = "document-kept";
    const words = notice.appendChild(document.createElement("p"));
    words.textContent = text
      ? say("Some of your edits no longer fit the file. Here is what you wrote:")
      : say("Some of your edits no longer fit the file.");
    if (text) {
      const kept = notice.appendChild(document.createElement("div"));
      kept.className = "document-kept-text";
      kept.textContent = text;
    }
    const close = notice.appendChild(document.createElement("button"));
    close.type = "button";
    close.textContent = say("Close");
    close.addEventListener("click", () => notice.remove());
  }
}

function closedText(reason: ClosedReason): string {
  switch (reason) {
    case "removed":
      return say("Someone removed this file.");
    case "clientOutdated":
      return say("Update this app to open this document.");
    case "hostOutdated":
      return say("Update the app on the computer with this file to open this document.");
    default:
      return say("This document closed.");
  }
}
