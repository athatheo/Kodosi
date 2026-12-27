import {
  File as CodeFile,
  FileDiff,
  i18n,
  parsePatchFiles,
  registerCustomTheme,
  VirtualizedFile,
  Virtualizer,
} from "@pierre/diffs";
import type { Editor } from "@pierre/diffs/edit";
import type { Target, Theme } from "./bridge";
import { el, report } from "./ui";
import { messages, say } from "./words";

const themes = { light: "code-light", dark: "code-dark" };
export function configure(language: string) {
  i18n.set({ locale: language, messages: messages() });
  for (const appearance of ["light", "dark"] as const) {
    const light = appearance === "light";
    const color = light
      ? [
          "#25160e",
          "#faf6ee",
          "#b05320",
          "#2f7d54",
          "#b23a32",
          "#913764",
          "#246683",
          "#66509d",
          "#4e702d",
          "#7c6556",
        ]
      : [
          "#f1e9e3",
          "#15110f",
          "#db8a62",
          "#7dbb99",
          "#e77a75",
          "#dc9dbd",
          "#8ab7ce",
          "#b8ade3",
          "#a8c397",
          "#988578",
        ];
    const [ink, bg, accent, created, deleted, keyword, name, constant, string, comment] = color as [
      string,
      string,
      string,
      string,
      string,
      string,
      string,
      string,
      string,
      string,
    ];
    const syntax = Object.fromEntries(
      Object.entries({
        keyword,
        operator: ink,
        function: name,
        property: ink,
        type: name,
        constructor: name,
        number: constant,
        constant,
        string,
        comment,
        variable: ink,
      }).map(([key, color]) => [key, { color }]),
    );
    const themeName = themes[appearance];
    registerCustomTheme(
      themeName,
      async () => ({
        default: {
          name: themeName,
          appearance,
          style: {
            syntax,
            text: ink,
            background: bg,
            "editor.foreground": ink,
            "editor.background": bg,
            created,
            deleted,
            modified: accent,
            players: [{ cursor: accent, selection: accent + "44" }],
          },
        },
      }),
      "zed",
    );
  }
}

// Standalone read-only rows retain a browser selection when scrolling. For a
// large source keep one selectable text node, without thousands of token spans.
const MAX_LINES = 1600;
const MAX_BYTES = 160 * 1024;
export function small(text: string) {
  return (
    text.length <= MAX_BYTES &&
    !/[^\n]{4097}/.test(text) &&
    text.split("\n", MAX_LINES + 1).length <= MAX_LINES
  );
}

