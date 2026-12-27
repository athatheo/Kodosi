import type { FileMeta, Stroke } from "@notes/contract";
import { say } from "@notes/words";
import { base64ToBytes, bytesToBase64 } from "./book/attachments";
import type { Book } from "./book/book";
import { dateOf, dayOf, format } from "./dates";
import { inkPicture } from "./ink/picture";
import type { Box } from "./ink/shapes";
import type { Editor } from "./page/editor";
import { nameFiles, plainTextOf } from "./page/lines";
import { pagePictures } from "./page/picture";
import type { SharePayload } from "./share";

/** What the app does with things from the notes. */
export interface Sink {
  copy(text: string): Promise<void>;
  readonly reportSketch?: (() => void) | undefined;
  readonly close?: (() => void) | undefined;
  /** Opens the chat of a session, or of Dosi without one. */
  readonly openChat?: ((session: string | undefined) => Promise<boolean>) | undefined;
  readonly saveFile?: ((file: { name: string; mime: string; data: string }) => void) | undefined;
  readonly showFile?: ((path: string) => Promise<boolean> | boolean | void) | undefined;
}

const LOWERS_AFTER = 320;
const COPIED_FOR = 1200;

/** A name that every system takes for a file. */
function fileName(title: string): string {
  const name = title.replace(/[\\/:*?"<>|\p{Cc}]+/gu, "-").trim();
  return [...name].slice(0, 60).join("");
}

/** What goes out of the notes: copies, files, pictures, and words for agents. */
export class Outgoing {
  private savingInk = false;
  private lowering: ReturnType<typeof setTimeout> | undefined;
  private readonly copied = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();
  private readonly book: Book;
  private readonly editor: Editor;
  private readonly paper: HTMLElement;
  private readonly sink: Sink;
  private readonly tell: (words: string) => void;

  constructor(
    book: Book,
    editor: Editor,
    paper: HTMLElement,
    sink: Sink,
    tell: (words: string) => void,
  ) {
    this.book = book;
    this.editor = editor;
    this.paper = paper;
    this.sink = sink;
    this.tell = tell;
  }

  /** The words that the person selected on the page or in its name. */
  get selection(): string {
    const words = this.editor.caret.selectedText().trim();
    const native = getSelection();
    if (words || !native?.anchorNode) return words;
    return this.editor.scroller?.contains(native.anchorNode) ? native.toString().trim() : "";
  }

  selected(words = this.selection): SharePayload {
    return this.payload(this.editor.leaf, words);
  }

  /** What a page is called where it does not show itself. One without a name goes by its first words. */
  title(leaf = this.editor.leaf): string {
    const page = this.book.page(leaf);
    if (page) return page.name.trim() || this.book.summary(leaf)?.title || say("Note");
    const day = format(dateOf(leaf.slice(4)), { dateStyle: "medium" });
    return `${say("Daily note")} (${day})`;
  }

  note(leaf = this.editor.leaf): SharePayload {
    return this.payload(leaf, this.words(leaf));
  }

  /** All that is written on a page, below its name if it has one. */
  private words(leaf: string): string {
    const words = this.book.body(leaf).text.trim();
    const named = this.book.page(leaf)?.name.trim();
    return named ? `# ${named}\n\n${words}` : words;
  }

  private payload(leaf: string, words: string): SharePayload {
    const { files } = this.book.body(leaf);
    const text = nameFiles(words, (id) => files[id]?.name).trim();
    return { title: this.title(leaf), text, plainText: plainTextOf(text) };
  }

  /** The page for an agent as it is written, or a part of it. It also hears where a file lies. */
  forAgent(chosen: string): string {
    const { text, files } = this.book.body(this.editor.leaf);
    const words = nameFiles(chosen || text, (id) => {
      const { name, localPath } = files[id] ?? {};
      return localPath ? `${name} (${localPath})` : name;
    });
    // Room for handwriting is empty lines, which say nothing to an agent.
    return words.trim().replace(/\n{3,}/g, "\n\n");
  }

  /** A note that may have to be read first. */
  async read(leaf: string): Promise<SharePayload | undefined> {
    const payload = (await this.book.read(leaf)) ? this.note(leaf) : undefined;
    if (payload?.text) return payload;
    this.tell(say("This note is empty."));
    return undefined;
  }

  /** Opens the chat of an agent. The person hears when that did not work. */
  async openChat(session: string | undefined, name: string): Promise<void> {
    const opened = await this.sink.openChat?.(session).catch(() => false);
    if (!opened) this.tell(say("Could not open the chat with {name}.", { name }));
  }

  /** Gives a file to the app, or to the browser when there is none. */
  private save(name: string, mime: string, data: string): void {
    if (this.sink.saveFile) {
      this.sink.saveFile({ name, mime, data });
      return;
    }
    const url = URL.createObjectURL(new Blob([base64ToBytes(data)], { type: mime }));
    const link = document.createElement("a");
    link.href = url;
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    this.tell(say("Exported {name}", { name }));
  }

  export({ title, text }: SharePayload): void {
    const name = fileName(title).replace(/(\.md)?$/, ".md");
    this.save(name, "text/markdown", bytesToBase64(new TextEncoder().encode(text)));
  }

  saveAttachment(id: string, { name, mime }: FileMeta): void {
    const file = this.book.files.get(id);
    if (file) this.save(name, mime, file.data);
  }

  async showAttachment(path: string): Promise<void> {
    if ((await this.sink.showFile?.(path)) === false)
      this.tell(say("This file is not on this computer."));
  }

  /** The page or a part of it, as an agent looks at it, in at most so many letters. */
  pictures(most: number, part?: Box): Promise<string[] | undefined> {
    return pagePictures(this.editor, this.paper, most, part);
  }

  async saveInk(strokes: readonly Stroke[]): Promise<void> {
    if (!strokes.length || this.savingInk) return;
    this.savingInk = true;
    const { leaf } = this.editor;
    const day = leaf.startsWith("day:") ? leaf.slice(4) : dayOf(new Date());
    const name = `${fileName(this.book.page(leaf)?.name || day)}.png`;
    const png = await inkPicture(this.editor.pad, this.paper, strokes).catch(() => undefined);
    if (png) this.save(name, "image/png", png);
    else this.tell(say("Could not save the drawing."));
    this.savingInk = false;
  }

  /** Copies, and then lets the app put the notes away. */
  async copy(text: string, key?: HTMLElement): Promise<void> {
    if (!(await this.toClipboard(text, key)) || !this.sink.close) return;
    clearTimeout(this.lowering);
    this.lowering = setTimeout(this.sink.close, LOWERS_AFTER);
  }

  /** The notes show again, so they stay. */
  stay(): void {
    clearTimeout(this.lowering);
  }

  async toClipboard(text: string, key?: HTMLElement): Promise<boolean> {
    if (!text.trim()) return false;
    try {
      await this.sink.copy(text);
    } catch {
      this.tell(say("Could not copy"));
      return false;
    }
    this.tell(say("Copied"));
    if (key) {
      key.dataset.copied = "";
      clearTimeout(this.copied.get(key));
      this.copied.set(
        key,
        setTimeout(() => delete key.dataset.copied, COPIED_FOR),
      );
    }
    return true;
  }
}
