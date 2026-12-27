import type { Asked, Target, Tools } from "@notes/contract";
import { say } from "@notes/words";
import { button, composingKey, isOpen, label, make, pickRow, popover, toolButton } from "../dom";
import { agentMark, glyph, icon, mark } from "../signs";
import { AskLine } from "./askline";
import type { Subject } from "./subject";

interface Hooks {
  /** Sends a question. Says whether it is on its way. */
  ask(target: Target, words: string, sketch: boolean): Promise<boolean>;
  /** Sends a question that failed once more, as it was, to the one that the page names now. */
  again(id: string, target: string): void;
  /** The person needs a question no more. */
  done(id: string): void;
  open?: ((ask: Asked) => void) | undefined;
  newSession?: (() => void) | undefined;
  /** The person changed the bar or the kind of answer they want. */
  wished(): void;
  changed(): void;
}

type Phase = "working" | "waits" | "failed";

/** A question, and what is said of it. */
interface Row {
  readonly ask: Asked;
  readonly phase: Phase;
  readonly words: string;
  /** The key that sends it once more. It waits while there is nobody for the question. */
  readonly again?: { readonly words: string; readonly target: string | undefined };
}

/** `agent` is the one that was asked, if it can still be asked, and `other` the one that stands on the bar. */
function rowOf(ask: Asked, agent: Target | undefined, other: Target | undefined): Row {
  const { name } = ask;
  const doing = agent?.doing;
  if (ask.state === "failed") {
    const words = agent || !other ? say("Try again") : say("Ask {name}", { name: other.name });
    return { ask, phase: "failed", words: ask.why, again: { words, target: (agent ?? other)?.id } };
  }
  if (ask.state === "inChat") return { ask, phase: "failed", words: ask.why };
  if (doing === "waits") return { ask, phase: "waits", words: say("{name} needs you", { name }) };
  // An agent that does nothing now has not read the question yet.
  const works = doing === "works";
  const words = works ? say("{name} is working…", { name }) : say("Waiting for {name}…", { name });
  return { ask, phase: "working", words };
}

/**
 * The one place to ask an agent, at the foot of the page. The page goes with the question, so a press on
 * Ask is enough. The questions that are open stand above, and the folded bar still names the agent.
 */
export class Dock {
  readonly root = make("section", "dock");
  readonly agents = popover("dock-agents", say("Agents"), () => this.drawAgents(), "dock-pop");

  private readonly card = make("div", "dock-card float");
  private readonly list = make("div", "dock-asks");
  private readonly long = make(
    "p",
    "dock-long",
    say("This text is too long. Only its beginning fits."),
  );
  private readonly agentKey = button("dock-agent");
  private readonly agentName = make("span", "clip");
  private readonly line: AskLine;
  private readonly sketchKey = button("dock-sketch");
  private readonly openKey = button("dock-k float");
  private readonly openLabel = make("span", "clip");
  private readonly subject: Subject;
  private readonly hooks: Hooks;
  private folded = false;

  private targets: readonly Target[] = [];
  private last: string | undefined;
  /** Whom the person sees on the bar. When that agent is gone, nobody else gets the question. */
  private chosen: Target | undefined;
  private picked = false;
  /** Who could be asked before the person started a session from here. The next new one is theirs. */
  private before: ReadonlySet<string> | undefined;
  private asks: readonly Asked[] = [];
  /** What the rows were drawn from. */
  private drawn = "[]";
  private leaf = "";

