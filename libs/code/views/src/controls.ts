import type { Options, Route, Target } from "./bridge";
import { type Surface, small } from "./editor/surface";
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

export function title(
  route: Route,
  name: string,
  history: Locations,
  back: (step: number) => void,
  toggle: () => void,
) {
  header.replaceChildren(icon("sidebar", "Files and changes", toggle));
  if (history.adjacent(-1)) header.append(icon("back", "Back", () => back(-1)));
  if (history.adjacent(1)) header.append(icon("forward", "Forward", () => back(1)));
  const path = route.path;
  const text = el("strong", "cut grow", path ? nameOf(path) : name);
  text.title = path ?? "";
  if (path?.includes("/"))
    text.prepend(el("span", "directory", path.slice(0, path.lastIndexOf("/") + 1)));
  if (path) header.append(sheet());
  header.append(text);
  return header;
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
    if (!diff.truncated && small(diff.patch)) {
      const hunk = diff.patch.indexOf("\n@@ ");
      if (hunk >= 0) {
        const body = diff.patch.slice(hunk);
        const plus = body.match(/^\+/gm)?.length ?? 0,
          minus = body.match(/^-/gm)?.length ?? 0;
        if (plus) review.append(el("small", "additions", "+" + plus));
        if (minus) review.append(el("small", "deletions", "−" + minus));
      }
      review.append(
        action(surface.split ? "Unified" : "Split", () => {
          const anchor = surface.capture();
          surface.split = !surface.split;
          showPage(surface, page);
          surface.restore(anchor);
        }),
      );
    }
    surface.patchView(diff.patch);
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
