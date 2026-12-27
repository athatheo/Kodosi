import {
  File as CodeFile,
  DEFAULT_VIRTUAL_FILE_METRICS,
  FileDiff,
  parsePatchFiles,
  VirtualizedFile,
  Virtualizer,
} from "@pierre/diffs";
import type { Editor } from "@pierre/diffs/edit";
import type { Place, Theme } from "../bridge";
import { el, mac, report } from "../ui";
import { say } from "../words";
import { row, themes } from "./theme";
import { Viewport } from "./viewport";

// A file that can be written opens as an editor, so its code is asked for as
// the page starts and not at the first key.
const editing = import("@pierre/diffs/edit");
editing.catch(() => {});

// Standalone read-only rows retain a browser selection when scrolling. For a
// large source keep one selectable text node, without thousands of token spans.
const MAX_LINES = 1600;
const MAX_LENGTH = 160 * 1024;
const MAX_LINE = 4096;
export function small(text: string) {
  return (
    text.length <= MAX_LENGTH &&
    text
      .split("\n", MAX_LINES + 1)
      .every((line, index) => index < MAX_LINES && line.length <= MAX_LINE)
  );
}
// The editor draws only the rows near the screen, so a file's length does not
// matter to it. Each character of a row is an element, so a very long line does.
function typable(text: string) {
  for (let start = 0; start < text.length; ) {
    const end = text.indexOf("\n", start);
    if ((end < 0 ? text.length : end) - start > MAX_LINE) return false;
    if (end < 0) break;
    start = end + 1;
  }
  return true;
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

// Pierre draws a box around the line the caret is on. The caret says enough.
const LINE = "[data-line][data-editor-active-line]:after{box-shadow:none!important}";

// The worker writes a file of at most this many bytes (`EDIT_BYTES` in
// `runtime/src/code/worker/files.rs`).
const MAX_SAVE = 1024 * 1024;
const encoder = new TextEncoder();

const surrogate = (unit: number, low: boolean) =>
  low ? unit >= 0xdc00 && unit <= 0xdfff : unit >= 0xd800 && unit <= 0xdbff;

export class Surface extends Viewport {
  private file?: CodeFile;
  private editor?: Editor<"file">;
  private virtualizer?: Virtualizer;
  private finish?: () => void;
  private generation = 0;
  private dark = true;
  private waitForMount?: () => void;
  private fromDisk = false;
  private reaching = false;
  private searching = false;
  split = false;
  wrap = true;
  onToken?: (line: number, column: number, implementation?: boolean) => void;
  /** A key changed the text. The disk changing it does not count. */
  onEdit?: () => void;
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
  /** Undo starts again from the text the editor holds now. */
  clearUndo() {
    this.editor?.getEditState()?.document?.clearHistory();
  }
  private get code() {
    return this.root
      .querySelector("diffs-container")
      ?.shadowRoot?.querySelector<HTMLElement>("[data-content][contenteditable]");
  }
  // The editor has its own find, with replace. It opens on the find shortcut.
  search() {
    this.editor?.focus({ preventScroll: true });
    this.code?.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "f",
        code: "KeyF",
        metaKey: mac,
        ctrlKey: !mac,
        bubbles: true,
        cancelable: true,
      }),
    );
  }
  // Tab types a tab in the code, so Escape is the way out for the keyboard.
  // The editor closes its find at the same key: that Escape stays in the code.
  leave() {
    if (this.searching) return;
    this.editor?.setSelections([]);
    this.editor?.blur();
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
    window.addEventListener(
      "keydown",
      (e) => {
        if (e.key === "Escape") this.searching = !!this.root.querySelector("[data-search-panel]");
      },
      true,
    );
    this.root.addEventListener("contextmenu", pick, true);
    this.root.addEventListener("click", pick, true);
    this.root.addEventListener(
      "paste",
      (e) => {
        const document = this.editor?.getEditState()?.document;
        if (!document || !e.clipboardData) return;
        // Text that the worker would refuse to write never enters the editor.
        // The paste goes to every caret and takes the place of what is selected.
        const pasted = e.clipboardData.getData("text/plain");
        const selections = this.editor?.getViewState().selections ?? [];
        const carets = Math.max(1, selections.length);
        const text = document.getText();
        if ((text.length + carets * pasted.length) * 3 <= MAX_SAVE) return;
        const bytes = (part: string) => encoder.encode(part).length;
        const replaced = selections.reduce((sum, range) => sum + bytes(document.getText(range)), 0);
        if (bytes(text) + carets * bytes(pasted) - replaced > MAX_SAVE) {
          e.stopImmediatePropagation();
          e.preventDefault();
          report("The file would be too large to save.");
        }
      },
      true,
    );
  }
  // The text has another size. Pierre lays the open file out by the new row.
  rescaled() {
    if (!(this.file instanceof VirtualizedFile)) return;
    this.file.setMetrics({ lineHeight: row });
    this.file.rerender();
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
    this.reaching = false;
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
      unsafeCSS: CARET + BARS + LINE,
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
    const reuse = previous != null && !simple && !this.virtualizer ? this.file : undefined;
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
  // A file of the working tree. One that can be written is an editor from the
  // first moment: there is nothing to press before typing. The editor holds
  // the disk's text, and what the disk changes later goes into it.
  source(path: string, text: string, editable: boolean) {
    if (!editable || !typable(text)) this.fileView(path, text);
    else if (!this.editor || this.shown?.path !== path) void this.begin(path, text);
    else if (this.file?.options.overflow === (this.wrap ? "wrap" : "scroll")) this.replace(text);
    // Wrapping lays the rows out again. What was typed stays in them.
    else void this.begin(path, this.editor.getText());
  }
  private async begin(path: string, text: string) {
    this.reset();
    const current = this.generation;
    this.shown = { path, text };
    // Only the rows near the screen are in the page, so a key costs the same
    // in a long file as in a short one. Pierre watches the holder to learn the
    // height of the rows it has measured. Without one it clamps a far line to
    // the height it guessed, and find stops short.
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
    const file = new VirtualizedFile(
      { ...this.options(), useTokenTransformer: true },
      this.virtualizer,
      { ...DEFAULT_VIRTUAL_FILE_METRICS, lineHeight: row },
    );
    this.file = file;
    // The page says where the file opens right after it hands the text over,
    // so the first rows are drawn one step later. Pierre draws the rows around
    // the scroll position: a file that opens at a far line is scrolled there
    // first, and does not show its top and then move.
    await Promise.resolve();
    if (this.generation !== current) return;
    const line = this.wanted;
    if (line && line > 1) {
      const view = this.root.clientHeight;
      const top = Math.max(0, (line - 1) * row - (this.center ? view / 2 : 0));
      holder.style.minHeight = `${top + view}px`;
      this.root.scrollTop = top;
    }
    try {
      // The rows show at once. Typing starts when the editor has them.
      file.render({
        file: { name: path, contents: text },
        fileContainer: container,
        containerWrapper: holder,
      });
      const [{ Editor }] = await Promise.all([editing, file.prepareForEditing()]);
      if (this.generation !== current) return;
      const attached = new Promise<void>((ready, reject) => {
        const timer = window.setTimeout(() => reject(Error("busy")), 8000);
        this.waitForMount = () => {
          clearTimeout(timer);
          ready();
        };
      });
      const editor = new Editor("file", {
        onAttach: this.waitForMount,
        historyMaxEntries: 60,
        onChange: () => {
          if (this.editor === editor && !this.fromDisk) this.onEdit?.();
        },
      });
      this.finish = editor.edit(file);
      await attached;
      if (current !== this.generation) return;
      this.waitForMount = undefined;
      // The editor keeps one line ending. A text it would change by holding it
      // is only read.
      if (editor.getText() !== text) throw Error("unsupported");
      this.editor = editor;
      holder.style.minHeight = "";
      this.position();
    } catch {
      this.waitForMount?.();
      if (current === this.generation) this.fileView(path, text, true);
    }
  }
  // The file changed on disk, and the disk always wins. Its text goes into the
  // editor as one edit over the part that differs, so the caret and the rows
  // around it stay where they are. Undo cannot bring back what the disk no
  // longer holds: the next save would write it over the newer file. The page
  // clears undo as well when the disk comes to hold the very text that was
  // typed, where there is nothing to replace here.
  private replace(text: string) {
    const editor = this.editor;
    const shown = this.shown;
    if (!editor || !shown) return;
    const old = editor.getText();
    this.previousText = old !== text ? old : undefined;
    shown.text = text;
    if (old === text) return;
    const document = editor.getEditState()?.document;
    if (!document) {
      void this.begin(shown.path, text);
      return;
    }
    const most = Math.min(old.length, text.length);
    let start = 0,
      end = 0;
    while (start < most && old.charCodeAt(start) === text.charCodeAt(start)) start++;
    while (
      end < most - start &&
      old.charCodeAt(old.length - 1 - end) === text.charCodeAt(text.length - 1 - end)
    )
      end++;
    if (start > 0 && surrogate(old.charCodeAt(start - 1), false)) start--;
    if (end > 0 && surrogate(old.charCodeAt(old.length - end), true)) end--;
    this.fromDisk = true;
    try {
      editor.applyEdits(
        [
          {
            range: {
              start: document.positionAt(start),
              end: document.positionAt(old.length - end),
            },
            newText: text.slice(start, text.length - end),
          },
        ],
        false,
      );
      document.clearHistory();
    } finally {
      this.fromDisk = false;
    }
    if (editor.getText() !== text) void this.begin(shown.path, text);
  }
  // Only the rows near the screen exist in the editor. A line further away is
  // scrolled to first and then measured like any other.
  protected override position() {
    const file = this.file;
    if (!(file instanceof VirtualizedFile)) {
      super.position();
      return;
    }
    // A place asked for while the editor takes the rows waits for it.
    if (this.reaching || !this.editor) return;
    const line = this.wanted;
    if (!line || this.lineBounds(line)) {
      super.position();
      return;
    }
    this.reaching = true;
    const current = this.generation;
    file.scrollToLine(line, "start", () => {
      if (current !== this.generation) return;
      this.reaching = false;
      super.position();
      this.settle();
    });
  }
}
