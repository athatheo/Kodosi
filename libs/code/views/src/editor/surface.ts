import {
  File as CodeFile,
  FileDiff,
  parsePatchFiles,
  VirtualizedFile,
  Virtualizer,
} from "@pierre/diffs";
import type { Editor } from "@pierre/diffs/edit";
import type { Place, Theme } from "../bridge";
import { el, report } from "../ui";
import { say } from "../words";
import { themes } from "./theme";
import { Viewport } from "./viewport";

// Standalone read-only rows retain a browser selection when scrolling. For a
// large source keep one selectable text node, without thousands of token spans.
const MAX_LINES = 1600;
const MAX_LENGTH = 160 * 1024;
export function small(text: string) {
  return (
    text.length <= MAX_LENGTH &&
    text.split("\n", MAX_LINES + 1).every((line, index) => index < MAX_LINES && line.length <= 4096)
  );
}

// Pierre fades its caret, which draws the page again on every frame while the
// editor has focus. This one steps like a native caret and rests once it has
// blinked for half a minute. Moving it starts it again. The editor's own rules
// sit outside Pierre's layers, so only an important declaration reaches them.
const CARET =
  "[data-caret]{animation-timing-function:steps(1,end)!important;animation-iteration-count:var(--caret-blinks,25)!important}";

// Pierre always draws a horizontal scroll bar under the code. Where bars take
// room it sits under the last line of a short file. Wrapped lines need none,
// and unwrapped ones only when a line is longer than the view.
const BARS =
  '[data-overflow="wrap"]{--diffs-overflow-override:hidden}[data-overflow="scroll"]{--diffs-overflow-override:auto}';

