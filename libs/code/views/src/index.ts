import "./code.css";
import {
  Bridge,
  type Changes,
  type Options,
  type Route,
  type Status,
  type Target,
  type Theme,
} from "./bridge";
import { narrow, Reveals, saved, shortcuts, showPage, title, workspace } from "./controls";
import { Autosave, type Written } from "./editor/autosave";
import { jumps } from "./editor/jump";
import { navigation } from "./editor/navigation";
import { Surface } from "./editor/surface";
import { configure, rescale } from "./editor/theme";
import type { ScrollAnchor } from "./editor/viewport";
import { CommitDialog } from "./repository/commit";
import { Locations, type Page, readPage } from "./repository/files";
import { Live } from "./repository/live";
import { Sidebar } from "./repository/sidebar";
import { action, attempt, el, explain, icon, modal, panel, report } from "./ui";

import { say } from "./words";

function hosted(options: Options, post: (base64: string) => void) {
  const pipe = new Bridge(post),
    surface = new Surface();
  const reveals = new Reveals(options, (target) => show(target, true));
  let page: Page = { route: { kind: "file" } },
    status: Status | undefined;
  let locations = new Locations(),
    commits = new CommitDialog();
  let generation = 0,
    loading = false,
    writing = false,
    first = true;
  let servers = options.servers;
  let afterHook: Target | undefined;
  let lastInteraction = -Infinity,
    unknownWrite = false;
  const autosave = new Autosave(
    () => surface.content,
    write,
    () => {
      progress();
      void live.flush();
    },
  );
  // The text of a write whose answer the connection took. The file may hold
  // it: nothing more is written until the file was read again.
  let unanswered: string | undefined;
  const committing = () => commits.running || !!status?.committing;
  const plain = () => surface.content ?? page.file?.text ?? page.diff?.patch ?? "";
  const live = new Live(
    pipe,
    () => loading || writing || autosave.saving || commits.running,
    update,
  );
  const sidebar = new Sidebar(
    pipe,
    (route) => attempt(() => open(route))(),
    commit,
    () => live.changed({ git: true }),
    watch,
  );
  const nav = navigation(pipe, surface, (path) => open({ kind: "file", path }));
  const stopJump = jumps(
    pipe,
    surface,
    () => ({ path: page.route.path, file: page.file, generation }),
    () => servers,
    async ({ path, line, column, endColumn }) => {
      const target: Target = {
        kind: "file",
        at: 0,
        root: status!.root,
        from: line,
        to: line,
        startColumn: column - 1,
        endColumn: endColumn === undefined ? undefined : endColumn - 1,
      };
      if (page.file && page.route.path === path) surface.show(target);
      else await open({ kind: "file", path }, undefined, target);
    },
  );

  function watch() {
    const visible = !workspace.classList.contains("collapsed");
    live.watch(
      page.route.commit || page.route.staged ? undefined : page.route.path,
      visible ? sidebar.folders : [],
      visible && sidebar.reviewing,
    );
  }
  function toggle() {
    workspace.classList.toggle("collapsed");
    watch();
  }
  function dismiss() {
    workspace.classList.add("collapsed");
    watch();
  }
  let scrollTimer: number | undefined;
  // The app keeps where Code was. In a file that is the line at the top of the
  // view: when the file opens again the rows above it are not measured, and a
  // distance in pixels would lead to another line.
  function visited({ top, line, offset = 0 }: ScrollAnchor = { top: 0 }) {
    if (!status) return;
    const place = page.route.kind === "file" && line ? { line, offset: Math.round(offset) } : {};
    options.visited?.({ root: status.root, ...page.route, top: Math.round(top), ...place });
  }
  surface.root.addEventListener(
    "scroll",
    () => {
      if (scrollTimer !== undefined) return;
      scrollTimer = window.setTimeout(() => {
        scrollTimer = undefined;
        if (page.route.path) visited(surface.capture());
      }, 120);
    },
    { passive: true },
  );

  function show(target: Target, force = false) {
    if (!target || !reveals.accept(target, force)) return;
    if (!status || !pipe.ready) {
      reveals.requested = target;
      return;
    }
    if (target.root && target.root !== status.root) {
      reveals.elsewhere(target);
      report("The session is in another folder.");
      return;
    }
    if (target.kind === "open") {
      reveals.shown(target);
      return;
    }
    const occupied =
      autosave.atWork ||
      panel.open ||
      window.getSelection()?.toString() ||
      performance.now() - lastInteraction < 700;
    if (writing || (!force && occupied)) {
      reveals.hold(target);
      return;
    }
    reveals.requested = target;
    attempt(() => open(target, undefined, target))();
  }

  async function connect() {
    const token = ++generation;
    live.disconnect();
    stopJump();
    // The first answer of a large checkout can take seconds.
    workspace.setAttribute("aria-busy", "true");
    const next = await pipe.start().finally(() => {
      if (token === generation) workspace.removeAttribute("aria-busy");
    });
    if (token !== generation) return;
    if (status && status.root !== next.root) {
      sidebar.reset();
      locations = new Locations();
      commits = new CommitDialog();
      page = { route: { kind: "file" } };
      afterHook = undefined;
      unknownWrite = false;
      // The folder that the keys were typed in is gone from this page.
      forget();
      reveals.arrive(next.root);
      panel.close();
      surface.reset();
    }
    const last = options.lastRoute;
    if (first && last?.root === next.root) {
      const { top = 0, line, offset, root: _, ...route } = last;
      page = { route };
      if (top || line) locations.remember(route, { top, line, offset });
    }
    const initial = first;
    first = false;
    status = next;
    const target = reveals.requested;
    if (target && (autosave.typed || target.kind === "open")) {
      if (target.kind === "open") reveals.shown(target);
      else reveals.hold(target);
    } else if (target && target.root === next.root) {
      await open(target, undefined, target);
      return;
    }
    if (autosave.typed) {
      // Keys typed while the connection was away. The file is read first: they
      // are written only if the disk still holds what they were typed on.
      sidebar.update(next, page.route, page.revision, true);
      watch();
      report();
      await update({ file: true });
    } else await open(page.route, initial ? undefined : 0);
    await autosave.save();
  }

  // This is the only path from a filesystem notification to the screen.
  // Never gate it on focus, a selection, an open dialog or unsaved keys: the
  // disk always wins.
  async function update(change: Changes) {
    if (!status || !pipe.ready) return;
    const token = generation;
    const current = () => {
      if (token !== generation) return false;
      if (!writing && !autosave.saving) return true;
      live.changed(change);
      return false;
    };
    const { route } = page;
    const wasBusy = !!status.committing;
    if (
      wasBusy ||
      (change.git && (!workspace.classList.contains("collapsed") || route.kind === "diff"))
    ) {
      const next = await pipe.call("status");
      if (!current() || next.root !== status.root) return;
      if (next.committing) {
        temporary();
        return;
      }
      if (!sameStatus(status, next)) {
        status = next;
        sidebar.refresh(next);
        progress();
        header();
      }
    }
    if (!current()) return;
    const file = route.kind === "file" && route.path && change.file;
    // A diff is read again for its file, and for Git only when the index or
    // HEAD moved since: the file is read and hashed whole each time.
    const diff =
      route.kind === "diff" && (change.file || (change.git && page.index !== status.index));
    if (!route.commit && (file || diff || wasBusy)) {
      const next = await readPage(pipe, status, route, page);
      if (!current()) return;
      if (next.file?.committing || next.diff?.committing) {
        temporary();
        return;
      }
      // The file was read: what became of a write without an answer is known.
      const sent = unanswered;
      unanswered = undefined;
      if (unmoved(page, next) || (sent !== undefined && next.file?.text === sent)) {
        // The same bytes, read again once a commit was over. Or the file has
        // the write whose answer the connection took. What was typed since is
        // still owed, now on these bytes.
        page = next;
      } else if (next !== page) {
        const anchor = surface.capture();
        const target = afterHook;
        afterHook = undefined;
        page = next;
        generation++;
        forget();
        paint(anchor);
        point(target);
      }
      if (sent !== undefined) void autosave.save();
    }
    if (change.tree && !workspace.classList.contains("collapsed"))
      await sidebar.refreshFolders(change.directories);
    if (wasBusy) await autosave.save();
  }

  async function open(next: Route, step?: number, target?: Target) {
    if (writing || !status || !pipe.ready) return;
    // What was typed in the file being left is written first. Keys that could
    // not be written keep their file open, and the page says why.
    if (!(await autosave.settle()) || writing || !status || !pipe.ready) {
      stay(target);
      return;
    }
    stopJump();
    const token = ++generation;
    loading = true;
    workspace.setAttribute("aria-busy", "true");
    panel.close();
    document.getElementById("find")?.remove();
    report();
    try {
      if (target?.at && next.kind !== "file") {
        const current = await pipe.call("status");
        if (token !== generation) return;
        status = current;
      }
      const { kind, path, commit, staged } = next;
      const loaded = await readPage(pipe, status, { kind, path, commit, staged });
      if (token !== generation) return;
      // Someone who typed meanwhile stays in their file, and an agent's
      // request waits in the page.
      if (autosave.typed || autosave.saving) {
        stay(target);
        return;
      }
      const old = page.route;
      const anchor = surface.capture();
      if (page.file || page.diff) locations.remember(old, anchor);
      // The same file with other bytes: the disk won here as well.
      if (
        page.file &&
        loaded.file &&
        old.path === path &&
        page.file.version !== loaded.file.version
      )
        forget();
      page = loaded;
      if (narrow.matches && (path || kind !== "file")) workspace.classList.add("collapsed");
      if (target?.at) reveals.shown(target);
      locations.visit(page.route, step);
      const position = locations.position(page.route);
      visited(position);
      if (loaded.file?.committing || loaded.diff?.committing) temporary();
      const transient = !commit && committing();
      afterHook = transient ? target : undefined;
      sidebar.update(status, page.route, page.revision);
      watch();
      paint(target ? undefined : position);
      if (!transient) {
        const same = !target && old.path === path && !!anchor.line && !old.commit && !commit;
        if (same && kind === "file" && old.kind === "diff")
          surface.show({ kind, at: 0, root: status.root, from: anchor.line, to: anchor.line });
        else if (same && kind === "diff" && old.kind === "file" && page.diff) {
          // The same code stays where it was. A line the changes leave out
          // gives way to the first change below it.
          const line = shownFrom(page.diff.patch, anchor.line!);
          if (line)
            surface.restore({ top: 0, line, offset: line === anchor.line ? anchor.offset : 44 });
        } else point(target);
      }
    } catch (error) {
      if (token !== generation) return;
      sidebar.update(status, page.route, page.revision);
      report(
        explain(error),
        action(
          "Retry",
          attempt(() => open(next, step, target)),
        ),
      );
    } finally {
      if (token === generation) {
        loading = false;
        workspace.removeAttribute("aria-busy");
        void live.flush();
      }
    }
  }
  // The page stays where it is. The list shows that, and an agent's request
  // waits in the page.
  function stay(target?: Target) {
    if (status) sidebar.update(status, page.route, page.revision);
    if (target?.at) reveals.hold(target);
  }

  function point(target?: Target) {
    if (!target) return;
    if (target.version && target.version !== (page.file?.version ?? page.diff?.version))
      report("The file changed since the agent pointed here.");
    else if (target.from) surface.show(target);
  }
  function paint(anchor?: ScrollAnchor) {
    stopJump();
    showPage(surface, page);
    if (anchor) surface.restore(anchor);
    header();
    progress();
  }

  function header() {
    const { route, file, diff, index } = page;
    const { path } = route;
    const bar = title(
      route,
      status?.name ?? "",
      locations,
      (step) => {
        const item = locations.adjacent(step);
        if (item) attempt(() => open(item, step))();
      },
      toggle,
    );
    if (path && file) {
      bar.append(icon("search", "Find", find));
      if (changed(path)) bar.append(changesKey(path, false));
    } else if (path && diff) {
      if (
        !route.commit &&
        !committing() &&
        !diff.truncated &&
        index &&
        index === status?.index &&
        (diff.patch || status.files.some((f) => f.path === path && f.unstaged === "U"))
      )
        bar.append(action(route.staged ? "Unstage" : "Stage", attempt(stage), "raised"));
      if (route.commit) {
        const fileKey = icon(
          "doc",
          "Working tree",
          attempt(() => open({ kind: "file", path })),
        );
        fileKey.classList.add("open-file");
        fileKey.append(el("span", "cut", say("Working tree")));
        bar.append(fileKey);
      } else if (changed(path) !== "D") bar.append(changesKey(path, true));
    }
    bar.append(icon("more", "More", more));
    for (const node of bar.querySelectorAll("button")) node.disabled = writing;
  }

  // What Git says about a path in the working tree, or nothing when it is unchanged.
  function changed(path: string) {
    const entry = status?.files.find((f) => f.path === path);
    return entry && (entry.unstaged || entry.staged);
  }
  // One key turns a file's changes on and off, in the same place in both
  // views. It is pressed while the changes show.
  function changesKey(path: string, on: boolean) {
    const staged = !status?.files.find((f) => f.path === path)?.unstaged;
    const key = icon(
      "diff",
      "Changes",
      attempt(() => open(on ? { kind: "file", path } : { kind: "diff", path, staged })),
    );
    key.classList.add("open-file");
    key.classList.toggle("chosen", on);
    key.setAttribute("aria-pressed", String(on));
    key.append(el("span", "cut", say("Changes")));
    return key;
  }

  function copy(text: string) {
    if (options.copy) {
      options.copy(text);
      report("Copied");
    } else
      attempt(async () => {
        await navigator.clipboard.writeText(text);
        report("Copied");
      })();
  }
  // The editor has its own find, which reaches the rows that are not on the
  // screen. A file that is only read uses the page's.
  function find() {
    if (surface.editing) surface.search();
    else nav.find();
  }

  // The disk won, or the folder is gone. Nothing typed is owed any more, and
  // undo cannot bring back what the disk no longer holds: the next save would
  // write it over the newer file.
  function forget() {
    autosave.forget();
    unanswered = undefined;
    surface.clearUndo();
  }
  surface.onEdit = () => {
    stopJump();
    document.querySelector("header .saved")?.remove();
    autosave.edited();
  };
  // One write of the editor's text. It carries the version the text was typed
  // on, so the worker refuses it when the file has changed since: the disk
  // wins and is read again.
  async function write(text: string): Promise<Written> {
    const { file, route } = page;
    const root = status?.root;
    if (!root || !file || !route.path) return "lost";
    if (unanswered !== undefined) {
      // Nobody knows which bytes this write would replace. The file is read first.
      live.changed({ file: true });
      return "kept";
    }
    if (text === file.text) return "written";
    // Without the connection, or during a commit, the keys wait in the editor.
    if (!pipe.ready || committing()) return "kept";
    try {
      const { version } = await pipe.call("save", {
        path: route.path,
        text,
        version: file.version,
      });
      if (page.file === file && status?.root === root) page.file = { ...file, text, version };
      return "written";
    } catch (error) {
      const code = error instanceof Error ? error.message : "";
      if (code === "changed" || code === "missing") {
        live.changed({ file: true });
        return "lost";
      }
      if (code === "committing") temporary();
      // The connection went with the write on its way. It may have arrived.
      if (code === "offline") unanswered = text;
      return code === "offline" || code === "committing" ? "kept" : "failed";
    }
  }
  // Someone who turns to the terminal builds the file as they see it here.
  window.addEventListener("blur", () => void autosave.save());

  const operation = el("div", "operation row");
  operation.setAttribute("role", "status");
  operation.hidden = true;
  surface.root.after(operation);
  function progress() {
    const staged = document.getElementById("staged");
    if (staged instanceof HTMLButtonElement) staged.disabled = committing();
    const label = commits.uncertain
      ? "The commit result is unknown. Check Git before trying again."
      : unknownWrite
        ? "The connection was lost. Check the result before trying again."
        : autosave.typed && !autosave.saving && (!pipe.ready || committing())
          ? "Waiting to save. Keep Code open."
          : autosave.typed && autosave.failed
            ? "The file could not be saved."
            : committing()
              ? "Committing changes…"
              : undefined;
    operation.hidden = !label;
    if (!label) return;
    operation.replaceChildren(el("span", "grow", say(label)));
    if (commits.uncertain || unknownWrite)
      operation.append(
        icon("close", "Close", () => {
          commits.uncertain = unknownWrite = false;
          progress();
        }),
      );
  }
  function temporary() {
    if (status) status = { ...status, committing: true, index: "" };
    progress();
    header();
  }
  async function change(job: () => Promise<void>) {
    if (writing) return;
    writing = true;
    header();
    try {
      await job();
    } finally {
      writing = false;
      header();
      progress();
      void live.flush();
    }
  }
  async function stage() {
    const { route, diff, index } = page;
    if (!diff || !index || index !== status?.index || committing()) return;
    await change(async () => {
      try {
        status = await pipe.call(route.staged ? "unstage" : "stage", {
          path: route.path,
          index,
          version: diff.version,
        });
      } catch (error) {
        if (error instanceof Error && error.message === "offline") unknownWrite = true;
        if (error instanceof Error && error.message === "committing") temporary();
        throw error;
      }
    });
    await open({ ...route, staged: !route.staged });
  }
  function commit() {
    if (!status || writing || committing() || !pipe.ready) return;
    const dialog = commits;
    const token = generation;
    dialog.show(
      status,
      async (index, message) => {
        progress();
        header();
        return pipe.call("commitStaged", { index, message });
      },
      async (result, here) => {
        if (dialog !== commits) return;
        progress();
        if (result && result.root === status?.root) {
          status = result;
          if (here && token === generation && !autosave.atWork) {
            await open({ kind: "commit", commit: result.head });
            return;
          }
          sidebar.refresh(result);
        }
        live.changed();
        header();
        await autosave.save();
      },
    );
  }
  function more() {
    const entries = [action("Go to file", nav.quick), action("Refresh", () => live.changed())];
    if (surface.editing)
      entries.push(
        action("Go to definition", () => surface.jump(false)),
        action("Go to implementation", () => surface.jump(true)),
      );
    if (surface.wraps) {
      // Wrapping builds the editor again: what was typed is in the file first.
      const wrap = action(
        "Wrap lines",
        attempt(async () => {
          const token = generation;
          if (!(await autosave.settle()) || token !== generation) return;
          surface.wrap = !surface.wrap;
          paint(surface.capture());
        }),
      );
      wrap.setAttribute("aria-pressed", String(surface.wrap));
      entries.push(wrap);
    }
    if (page.file && page.route.path)
      entries.push(
        action(
          "Open in plain text",
          attempt(async () => {
            // The plain text takes the editor's place: what was typed is in
            // the file first, or the editor stays.
            const token = generation;
            if (!(await autosave.settle()) || token !== generation) return;
            const { file, route } = page;
            if (!file || !route.path) return;
            const anchor = surface.capture();
            surface.fileView(route.path, file.text, true);
            surface.restore(anchor);
          }),
        ),
      );
    if (page.route.path)
      entries.push(action(page.file ? "Copy file" : "Copy", () => copy(plain())));
    if (!committing() && status?.files.some((f) => f.staged) && !document.getElementById("staged"))
      entries.push(action("Commit staged", commit));
    for (const entry of entries)
      entry.addEventListener("click", () => panel.close(), { capture: true });
    modal("More", entries);
  }
  shortcuts(surface, {
    // "Saved" answers the shortcut only when the file has the editor's text.
    save: async () => {
      await autosave.save();
      if (!autosave.typed && page.file && surface.content === page.file.text) saved();
    },
    quick: nav.quick,
    find: () => {
      if (page.route.path) find();
    },
    toggle,
    dismiss,
    active: () => {
      lastInteraction = performance.now();
      afterHook = undefined;
    },
  });
  configure(options.language || "en", options.scale ?? 1);
  surface.theme(options.theme);
  header();
  queueMicrotask(() => options.ready());
  return {
    attach: attempt(connect),
    detach() {
      stopJump();
      pipe.detach();
      live.disconnect();
      // Whatever was on its way to the screen is dropped.
      generation++;
      loading = false;
      workspace.removeAttribute("aria-busy");
      progress();
      if (!commits.running && !autosave.typed)
        report("The connection was lost. Check the result before trying again.");
    },
    deliver: (frame: string) => pipe.deliver(frame),
    restyle: (theme: Theme) => surface.theme(theme),
    rescale(scale: number) {
      rescale(scale);
      surface.rescaled();
    },
    serve(on: boolean) {
      servers = on;
    },
    show,
    // The app asks before it closes the page: what is typed goes to the file.
    // What cannot be written then goes with the page.
    leave: () => autosave.flush(),
    ping: () => true,
  };
}

// The first line at or below `line` that a patch shows on its new side.
function shownFrom(patch: string, line: number) {
  for (const [, start, count = "1"] of patch.matchAll(
    /^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@/gm,
  )) {
    const first = Number(start);
    if (first + Number(count) > line) return Math.max(first, line);
  }
}

// Two reads of a file that found the same bytes, to be written or not as before.
function unmoved(a: Page, b: Page) {
  return (
    a !== b &&
    !!a.file &&
    a.file.version === b.file?.version &&
    a.file.editable === b.file.editable &&
    a.route.path === b.route.path
  );
}

function sameStatus(a: Status, b: Status) {
  return (
    a.index === b.index &&
    a.head === b.head &&
    a.branch === b.branch &&
    a.git === b.git &&
    !!a.committing === !!b.committing &&
    a.truncated === b.truncated &&
    a.files.length === b.files.length &&
    a.files.every(
      (f, i) =>
        f.path === b.files[i]?.path &&
        f.staged === b.files[i]?.staged &&
        f.unstaged === b.files[i]?.unstaged,
    )
  );
}
declare global {
  interface Window {
    codeView: { hosted: typeof hosted };
  }
}
window.codeView = { hosted };