  constructor(subject: Subject, hooks: Hooks) {
    this.subject = subject;
    this.hooks = hooks;
    this.root.setAttribute("aria-label", say("Ask an agent"));
    this.long.hidden = true;
    this.agentKey.append(mark(), this.agentName, glyph("down"));
    this.agentKey.addEventListener("click", () => {
      if (!this.targets.length) this.start();
    });
    this.agents.addEventListener("click", () => this.agents.hidePopover());
    this.line = new AskLine(this.root, {
      hint: () => this.hint,
      ready: (typed) => !!this.target && (typed || !subject.isEmpty),
      send: (words) => hooks.ask(this.target!, words, this.sketch),
      sent: () => subject.release(),
      changed: () => hooks.changed(),
    });
    const { words, key } = this.line;
    words.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || composingKey(event)) return;
      event.preventDefault();
      event.stopPropagation();
      words.blur();
    });
    this.sketchKey.append(glyph("sketch"), make("span", "", say("Sketch")));
    this.sketch = false;
    label(this.sketchKey, say("Answer with a sketch"));
    this.sketchKey.addEventListener("click", () => {
      this.sketch = !this.sketch;
      this.hooks.wished();
    });
    const foldKey = toolButton("tool dock-fold", "fold", say("Put away"));
    foldKey.addEventListener("click", () => this.chooseFolded(true));
    this.openKey.append(mark(), this.openLabel);
    this.openKey.hidden = true;
    this.openKey.addEventListener("click", () => this.chooseFolded(false));

    const bar = make("div", "dock-bar");
    bar.append(this.agentKey, make("span", "sep"), words, this.sketchKey, key, foldKey);
    this.card.append(this.list, this.long, bar);
    this.root.append(this.card, this.openKey);
    this.draw();
  }

  get kept(): Pick<Tools, "sketch" | "folded"> {
    return { sketch: this.sketch, folded: this.folded };
  }

  restore({ sketch, folded }: Tools, focused: boolean): void {
    this.sketch = sketch;
    this.folded = folded;
    this.focusMode(focused);
  }

  /** Temporarily folding the bar with the other tools leaves the person's choice alone. */
  focusMode(focused: boolean): void {
    this.fold(focused || this.folded);
  }

  private chooseFolded(folded: boolean): void {
    this.fold(folded);
    if (this.folded === folded) return;
    this.folded = folded;
    this.hooks.wished();
  }

  private fold(folded: boolean): void {
    if (this.card.hidden === folded) return;
    this.root.toggleAttribute("data-folded", folded);
    this.openKey.hidden = !folded;
    this.card.hidden = folded;
    this.fit();
    this.refresh();
    this.hooks.changed();
  }

  focus(): void {
    this.chooseFolded(false);
    this.line.focus();
  }

  get hasKeyboard(): boolean {
    return this.line.hasKeyboard;
  }

  /** Others can be asked now, or do something else. */
  offer(targets: readonly Target[], last: string | undefined): void {
    const { before, chosen } = this;
    const started = before && targets.find(({ id }) => !before.has(id));
    if (started) this.before = undefined;
    [this.targets, this.last] = [targets, last];
    // After a start the one asked last can come later than the others. Whom the person picked or writes to stays.
    const late = this.picked || this.line.words.value ? undefined : this.find(last);
    this.picked ||= !!started;
    this.chosen = started ?? late ?? this.find(chosen?.id) ?? chosen ?? this.usual;
    if (isOpen(this.agents)) this.drawAgents();
    this.draw();
  }

  /** A person who comes back finds an agent that is there. */
  renew(): void {
    this.chosen = this.target ?? this.usual;
    this.draw();
  }

  /** Another page is in front. */
  show(leaf: string): void {
    this.leaf = leaf;
    this.subject.release();
    this.draw();
  }

  /** Takes the questions that are open, about all pages. */
  take(asks: readonly Asked[]): void {
    this.asks = asks;
    this.draw();
  }

  private find(id: string | undefined): Target | undefined {
    return this.targets.find((target) => target.id === id);
  }

  /** The agent that was asked last, or else the first one. */
  private get usual(): Target | undefined {
    return this.find(this.last) ?? this.targets[0];
  }

  /** Whom a question can go to now. */
  private get target(): Target | undefined {
    return this.find(this.chosen?.id);
  }

  private pick(target: Target): void {
    [this.chosen, this.picked] = [target, true];
    this.draw();
  }

  /** Whether an answer should be a sketch. */
  private get sketch(): boolean {
    return this.sketchKey.getAttribute("aria-pressed") === "true";
  }

  private set sketch(on: boolean) {
    this.sketchKey.setAttribute("aria-pressed", String(on));
  }

  private draw(): void {
    this.drawAsks();
    const { target, chosen, targets } = this;
    const { newSession } = this.hooks;
    this.root.hidden = !chosen && !newSession && !this.list.childElementCount;
    const name = chosen?.name ?? say("New session…");
    if (this.agentName.textContent !== name) this.agentName.textContent = name;
    label(this.agentKey, name);
    const open = target
      ? say("Ask {name}", { name })
      : chosen
        ? say("Choose another agent")
        : say("Ask an agent");
    if (this.openLabel.textContent !== open) {
      this.openLabel.textContent = open;
      label(this.openKey, open);
    }
    this.agentKey.toggleAttribute("data-gone", !!chosen && !target);
    this.agentKey.disabled = targets.length <= (target ? 1 : 0) && !newSession;
    if (targets.length) this.agentKey.setAttribute("popovertarget", this.agents.id);
    else this.agentKey.removeAttribute("popovertarget");
    this.refresh();
  }

  private get hint(): string {
    if (this.chosen && !this.target) return say("Choose another agent");
    return this.subject.isPart ? say("Ask about this part") : say("Ask about this page");
  }

  /** What the question is about may be something else now, or there may be one. This runs for each letter. */
  refresh(): void {
    if (this.card.hidden) return;
    this.line.refresh();
    this.long.hidden = !this.subject.isLong;
  }

  send(): Promise<void> {
    return this.line.send();
  }

  fit(): void {
    this.line.fit();
  }

  private start(): void {
    this.before = new Set(this.targets.map(({ id }) => id));
    this.hooks.newSession?.();
  }

  private drawAgents(): void {
    const rows = this.targets.map((target) => {
      const { name, about, agent, doing } = target;
      const sign = agent ? agentMark(agent) : icon("dosi");
      const row = pickRow(sign, name, about, () => this.pick(target));
      if (doing !== "nothing") row.append(make("span", `pick-dot ${doing}`));
      if (target === this.target) row.append(icon("check"));
      row.setAttribute("aria-current", String(target === this.target));
      return row;
    });
    if (this.hooks.newSession)
      rows.push(pickRow(icon("plus"), say("New session…"), "", () => this.start()));
    this.agents.replaceChildren(...rows);
  }

  private drawAsks(): void {
    // An answer that has no page tells so on every one.
    const rows = this.asks
      .filter(({ leaf, state }) => leaf === this.leaf || state === "inChat")
      .map((ask) => {
        const agent = this.targets.find(({ session }) => session === ask.session);
        return rowOf(ask, agent, this.target);
      });
    // A key that somebody presses stays under the finger as long as its row says the same.
    const drawn = JSON.stringify(rows);
    if (drawn === this.drawn) return;
    this.drawn = drawn;
    this.list.replaceChildren(...rows.map((row) => this.row(row)));
    // Folded away, the K tells what needs the person most.
    const phases = new Set(rows.map(({ phase }) => phase));
    const worst = (["failed", "waits", "working"] as const).find((phase) => phases.has(phase));
    if (worst) this.openKey.dataset.phase = worst;
    else delete this.openKey.dataset.phase;
    this.hooks.changed();
  }

  private row({ ask, phase, words, again }: Row): HTMLElement {
    const { id, state } = ask;
    const row = make("div", "dock-row");
    row.dataset.phase = phase;
    row.setAttribute("role", "status");
    row.append(make("span", "dock-state"), make("span", "dock-said", words));
    const act = (name: string, run: () => void) => {
      const key = button("dock-act", name);
      key.addEventListener("click", run);
      row.append(key);
      return key;
    };
    const { open, done } = this.hooks;
    if (open) act(say("Open chat"), () => open(ask));
    if (again) {
      const { target } = again;
      act(again.words, () => target && this.hooks.again(id, target)).disabled = !target;
    }
    const stop =
      state === "working"
        ? toolButton("tool dock-stop", "stop", say("Stop"))
        : toolButton("tool dock-stop", "close", say("Dismiss"));
    stop.addEventListener("click", () => done(id));
    row.append(stop);
    return row;
  }
}
