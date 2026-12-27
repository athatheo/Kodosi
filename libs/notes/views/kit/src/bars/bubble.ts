import { say } from "@notes/words";
import { iconButton, make } from "../dom";
import { type InlineFormat, inlineKeys } from "../page/formats";

/** Between the keys and the words, and between the keys and the edge of the page. */
const OFF = 6;
const EDGE = 12;

/** The keys that float over selected words. */
export class SelectionBubble {
  readonly root = make("div", "bubble");

  constructor(onInline: (fmt: InlineFormat) => void, onCopy: () => void) {
    this.root.hidden = true;
    this.root.setAttribute("role", "toolbar");
    this.root.setAttribute("aria-label", say("Formatting"));

    const copy = iconButton("bubble-btn", "copy", say("Copy"));
    copy.addEventListener("click", onCopy);
    this.root.append(...inlineKeys("bubble-btn", onInline), make("span", "bubble-sep"), copy);
  }

  /** Over the words, or below them where the bar at the top is. From there the keys scroll with the page. */
  position(words: DOMRect | undefined, topbar: HTMLElement, foot: HTMLElement): void {
    const { root } = this;
    root.hidden = !words;
    if (!words) return;
    const { offsetWidth: width, offsetHeight: height } = root;
    const page = root.parentElement!.getBoundingClientRect();
    const middle = words.left + words.width / 2 - page.left;
    const left = Math.max(EDGE, Math.min(page.width - width - EDGE, middle - width / 2));
    const over = words.top - height - OFF;
    const below = Math.min(words.bottom + OFF, foot.getBoundingClientRect().top - height - OFF);
    const top = over < topbar.getBoundingClientRect().bottom ? below : over;
    root.style.left = `${left}px`;
    root.style.top = `${top - page.top}px`;
  }

  hide(): void {
    this.root.hidden = true;
  }
}
