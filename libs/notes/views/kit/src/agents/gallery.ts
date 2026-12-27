import type { Artwork, File } from "@notes/contract";
import { say } from "@notes/words";
import { button, isOpen, make, pickerHeading, pickRow, popover } from "../dom";
import { isSketch } from "../ink/pencil";
import { icon } from "../signs";

interface Hooks {
  /** The drawing at the caret, and whether an agent sketched in it. */
  drawing(): { readonly surface: string | undefined; readonly sketched: boolean };
  /** The pictures on the canvases of the person, and what one of them holds. */
  pictures(): Promise<readonly Artwork[] | undefined>;
  picture(id: string): Promise<File | undefined>;
  place(surface: string | undefined, name: string, picture: File | undefined): void;
  reportSketch: (() => void) | undefined;
  remove(surface: string): void;
}

/** The sketches and pictures that agents showed on their canvases, for the page to take. */
export class Gallery {
  readonly root = popover(
    "notes-gallery",
    say("From the canvas"),
    () => void this.open(),
    "gallery",
  );
  private readonly hooks: Hooks;
  private surface: string | undefined;
  private sketched = false;
  private opening = 0;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
  }

  private async open(): Promise<void> {
    const opening = ++this.opening;
    ({ surface: this.surface, sketched: this.sketched } = this.hooks.drawing());
    const list = make("div", "pick-list");
    this.root.replaceChildren(pickerHeading(this.root), list);
    this.root.setAttribute("aria-busy", "true");
    const items = await this.hooks.pictures();
    if (opening !== this.opening) return;
    this.root.removeAttribute("aria-busy");
    list.replaceChildren(...this.rows(items ?? []));
  }

  private rows(items: readonly Artwork[]): HTMLElement[] {
    const rows = items.map((item) => this.row(item));
    if (!rows.length) {
      const nothing = say("Sketches and pictures from your chats appear here.");
      rows.push(make("p", "pop-empty", nothing));
    }
    const { surface } = this;
    if (this.sketched && surface) {
      const report = this.hooks.reportSketch;
      if (report) {
        rows.push(
          pickRow(icon("flag"), say("Report sketch…"), "", () => {
            this.root.hidePopover();
            report();
          }),
        );
      }
      const remove = pickRow(icon("trash"), say("Remove sketch"), "", () => {
        this.root.hidePopover();
        this.hooks.remove(surface);
      });
      remove.classList.add("danger");
      rows.push(remove);
    }
    return rows;
  }

  private row(item: Artwork): HTMLElement {
    const sketch = isSketch(item.name);
    const name = item.name.replace(/\.ink\.svg$/i, "");
    const insert = pickRow(icon(sketch ? "pen" : "file"), name, item.source, () => {
      void this.take(item);
    });
    if (!sketch || !this.sketched) return insert;
    const pair = make("div", "pick-pair");
    pair.setAttribute("role", "group");
    pair.setAttribute("aria-label", item.name);
    const replace = button("pick-other", say("Replace sketch"));
    replace.addEventListener("click", () => void this.take(item, true));
    pair.append(insert, replace);
    return pair;
  }

  private async take(item: Artwork, replaces = false): Promise<void> {
    const { opening, surface } = this;
    if (this.root.hasAttribute("aria-busy")) return;
    this.root.setAttribute("aria-busy", "true");
    const picture = await this.hooks.picture(item.id);
    if (opening !== this.opening || !isOpen(this.root)) return;
    this.root.hidePopover();
    // A sketch gets a place of its own, unless it takes that of another one.
    this.hooks.place(isSketch(item.name) && !replaces ? undefined : surface, item.name, picture);
  }
}