export class Surface extends Viewport {
  private file?: CodeFile;
  private editor?: Editor<"file">;
  private virtualizer?: Virtualizer;
  private finish?: () => void;
  private generation = 0;
  private dark = true;
  private waitForMount?: () => void;
  split = false;
  wrap = true;
  onToken?: (line: number, column: number, implementation?: boolean) => void;
  onEdit?: (read: () => string) => void;
  get editing() {
    return this.editor != null;
  }
  // Plain text is one block with no rows to wrap.
  get wraps() {
    return !!(this.file || this.diff);
  }
  goTo(place: Place) {
    const start = { line: place.line - 1, character: place.column - 1 };
    this.editor?.setSelections([{ start, end: start, direction: "none" }], { align: "center" });
  }
  jump(implementation: boolean) {
    const selection = this.editor?.getViewState().selections?.at(-1);
    if (!selection) return;
    const caret = selection.direction === -1 ? selection.start : selection.end;
    this.onToken?.(caret.line + 1, caret.character + 1, implementation);
  }
  get content() {
    return this.editor?.getText();
  }
  constructor() {
    super();
    // WebKit selects a word before dispatching contextmenu. Preserve its
    // Copy menu only for text the reader had already selected.
    let selected = false;
    this.root.addEventListener(
      "pointerdown",
      () => {
        selected = !!window.getSelection()?.toString();
      },
      true,
    );
    const pick = (event: MouseEvent) => {
      const menu = event.type === "contextmenu";
      // Pierre handles clicks on highlighted read-only files. Also support
      // keyboard-modified clicks in the editor and on large plain sources.
      if (!menu && ((!event.metaKey && !event.ctrlKey) || (this.file && !this.editing))) return;
      if (menu ? selected : window.getSelection()?.toString()) return;
      if (!this.file) {
        const hit = this.plainToken(event);
        if (hit) {
          event.preventDefault();
          this.onToken?.(hit.line, hit.column, menu ? undefined : event.altKey);
        }
        return;
      }
      const token = event
        .composedPath()
        .find((part) => part instanceof HTMLElement && part.hasAttribute("data-char"));
      if (!(token instanceof HTMLElement) || !/[\p{L}_$]/u.test(token.textContent ?? "")) return;
      const line = Number(token.closest<HTMLElement>("[data-line]")?.dataset.line);
      const column = Number(token.dataset.char) + 1;
      if (!line || !column) return;
      event.preventDefault();
      this.onToken?.(line, column, menu ? undefined : event.altKey);
    };
    this.root.addEventListener("contextmenu", pick, true);
    this.root.addEventListener("click", pick, true);
    this.root.addEventListener(
      "paste",
      (e) => {
        if (!this.editing || !e.clipboardData) return;
        const addition = e.clipboardData.getData("text/plain");
        if (addition.length + (this.content?.length ?? 0) > 2 * 1024 * 1024) {
          e.stopImmediatePropagation();
          e.preventDefault();
          report("This file is too large to open.");
        }
      },
      true,
    );
  }
  theme(theme: Theme) {
    const style = document.documentElement;
    this.dark = theme.scheme !== "light";
    style.dataset.scheme = this.dark ? "dark" : "light";
    style.dataset.typeface = theme.typeface ?? "system";
    style.dataset.motion = theme.motion === "reduce" ? "reduce" : "full";
    for (const [name, value] of Object.entries(theme)) {
      if (/^[a-z-]+$/.test(name) && typeof value === "string")
        style.style.setProperty("--" + name, value);
    }
    this.file?.setThemeType(this.dark ? "dark" : "light");
    this.diff?.setThemeType(this.dark ? "dark" : "light");
  }
  reset() {
    this.generation++;
    this.waitForMount?.();
    this.waitForMount = undefined;
    this.shown = undefined;
    this.previousText = undefined;
    this.plainPatch = false;
    this.clear();
    this.editor = undefined;
    this.finish?.();
    this.finish = undefined;
    this.file?.cleanUp();
    this.diff?.cleanUp();
    this.virtualizer?.cleanUp();
    this.virtualizer = undefined;
    this.file = undefined;
    this.diff = undefined;
    this.root.replaceChildren();
    this.root.scrollTop = 0;
  }
  private options() {
    return {
      unsafeCSS: CARET + BARS,
      preferredHighlighter: "highlights" as const,
      theme: themes,
      themeType: this.dark ? ("dark" as const) : ("light" as const),
      disableFileHeader: true,
      overflow: this.wrap ? ("wrap" as const) : ("scroll" as const),
      disableErrorHandling: true,
      onPostRender: () => this.position(),
    };
  }
  fileView(path: string, text: string, plain = false) {
    const previous = this.shown?.path === path ? this.shown.text : undefined;
    const simple = plain || !small(text);
    const reuse = previous != null && !simple && this.file;
    if (!reuse) this.reset();
    else {
      this.generation++;
      this.clear();
    }
    this.shown = { path, text };
    this.previousText = previous !== text ? previous : undefined;
    if (simple) {
      this.root.append(el("pre", "plain", text));
      return;
    }
    try {
      // The old rows remain visible until Pierre has the new tokens. Clearing
      // the renderer here briefly shows the start of the file during refresh.
      if (reuse) {
        const overflow = this.wrap ? "wrap" : "scroll";
        const layoutChanged = reuse.options.overflow !== overflow;
        if (layoutChanged) reuse.setOptions({ ...reuse.options, overflow });
        reuse.render({
          file: { name: path, contents: text },
          containerWrapper: this.root,
          forceRender: layoutChanged,
        });
        return;
      }
      this.file = new CodeFile({
        ...this.options(),
        onTokenClick: (token, event) => {
          if (
            (event.metaKey || event.ctrlKey) &&
            !this.editing &&
            !window.getSelection()?.toString() &&
            /[\p{L}_$]/u.test(token.tokenText)
          )
            this.onToken?.(token.lineNumber, token.lineCharStart + 1, event.altKey);
        },
      });
      this.file.render({ file: { name: path, contents: text }, containerWrapper: this.root });
    } catch {
      this.reset();
      this.root.append(el("pre", "plain", text));
    }
  }
  patchView(patch: string) {
    this.reset();
    if (!patch) {
      this.root.append(el("p", "empty", say("No changes in this file.")));
      return;
    }
    if (small(patch)) {
      try {
        const fileDiff = parsePatchFiles(patch).flatMap((p) => p.files);
        if (fileDiff.length === 1 && fileDiff[0]?.hunks.length) {
          this.diff = new FileDiff({
            ...this.options(),
            diffStyle: this.split ? "split" : "unified",
            hunkSeparators: "line-info",
          });
          this.diff.render({ fileDiff: fileDiff[0], containerWrapper: this.root });
          return;
        }
      } catch {
        this.reset();
      }
    }
    this.plainPatch = true;
    this.root.append(el("pre", "plain", patch));
  }
  async edit(path: string, text: string) {
    // The edit chunk can still be loading when the first key arrives. Buffer
    // typing in this view only, and hand it off to the attached document.
    const input = el("textarea", "opening");
    input.setAttribute("aria-label", say("Loading…"));
    input.maxLength = 1024 * 1024;
    this.root.before(input);
    input.focus({ preventScroll: true });
    try {
      await this.attach(path, text, input);
    } finally {
      input.remove();
    }
  }
  private async attach(path: string, text: string, input: HTMLTextAreaElement) {
    const generation = this.generation;
    const { Editor } = await import("@pierre/diffs/edit");
    if (generation !== this.generation) return;
    const place = this.capture();
    const firstLine = place.line ?? 1;
    this.reset();
    const current = this.generation;
    const options = { ...this.options(), useTokenTransformer: true };
    // Only the rows near the screen are in the page while editing, so a key
    // costs the same in a long file as in a short one. Pierre watches the
    // holder to learn the height of the rows it has measured. Without one it
    // clamps a far line to the height it guessed, and find stops short.
    const holder = el("div");
    this.root.append(holder);
    // Pierre makes a windowed file's container, reads the scroll position and
    // only then puts the container in the page. WebKit applies a shadow root's
    // style sheet late when the page is laid out between those two steps, and
    // the editor measures the padding above the first line right then: every
    // caret and selection stood that padding too high in the Mac app. A
    // container that is in the page from the start has its styles.
    const container = document.createElement("diffs-container");
    holder.append(container);
    this.virtualizer = new Virtualizer();
    this.virtualizer.setup(this.root, holder);
    this.file = new VirtualizedFile(options, this.virtualizer);
    this.file.render({
      file: { name: path, contents: text },
      fileContainer: container,
      containerWrapper: holder,
    });
    try {
      await this.file.prepareForEditing();
      if (this.generation !== current) return;
      // Large files may still have an empty virtual viewport when edit()
      // returns. Compare the first attached buffer, never a placeholder.
      const attached = new Promise<void>((ready, reject) => {
        const timer = window.setTimeout(() => reject(Error("busy")), 8000);
        this.waitForMount = () => {
          clearTimeout(timer);
          ready();
        };
      });
      const read = () => editor.getText();
      const editor = new Editor("file", {
        onAttach: this.waitForMount,
        historyMaxEntries: 60,
        onChange: () => {
          if (this.editor === editor) this.onEdit?.(read);
        },
      });
      this.finish = editor.edit(this.file);
      await attached;
      if (current !== this.generation) return;
      this.waitForMount = undefined;
      if (editor.getText() !== text) throw Error("unsupported");
      if (this.file instanceof VirtualizedFile && firstLine > 1) {
        const file = this.file;
        await new Promise<void>((resolve) =>
          file.scrollToLine(firstLine, "start", () => resolve()),
        );
        if (this.generation !== current) return;
      }
      this.restore(place);
      this.editor = editor;
      if (input.value) {
        const anchor = { line: firstLine - 1, character: 0 };
        editor.applyEdits([{ range: { start: anchor, end: anchor }, newText: input.value }]);
        const lines = input.value.split("\n");
        editor.focus({ lineNumber: firstLine + lines.length - 1, character: lines.at(-1)!.length });
      } else if (document.activeElement === input || document.activeElement === document.body) {
        editor.focus({ preventScroll: true, lineNumber: firstLine });
      }
    } catch (error) {
      this.waitForMount?.();
      if (current === this.generation) this.fileView(path, text, true);
      throw error;
    }
  }
  compare(name: string, draft: string, saved: string) {
    this.reset();
    if (!small(saved) || !small(draft)) {
      this.root.append(el("pre", "plain", draft), el("hr"), el("pre", "plain", saved));
      return;
    }
    this.diff = new FileDiff({ ...this.options(), diffStyle: "unified" });
    this.diff.render({
      oldFile: { name, contents: draft },
      newFile: { name, contents: saved },
      containerWrapper: this.root,
    });
  }
}
