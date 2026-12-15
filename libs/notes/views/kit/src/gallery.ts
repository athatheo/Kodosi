import type { Artwork, ToView } from "@notes/contract";
import { say } from "@notes/words";
import { button, type IconName, icon, iconButton, label, make, pickerHeading } from "./dom";
import { type SharePayload, type ShareTarget, targetSection } from "./share";

interface InkReference {
  selected: boolean;
  load(): Promise<string>;
}

interface Hooks {
  target(): { surface: string | undefined; replace: boolean };
  request(number: number, id?: string): void;
  place(surface: string | undefined, item: Artwork, data: string | null): void;
  remove(surface: string): void;
  selectedText(): string;
  noteText(): string;
  targets(): readonly ShareTarget[];
  reference(): InkReference | undefined;
  newSession?: (() => void) | undefined;
  draft?: ((target: ShareTarget, payload: SharePayload) => Promise<boolean>) | undefined;
}

export function isSketch(name: string): boolean {
  return /\.ink\.svg$/i.test(name);
}

export class Gallery {
  readonly root = make("div", "popover gallery");
  readonly trigger = button("tool gallery-btn");
  private readonly hooks: Hooks;
  private request = 0;
  private selected: { item: Artwork; replace: boolean } | undefined;
  private updateChats: (() => void) | undefined;
  private surface: string | undefined;
  private replace = false;
  private waiting: ReturnType<typeof setTimeout> | undefined;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    label(this.trigger, say("AI agents"));
    const mark = make("span", "agent-mark");
    const badge = icon("agent");
    badge.setAttribute("viewBox", "4 4 16 16");
    mark.append(icon("brand"), badge);
    this.trigger.append(mark, make("span", "gallery-label", this.trigger.title));
    this.root.id = "notes-gallery";
    this.root.popover = "auto";
    this.root.setAttribute("role", "dialog");
    this.root.setAttribute("aria-label", this.trigger.title);
    this.trigger.setAttribute("popovertarget", this.root.id);
    this.trigger.setAttribute("aria-haspopup", "dialog");
    this.trigger.addEventListener("pointerdown", (event) => {
      // Android WebView can reopen the keyboard over wet ink if the editor keeps the caret.
      if (event.pointerType !== "mouse" && getSelection()?.isCollapsed)
        this.trigger.focus({ preventScroll: true });
    });
    this.trigger.addEventListener("mousedown", (event) => event.preventDefault());
    this.root.addEventListener("beforetoggle", (event) => {
      this.trigger.setAttribute("aria-expanded", String(event.newState === "open"));
      if (event.newState === "closed") {
        clearTimeout(this.waiting);
        this.request++;
        this.selected = undefined;
        this.updateChats = undefined;
        this.root.removeAttribute("aria-busy");
        return;
      }
      const { surface, replace } = this.hooks.target();
      this.surface = surface;
      this.replace = replace;
      this.browse();
    });
    this.root.addEventListener("toggle", () => {
      if (!this.root.matches(":popover-open")) this.root.replaceChildren();
    });
  }

  private browse(): void {
    this.updateChats = undefined;
    this.root.setAttribute("aria-label", this.trigger.title);
    this.root.replaceChildren(pickerHeading(this.root));
    if (this.hooks.draft) {
      const selection = this.hooks.selectedText();
      const reference = this.hooks.reference();
      const selected = !!selection || reference?.selected;
      const action = (glyph: IconName, title: string, note?: () => string) => {
        const key = button("share-action agent-action");
        key.append(icon(glyph), make("span", "", title), icon("after"));
        key.addEventListener("click", () => this.compose(title, reference, note?.()));
        return key;
      };
      this.root.append(
        action("ask", selected ? say("Send selection to agent") : say("Send note to agent"), () =>
          selected ? selection : this.hooks.noteText(),
        ),
        action("pen", say("Ask for a sketch")),
        make("hr", "rule"),
      );
    }
    this.fetch();
  }

  refresh(): void {
    this.updateChats?.();
  }

  private compose(title: string, reference: InkReference | undefined, note?: string): void {
    const draft = this.hooks.draft;
    if (!draft || this.selected) return;
    this.request++;
    clearTimeout(this.waiting);
    this.root.removeAttribute("aria-busy");
    this.root.setAttribute("aria-label", title);
    const heading = pickerHeading(this.root);
    const back = iconButton("tool", "before", this.trigger.title);
    back.addEventListener("click", () => this.browse());
    heading.prepend(back);
    const words = document.createElement("textarea");
    const sketch = note === undefined;
    words.placeholder = sketch ? say("What should the agent draw?") : say("Add a message");
    label(words, words.placeholder);
    if (sketch) words.maxLength = 2000;
    else words.value = note;
    words.rows = note ? 4 : 3;
    const form = make("div", "sketch-request");
    const chats = make("div", "sketch-chats");
    const status = make("div", "pop-empty");
    status.setAttribute("role", "status");
    let include = false;
    let loading = false;
    let opening = false;
    let ink: string | undefined;
    const refresh = () => {
      const disabled = opening || (include ? !ink : !words.value.trim());
      for (const key of chats.querySelectorAll("button"))
        key.disabled = key.classList.contains("new-session") ? opening : disabled;
      words.disabled = opening;
      back.disabled = opening;
    };
    words.addEventListener("input", refresh);
    form.append(words);
    if (reference) {
      const key = button("sketch-reference");
      key.setAttribute("aria-pressed", "false");
      key.append(
        icon("checkbox"),
        make(
          "span",
          "",
          reference.selected ? say("Include selected ink") : say("Include page ink"),
        ),
      );
      const preview = document.createElement("img");
      preview.alt = say("Ink");
      preview.hidden = true;
      key.addEventListener("click", async () => {
        if (opening) return;
        include = !include;
        key.setAttribute("aria-pressed", String(include));
        key.firstChild?.replaceWith(icon(include ? "checked" : "checkbox"));
        preview.hidden = !include || !ink;
        status.textContent = "";
        refresh();
        if (!include || ink || loading) return;
        loading = true;
        try {
          const png = await reference.load();
          if (!png || png.length > 4 * 1024 * 1024) throw new Error();
          if (!form.isConnected) return;
          ink = png;
          preview.src = `data:image/png;base64,${ink}`;
          preview.hidden = !include;
        } catch {
          if (include) status.textContent = say("Could not attach {name}", { name: say("Ink") });
        } finally {
          loading = false;
          refresh();
        }
      });
      form.append(key, preview);
    }
    const open = async (target: ShareTarget) => {
      if (opening || (include ? !ink : !words.value.trim())) return;
      opening = true;
      refresh();
      const message = words.value.trim();
      const text = sketch
        ? [say("Make a sketch for Notes and show it on the canvas."), message]
            .filter(Boolean)
            .join("\n\n")
        : message || say("Read my handwritten note.");
      const ok = await draft(target, {
        title,
        text,
        plainText: text,
        immediate: false,
        ...(include && { ink }),
      });
      if (!form.isConnected) return;
      if (ok) this.root.hidePopover();
      else {
        status.textContent = say("Could not open the chat with {name}.", { name: target.name });
        opening = false;
        refresh();
        status.scrollIntoView({ block: "nearest" });
      }
    };
    this.updateChats = () => {
      chats.replaceChildren(
        targetSection(sketch ? say("Sketch with") : say("Share with"), this.hooks.targets(), open, {
          draftOnly: true,
          newSession: this.hooks.newSession,
        }),
      );
      refresh();
    };
    this.updateChats();
    form.append(status, chats);
    this.root.replaceChildren(heading, form);
    if (matchMedia("(pointer: fine)").matches) words.focus({ preventScroll: true });
  }

  private fetch(item?: Artwork, replace = false): void {
    if (this.selected) return;
    this.selected = item ? { item, replace } : undefined;
    this.root.setAttribute("aria-busy", "true");
    this.waiting = setTimeout(() => {
      this.root.hidePopover();
      if (item) this.hooks.place(this.surface, item, null);
    }, 8000);
    this.hooks.request(++this.request, item?.id);
  }

  take(message: Extract<ToView, { type: "gallery" | "artwork" }>): void {
    if (message.request !== this.request || !this.root.matches(":popover-open")) return;
    clearTimeout(this.waiting);
    this.root.removeAttribute("aria-busy");
    if (message.type === "artwork") {
      const { selected } = this;
      this.root.hidePopover();
      if (selected) {
        const insert = isSketch(selected.item.name) && !selected.replace;
        this.hooks.place(insert ? undefined : this.surface, selected.item, message.data);
      }
      return;
    }
    const list = make("div", "target-list");
    if (!message.items.length) {
      list.append(
        make("p", "pop-empty", say("Sketches and pictures from your chats appear here.")),
      );
    }
    for (const item of message.items) {
      const sketch = isSketch(item.name);
      const row = button("target-main");
      const badge = make("span", "target-badge");
      badge.append(icon(sketch ? "pen" : "file"));
      const info = make("span", "target-info");
      info.append(
        make("span", "target-name", item.name.replace(/\.ink\.svg$/i, "")),
        make("span", "target-sub", `${item.source} · ${say("Insert")}`),
      );
      row.append(badge, info);
      row.addEventListener("click", () => this.fetch(item));
      if (sketch && this.replace) {
        const pair = make("div", "target-row");
        pair.setAttribute("role", "group");
        pair.setAttribute("aria-label", item.name);
        const replace = button("sketch-replace", say("Replace sketch"));
        replace.addEventListener("click", () => this.fetch(item, true));
        pair.append(row, replace);
        list.append(pair);
      } else list.append(row);
    }
    const surface = this.surface;
    if (this.replace && surface) {
      const remove = button("target-main danger", say("Remove sketch"));
      remove.addEventListener("click", () => {
        this.root.hidePopover();
        this.hooks.remove(surface);
      });
      list.append(remove);
    }
    this.root.append(list);
  }
}
