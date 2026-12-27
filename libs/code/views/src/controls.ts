import type { Options, Route, Status, Target } from "./bridge";
import type { Surface } from "./editor/surface";
import type { Locations, Page } from "./repository/files";
import { action, attempt, el, icon, line, mac, nameOf, panel, report, sheet } from "./ui";
import { say } from "./words";

export const workspace = document.querySelector("main")!;
// Up to this width the code has the whole page and the list opens over it.
export const narrow = matchMedia("(max-width: 620px)");
const header = document.querySelector("header")!;
const review = document.getElementById("review")!;
const waiting = document.getElementById("waiting")!;
const notice = document.getElementById("notice")!;

export function toolbar(
  page: Page,
  status: Status | undefined,
  history: Locations,
  actions: {
    open(route: Route, step?: number): Promise<void>;
    toggle(): void;
    find(): void;
    more(): void;
    stage?: () => Promise<void>;
    staging: boolean;
  },
) {
  const { route, file, diff, index } = page;
  const { path } = route;
  header.replaceChildren(icon("sidebar", "Files and changes", actions.toggle));
  for (const step of [-1, 1]) {
    const item = history.adjacent(step);
    if (!item) continue;
    const go = attempt(() => actions.open(item, step));
    header.append(step < 0 ? icon("back", "Back", go) : icon("forward", "Forward", go));
  }

  const text = el("strong", "cut grow", path ? nameOf(path) : status?.name);
  text.title = path ?? "";
  if (path?.includes("/"))
    text.prepend(el("span", "directory", path.slice(0, path.lastIndexOf("/") + 1)));
  if (path) header.append(sheet());
  header.append(text);

  if (path) {
    const entry = status?.files.find((item) => item.path === path);
    if (file) header.append(icon("search", "Find", actions.find));
    if (
      diff &&
      !route.commit &&
      actions.stage &&
      !diff.truncated &&
      index &&
      index === status?.index &&
      (diff.patch || entry?.unstaged === "U")
    )
      header.append(action(route.staged ? "Unstage" : "Stage", attempt(actions.stage), "raised"));

    const deleted = (entry?.unstaged || entry?.staged) === "D";
    if ((file && entry) || (diff && (route.commit || !deleted))) {
      const next: Route = diff
        ? { kind: "file", path }
        : { kind: "diff", path, staged: !entry?.unstaged };
      const label = route.commit ? "Working tree" : "Changes";
      const key = icon(
        route.commit ? "doc" : "diff",
        label,
        attempt(() => actions.open(next)),
      );
      key.classList.add("open-file");
      if (!route.commit) {
        key.classList.toggle("chosen", !!diff);
        key.setAttribute("aria-pressed", String(!!diff));
      }
      key.append(el("span", "cut", say(label)));
      header.append(key);
    }
  }
  header.append(icon("more", "More", actions.more));
  if (actions.staging) for (const node of header.querySelectorAll("button")) node.disabled = true;
}

// The answer to the save shortcut. What is typed is written without it.
export function saved() {
  header.querySelector(".saved")?.remove();
  const done = el("small", "saved", say("Saved"));
  header.querySelector("strong")?.after(done);
  setTimeout(() => done.remove(), 1800);
}

export function showPage(surface: Surface, page: Page) {
  const { route, file, diff, revision, error } = page;
  const path = route.path;
  review.replaceChildren();
  if (file && path) surface.source(path, file.text, file.editable);
  else if (diff) {
    review.append(
      el("strong", "cut grow", revision?.subject ?? say(route.staged ? "Staged" : "Working tree")),
    );
    if (revision) {
      const meta = el("small", "cut", revision.oid.slice(0, 8) + " · " + revision.author);
      meta.title = new Date(revision.time * 1000).toLocaleString();
      review.append(meta);
    }
    const hunks = surface.patchView(diff.patch);
    if (!diff.truncated && hunks) {
      let plus = 0,
        minus = 0;
      for (const hunk of hunks) {
        plus += hunk.additionLines;
        minus += hunk.deletionLines;
      }
      if (plus) review.append(el("small", "additions", "+" + plus));
      if (minus) review.append(el("small", "deletions", "−" + minus));
      review.append(
        action(surface.split ? "Unified" : "Split", () => {
          const anchor = surface.capture();
          surface.split = !surface.split;
          showPage(surface, page);
          surface.restore(anchor);
        }),
      );
    }
    if (diff.truncated) report("Only part of this diff is shown.");
  } else {
    surface.reset();
    surface.root.append(
      el("p", "empty", say(error ?? (route.kind === "file" ? "Select a file" : "No changes"))),
    );
  }
}