export class Surface {
  private file?: CodeFile;
  private diff?: FileDiff;
  private editor?: Editor<"file">;
  private virtualizer?: Virtualizer;
  private finish?: () => void;
  private generation = 0;
  readonly root = document.getElementById("source")!;
  private marker?: HTMLElement;
  private dark = true;
  private location?: Target;
  split = false;
  wrap = true;
  onToken?: (line: number, column: number, implementation?: boolean) => void;
  onEdit?: (text: string) => void;
  get editing() {
    return this.editor != null;
  }
  get content() {
    return this.editor?.getText();
  }
  constructor() {
    this.root.addEventListener("pointerdown", () => this.clear());
    new ResizeObserver(() => this.point()).observe(this.root);
  }
  theme(theme: Theme) {
    const style = document.documentElement;
    this.dark = theme.scheme !== "light";
    style.dataset.scheme = this.dark ? "dark" : "light";
    style.dataset.typeface = theme.typeface ?? "system";
    for (const [name, value] of Object.entries(theme)) {
      if (/^[a-z-]+$/.test(name) && typeof value === "string")
        style.style.setProperty("--" + name, value);
    }
    this.file?.setThemeType(this.dark ? "dark" : "light");
    this.diff?.setThemeType(this.dark ? "dark" : "light");
  }
  reset() {
    this.generation++;
    this.clear();
    this.finish?.();
    this.finish = undefined;
    this.editor = undefined;
    this.file?.cleanUp();
    this.diff?.cleanUp();
    this.virtualizer?.cleanUp();
    this.virtualizer = undefined;
    this.file = undefined;
    this.diff = undefined;
    this.root.replaceChildren();
    this.root.scrollTop = 0;
  }
  clear() {
    this.location = undefined;
    this.marker?.remove();
    this.marker = undefined;
  }
  private options() {
    return {
      preferredHighlighter: "highlights" as const,
      theme: themes,
      themeType: this.dark ? ("dark" as const) : ("light" as const),
      disableFileHeader: true,
      overflow: this.wrap ? ("wrap" as const) : ("scroll" as const),
      disableErrorHandling: true,
      onPostRender: () => this.point(),
    };
  }
  fileView(path: string, text: string, plain = false) {
    this.reset();
    if (plain || !small(text)) {
      this.root.append(el("pre", "plain", text));
      return;
    }
    try {
      this.file = new CodeFile({
        ...this.options(),
        onTokenClick: (token, event) => {
          if (!this.editing && !window.getSelection()?.toString() && token.tokenText.trim())
            this.onToken?.(
              token.lineNumber,
              token.lineCharStart + 1,
              event.metaKey || event.ctrlKey ? event.altKey : undefined,
            );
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
    this.root.append(el("pre", "plain", patch));
  }
  async edit(path: string, text: string) {
    const generation = this.generation;
    const { Editor } = await import("@pierre/diffs/edit");
    if (generation !== this.generation) return;
    const top = this.root.scrollTop;
    this.reset();
    const current = this.generation;
    const options = { ...this.options(), useTokenTransformer: true };
    if (small(text)) this.file = new CodeFile(options);
    else {
      this.virtualizer = new Virtualizer();
      this.virtualizer.setup(this.root);
      this.file = new VirtualizedFile(options, this.virtualizer);
    }
    this.file.render({ file: { name: path, contents: text }, containerWrapper: this.root });
    try {
      await this.file.prepareForEditing();
      if (this.generation !== current) return;
      const editor = new Editor("file", {
        historyMaxEntries: 60,
        onChange: () => {
          if (this.editor === editor) this.onEdit?.(editor.getText());
        },
      });
      this.finish = editor.edit(this.file);
      if (editor.getText() !== text) throw Error("unsupported");
      this.editor = editor;
      this.root.scrollTop = top;
      editor.focus({ preventScroll: true });
    } catch (error) {
      if (current === this.generation) this.fileView(path, text, true);
      throw error;
    }
  }
  compare(name: string, saved: string, draft: string) {
    this.reset();
    if (!small(saved) || !small(draft)) {
      this.root.append(el("pre", "plain", saved), el("hr"), el("pre", "plain", draft));
      return;
    }
    this.diff = new FileDiff({ ...this.options(), diffStyle: "unified" });
    this.diff.render({
      oldFile: { name, contents: saved },
      newFile: { name, contents: draft },
      containerWrapper: this.root,
    });
  }
  private get shadow() {
    return this.root.querySelector("diffs-container")?.shadowRoot;
  }
  show(target: Target) {
    this.location = target;
    requestAnimationFrame(() => this.point(true));
  }
  private point(scroll = false) {
    const target = this.location;
    if (!target?.from) return;
    const host = this.root.getBoundingClientRect();
    const matches: DOMRect[] = [];
    const side = target.side === "old";
    const pre = this.root.querySelector("pre");
    if (pre && target.kind === "file") {
      const body = pre.firstChild;
      if (!body) return;
      const range = document.createRange(),
        lines = (body.textContent ?? "").split("\n");
      if (target.from > lines.length) return;
      const before = lines.slice(0, target.from - 1).join("\n").length + Number(target.from > 1);
      range.setStart(body, before);
      range.setEnd(body, lines.slice(0, target.to ?? target.from).join("\n").length);
      matches.push(range.getBoundingClientRect());
    } else {
      for (const node of this.shadow?.querySelectorAll<HTMLElement>("[data-content] [data-line]") ??
        []) {
        const type = node.dataset.lineType;
        if (side ? type === "change-addition" : type === "change-deletion") continue;
        const line = Number(
          side && type === "context"
            ? (node.dataset.altLine ?? node.dataset.line)
            : node.dataset.line,
        );
        if (line >= target.from && line <= (target.to ?? target.from))
          matches.push(node.getBoundingClientRect());
      }
    }
    if (!matches.length) return;
    const y = Math.min(...matches.map((r) => r.top)) - host.top + this.root.scrollTop;
    const height =
      Math.max(...matches.map((r) => r.bottom)) - Math.min(...matches.map((r) => r.top));
    const marker = (this.marker ??= el("div", "pointer"));
    marker.title = target.agent || say("An agent pointed here.");
    marker.setAttribute("aria-label", marker.title);
    marker.style.top = y - 2 + "px";
    marker.style.height = height + 4 + "px";
    if (!marker.parentNode) this.root.append(marker);
    if (scroll) this.root.scrollTop = y - this.root.clientHeight * 0.35;
  }
  find(text: string, next: number) {
    const hits = Array.from(
      this.shadow?.querySelectorAll<HTMLElement>("[data-content] [data-line]") ?? [],
    ).filter((n) => n.textContent?.toLocaleLowerCase().includes(text.toLocaleLowerCase()));
    if (!hits.length) {
      report("No matches");
      return;
    }
    const node = hits[((next % hits.length) + hits.length) % hits.length]!;
    node.scrollIntoView({ block: "center" });
    node.animate([{ backgroundColor: "#e29b5666" }, { backgroundColor: "transparent" }], 900);
  }
}
