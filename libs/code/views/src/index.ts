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
import { narrow, Reveals, saved, shortcuts, showPage, toolbar, workspace } from "./controls";
import { Autosave, type Written } from "./editor/autosave";
import { jumps } from "./editor/jump";
import { navigation } from "./editor/navigation";
import { Surface } from "./editor/surface";
import { configure, rescale } from "./editor/theme";
import { moved, type ScrollAnchor } from "./editor/viewport";
import { CommitDialog } from "./repository/commit";
import { Locations, type Page, readPage, sameStatus, shownFrom } from "./repository/files";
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
    staging = false;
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
    () => loading || staging || autosave.saving || commits.running,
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
    live.watch(
      page.route.commit || page.route.staged ? undefined : page.route.path,
      sidebar.folders,
      sidebar.reviewing,
    );
  }
  const toggle = () => sidebar.toggle();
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
    if (staging || (!force && occupied)) {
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
    const initial = !status;
    if (initial && last?.root === next.root) {
      const { top = 0, line, offset, root: _, ...route } = last;
      page = { route };
      if (top || line) locations.remember(route, { top, line, offset });
    }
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
      await update({ file: true }, true);
    } else await open(page.route, initial ? undefined : 0);
  }

  // This is the only path from a filesystem notification to the screen.
  // Never gate it on focus, a selection, an open dialog or unsaved keys: the
  // disk always wins.
  async function update(change: Changes, reconnect = false) {
    if (!status || !pipe.ready) return;
    const token = generation;
    const current = () => {
      if (token !== generation) return false;
      if (!staging && !autosave.saving) return true;
      live.changed(change);
      return false;
    };
    const { route } = page;
    const wasBusy = !!status.committing;
    if (wasBusy || (change.git && (sidebar.visible || route.kind === "diff"))) {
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
      if (sent !== undefined && next.file?.editable && next.file.text === sent) {
        // The host wrote the text but its reply was lost. Keep newer keystrokes.
        page = next;
      } else if (next !== page) {
        const anchor = surface.capture();
        if (anchor.line && next.file && page.file) {
          const before = autosave.typed ? (surface.content ?? page.file.text) : page.file.text;
          if (before !== next.file.text) anchor.line = moved(before, next.file.text, anchor.line);
        }
        const target = afterHook;
        afterHook = undefined;
        page = next;
        generation++;
        forget();
        paint(anchor);
        point(target);
      }
      if (reconnect || wasBusy || sent !== undefined) await autosave.save();
    }
    if (change.tree && sidebar.visible) await sidebar.refreshFolders(change.directories);
  }

  async function open(next: Route, step?: number, target?: Target) {
    if (staging || !status || !pipe.ready) return;
    // What was typed in the file being left is written first. Keys that could
    // not be written keep their file open, and the page says why.
    if (!(await autosave.settle()) || staging || !status || !pipe.ready) {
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
      const loaded = await readPage(pipe, status, { kind, path, commit, staged }, page);
      if (token !== generation) return;
      // Someone who typed meanwhile stays in their file, and an agent's
      // request waits in the page.
      if (autosave.pending) {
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
      if (narrow.matches && (path || kind !== "file")) sidebar.toggle(false);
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
    toolbar(page, status, locations, {
      open,
      toggle,
      find,
      more,
      stage: committing() ? undefined : stage,
      staging,
    });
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
        // Even if a hook restored the old bytes, the refused edit is still
        // visible. Force a full read before another key can use its version.
        if (page.file === file) page = { route };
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
  async function stage() {
    const { route, diff, index } = page;
    if (staging || !diff || !index || index !== status?.index || committing()) return;
    staging = true;
    header();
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
    } finally {
      staging = false;
      header();
      progress();
      void live.flush();
    }
    await open({ ...route, staged: !route.staged });
  }
  function commit() {
    if (!status || staging || committing() || !pipe.ready) return;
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
      if ((await autosave.settle()) && page.file && surface.editing) saved();
    },
    quick: nav.quick,
    find: () => {
      if (page.route.path) find();
    },
    toggle,
    dismiss: () => sidebar.toggle(false),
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

declare global {
  interface Window {
    codeView: { hosted: typeof hosted };
  }
}
window.codeView = { hosted };