export function shortcuts(
  surface: Surface,
  actions: {
    save: () => Promise<void>;
    quick: () => void;
    find: () => void;
    toggle: () => void;
    dismiss: () => void;
    active: () => void;
  },
) {
  const modified = (e: KeyboardEvent) => (mac ? e.metaKey : e.ctrlKey);
  window.addEventListener(
    "keydown",
    (event) => {
      if (
        !modified(event) ||
        (event.key.toLowerCase() !== "s" && event.code !== "KeyS") ||
        event.altKey ||
        event.shiftKey ||
        event.isComposing
      )
        return;
      event.preventDefault();
      if (!panel.open && !event.repeat) attempt(actions.save)();
    },
    true,
  );
  window.addEventListener("keydown", (e) => {
    if (panel.open) return;
    // The editor takes Escape for itself and marks it handled. It still closes
    // what the page has open, and with nothing open it leaves the code.
    if (e.key === "Escape") {
      const bar = document.getElementById("find");
      if (narrow.matches && !workspace.classList.contains("collapsed")) actions.toggle();
      else if (bar || !notice.hidden || surface.pointing) {
        bar?.remove();
        surface.clear();
        report();
      } else surface.leave();
      return;
    }
    if (e.defaultPrevented) return;
    if (e.key === "F12" && surface.editing) {
      e.preventDefault();
      surface.jump(e.altKey);
    } else if (modified(e)) {
      const fn = (
        {
          p: actions.quick,
          b: actions.toggle,
          f: surface.editing ? undefined : actions.find,
        } as Record<string, () => void>
      )[e.key.toLowerCase()];
      if (fn) {
        e.preventDefault();
        fn();
      }
    }
  });
  for (const key of ["pointerdown", "wheel", "keydown"])
    window.addEventListener(key, actions.active, { passive: true });
  document.querySelector("section")?.addEventListener("click", (event) => {
    if (event.target === event.currentTarget && narrow.matches) actions.dismiss();
  });
  document.getElementById("list")?.addEventListener("click", (event) => {
    if (
      narrow.matches &&
      event
        .composedPath()
        .some((part) => part instanceof HTMLElement && part.dataset.itemType === "file")
    )
      actions.dismiss();
  });
}

// Agent requests are independent of file notifications. Only an explicit
// reveal may navigate; changes to an open file never change the route.
export class Reveals {
  requested?: Target;
  private pending?: Target;
  private away?: { target: Target; since: number };
  private seen = 0;
  constructor(
    private options: Options,
    private take: (target: Target) => void,
  ) {
    this.requested = options.target;
  }
  accept(target: Target, force: boolean) {
    return force || target.at > Math.max(this.seen, this.pending?.at ?? 0);
  }
  // "cd elsewhere && kodosi ide file …" asks before the session has moved.
  // Keep that request for the few seconds the move can take.
  elsewhere(target: Target) {
    this.away = { target, since: performance.now() };
  }
  arrive(root: string) {
    const kept = this.requested?.root === root ? this.requested : undefined;
    const { target, since = 0 } = this.away ?? {};
    this.away = undefined;
    this.hold();
    this.requested =
      kept ?? (target?.root === root && performance.now() - since < 5000 ? target : undefined);
  }
  // A request that waits says so in the page, where the person is looking,
  // and can be taken or dismissed there. The app marks the Code tab as well.
  hold(target?: Target) {
    this.requested = undefined;
    this.pending = target;
    this.options.pending?.(target ?? null);
    waiting.hidden = !target;
    if (!target) return;
    const item = target.path
      ? nameOf(target.path) + (target.from ? ":" + target.from : "")
      : (target.commit?.slice(0, 8) ?? "");
    const text = say(
      target.agent ? "{agent} wants to show {item}" : "An agent wants to show {item}",
    )
      .replace("{agent}", () => target.agent ?? "")
      .replace("{item}", () => item);
    line(waiting, text, () => this.shown(target), [action("Show", () => this.take(target))]);
  }
  // The person saw it or sent it away. Neither this page nor the next one
  // offers it again.
  shown(target: Target) {
    if (target.at === 0) return;
    this.seen = Math.max(this.seen, target.at);
    this.options.handled?.(target.at);
    this.hold();
  }
}
