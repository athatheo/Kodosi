const PAUSE = 500;
const AT_WORK = 5000;

export type Written = "written" | "lost" | "kept" | "failed";

// Pierre owns the buffer. A save holds a snapshot only until the host replies.
// Further keystrokes belong to the next write.
export class Autosave {
  typed = false;
  failed = false;
  private lastKey = -Infinity;
  private pause?: ReturnType<typeof setTimeout>;
  private running?: Promise<Written>;

  constructor(
    private readonly text: () => string | undefined,
    private readonly write: (text: string) => Promise<Written>,
    private readonly changed: () => void,
  ) {}

  get saving() {
    return !!this.running;
  }
  get pending() {
    return this.typed || this.saving;
  }
  get atWork() {
    return this.pending || performance.now() - this.lastKey < AT_WORK;
  }

  edited() {
    this.typed = true;
    this.lastKey = performance.now();
    this.wait();
  }
  private wait() {
    clearTimeout(this.pause);
    this.pause = setTimeout(() => void this.save(), PAUSE);
  }
  forget() {
    clearTimeout(this.pause);
    this.typed = this.failed = false;
  }

  async save(): Promise<Written> {
    clearTimeout(this.pause);
    while (this.running) {
      // A caller waiting for the same save must not retry a refused write.
      const result = await this.running;
      if (result !== "written") return result;
    }
    if (!this.typed) return "written";
    const text = this.text();
    if (text === undefined) {
      this.wait();
      return "kept";
    }
    this.typed = this.failed = false;
    this.running = this.write(text)
      .catch((): Written => "failed")
      .then((result) => {
        this.running = undefined;
        if (result === "kept" || result === "failed") this.typed = true;
        this.failed = result === "failed";
        this.changed();
        return result;
      });
    return this.running;
  }

  // A new edit during navigation keeps the current file open.
  async settle() {
    return (await this.save()) === "written" && !this.pending;
  }

  // Closing the page must also wait for a save started by another caller.
  async flush() {
    while (this.pending) {
      if ((await this.save()) !== "written") return false;
    }
    return true;
  }
}
