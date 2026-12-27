// What is typed goes to the file this long after the last key.
const PAUSE = 500;
// Someone who typed this recently is still at it.
const AT_WORK = 5000;

/** What became of one write. */
export type Written =
  /** The file has the text. */
  | "written"
  /** The file changed on disk meanwhile. The disk wins and is read again. */
  | "lost"
  /** Nothing was written, and waiting mends it: no connection, or a commit runs. */
  | "kept"
  /** Nothing was written, and waiting does not mend it. */
  | "failed";

// What is typed goes to the file half a second after the last key, the pause
// T3 Code uses, and at once when the file or the page is left or the save
// shortcut is pressed. Nothing typed is kept anywhere else: until it is
// written, the editor is its only copy. So `typed` falls in two ways only: a
// write carried the keys, or the disk won and they are dropped. One write runs
// at a time.
export class Autosave {
  /** The editor holds keys that the file does not. */
  typed = false;
  /** Their last write failed, and waiting does not mend it. */
  failed = false;
  private lastKey = -Infinity;
  private pause?: ReturnType<typeof setTimeout>;
  private running?: Promise<Written>;

  constructor(
    /** The editor's text. Nothing while there is no editor. */
    private readonly text: () => string | undefined,
    private readonly write: (text: string) => Promise<Written>,
    /** A write is over. */
    private readonly changed: () => void,
  ) {}

  get saving() {
    return !!this.running;
  }
  /** Someone types here, or did a moment ago. */
  get atWork() {
    return this.typed || this.saving || performance.now() - this.lastKey < AT_WORK;
  }

  /** A key changed the text. */
  edited() {
    this.typed = true;
    this.lastKey = performance.now();
    this.wait();
  }
  private wait() {
    clearTimeout(this.pause);
    this.pause = setTimeout(() => void this.save(), PAUSE);
  }

  /** The disk won, or the file left the page. Nothing typed is owed any more. */
  forget() {
    this.typed = this.failed = false;
    clearTimeout(this.pause);
    this.pause = undefined;
  }

  /**
   * Writes what the editor holds, once the write under way is over. Keys typed
   * during the write stay typed and go with the next one. With nothing typed
   * the answer is that of the write it waited for.
   */
  async save(): Promise<Written> {
    clearTimeout(this.pause);
    this.pause = undefined;
    let last: Written = "written";
    while (this.running) last = await this.running;
    if (!this.typed) return last;
    const text = this.text();
    if (text === undefined) {
      // The keys are in an editor that is being built again. They stay owed.
      this.wait();
      return "kept";
    }
    this.typed = this.failed = false;
    this.running = this.write(text)
      .catch((): Written => "failed")
      .then((result) => {
        // Nothing was written. The keys go with the next write.
        if (result === "kept" || result === "failed") {
          this.typed = true;
          this.failed = result === "failed";
        }
        return result;
      })
      .finally(() => {
        this.running = undefined;
        this.changed();
      });
    return this.running;
  }

  /**
   * One write, before the editor gives way to something else. True when it
   * then holds nothing that the file lacks. A key typed meanwhile makes it
   * false: someone who types stays in the file.
   */
  async settle() {
    await this.save();
    return !this.typed;
  }

  /**
   * Writes until the file has all that was typed, also what is typed
   * meanwhile. False when it cannot be written now.
   */
  async flush() {
    for (;;) {
      const result = await this.save();
      if (result === "kept" || result === "failed") return false;
      if (!this.typed) return true;
    }
  }
}
