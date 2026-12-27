/** Run after a quiet interval. The first call sets the maximum delay with `within`. */
export class Soon {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private by = 0;
  private readonly run: () => void;

  constructor(run: () => void) {
    this.run = run;
  }

  get waits(): boolean {
    return this.timer !== undefined;
  }

  in(quiet: number, within = quiet): void {
    const now = performance.now();
    this.by = this.waits ? Math.min(this.by, now + within) : now + within;
    clearTimeout(this.timer);
    this.timer = setTimeout(
      () => {
        this.timer = undefined;
        this.run();
      },
      Math.min(quiet, this.by - now),
    );
  }

  cancel(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
  }
}

/** Answers that somebody waits for, by name. */
export class Waits<T = boolean> {
  private readonly waiting = new Map<string, Set<(answer?: T) => void>>();

  get names(): Iterable<string> {
    return this.waiting.keys();
  }

  /** The answer, or nothing if it does not come in that time. */
  for(name: string, patience: number): Promise<T | undefined> {
    return new Promise((resolve) => {
      const all = this.waiting.get(name) ?? new Set();
      const done = (answer?: T) => {
        clearTimeout(timer);
        all.delete(done);
        if (!all.size) this.waiting.delete(name);
        resolve(answer);
      };
      const timer = Number.isFinite(patience) ? setTimeout(() => done(), patience) : undefined;
      this.waiting.set(name, all.add(done));
    });
  }

  tell(name: string, answer: T): void {
    for (const done of this.waiting.get(name) ?? []) done(answer);
  }
}
