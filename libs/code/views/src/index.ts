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
import { narrow, Reveals, saved, shortcuts, showPage, tagged, title, workspace } from "./controls";
import { jumps } from "./editor/jump";
import { navigation } from "./editor/navigation";
import { Drafts, tooLarge } from "./editor/save";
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
    surface = new Surface(),
    drafts = new Drafts(options);
  const reveals = new Reveals(options, (target) => show(target, true));
  let page: Page = { route: { kind: "file" } },
    status: Status | undefined;
  let locations = new Locations(),
    commits = new CommitDialog();
  let generation = 0,
    loading = false,
    writing = false,
    first = true;
  let attaching: Promise<void> | undefined;
  let servers = options.servers;
  let beforeCompare: ScrollAnchor | undefined;
  let afterHook: Target | undefined;
  let lastInteraction = -Infinity,
    unknownWrite = false;
  const committing = () => commits.running || !!status?.committing;
  const draft = () =>
    page.route.kind === "file" ? drafts.at(status?.root, page.route.path) : undefined;
  const stale = () => !!draft() && draft()?.version !== page.file?.version;
  const plain = () => surface.content ?? page.file?.text ?? page.diff?.patch ?? "";
  const live = new Live(pipe, () => loading || writing || !!attaching || commits.running, update);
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
  function visited(top: number) {
    if (status) options.visited?.({ root: status.root, ...page.route, top: Math.round(top) });
  }
  surface.root.addEventListener(
    "scroll",
    () => {
      if (scrollTimer !== undefined) return;
      scrollTimer = window.setTimeout(() => {
        scrollTimer = undefined;
        if (!beforeCompare && page.route.path) visited(surface.root.scrollTop);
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
      surface.editing ||
      panel.open ||
      window.getSelection()?.toString() ||
      performance.now() - lastInteraction < 700;
    if (writing || attaching || (!force && occupied)) {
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
      drafts.queued = afterHook = beforeCompare = undefined;
      unknownWrite = false;
      reveals.arrive(next.root);
      panel.close();
      surface.reset();
    }
    const last = options.lastRoute;
    if (first && last?.root === next.root) {
      const { top, root: _, ...route } = last;
      page = { route };
      if (top) locations.remember(route, { top });
    }
    if (first && drafts.current?.root === next.root)
      page = { route: { kind: "file", path: drafts.current.path } };
    const initial = first;
    first = false;
    status = next;
    const target = reveals.requested;
    if (target && (surface.editing || drafts.current || target.kind === "open")) {
      if (target.kind === "open") reveals.shown(target);
      else reveals.hold(target);
    } else if (target && target.root === next.root) {
      await open(target, undefined, target);
      return;
    }
    if (surface.editing) {
      sidebar.update(next, page.route, page.revision, true);
      watch();
      report();
      await update({ file: true });
    } else await open(page.route, initial ? undefined : 0);
    await flushSave();
  }

  // This is the only path from a filesystem notification to the screen.
  // Never gate it on focus, a selection, an open dialog or an unsaved draft.
  async function update(change: Changes) {
    if (!status || !pipe.ready) return;
    const token = generation;
    const current = () => {
      if (token !== generation) return false;
      if (!writing && !attaching) return true;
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
    const diff = route.kind === "diff" && (change.file || change.git);
    if (!route.commit && (file || diff || wasBusy)) {
      const next = await readPage(pipe, status, route, page);
      if (!current()) return;
      if (next.file?.committing || next.diff?.committing) {
        temporary();
        return;
      }
      if (next !== page) {
        const anchor = surface.capture();
        const target = afterHook;
        afterHook = undefined;
        page = next;
        generation++;
        adopt();
        paint(anchor);
        point(target);
      }
    }
    if (change.tree && !workspace.classList.contains("collapsed"))
      await sidebar.refreshFolders(change.directories);
    if (wasBusy) await flushSave();
  }

  async function open(next: Route, step?: number, target?: Target) {
    if (writing || !status || !pipe.ready) return;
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
      const old = page.route;
      const anchor = beforeCompare ?? surface.capture();
      if (page.file || page.diff) locations.remember(old, anchor);
      beforeCompare = undefined;
      page = loaded;
      if (narrow.matches && (path || kind !== "file")) workspace.classList.add("collapsed");
      if (target?.at) reveals.shown(target);
      locations.visit(page.route, step);
      const position = locations.position(page.route);
      visited(position?.top ?? 0);
      if (loaded.file?.committing || loaded.diff?.committing) temporary();
      const transient = !commit && committing();
      afterHook = transient ? target : undefined;
      if (!transient) adopt();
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

  function point(target?: Target) {
    if (!target) return;
    if (target.version && target.version !== (page.file?.version ?? page.diff?.version))
      report("The file changed since the agent pointed here.");
    else if (target.from) surface.show(target);
  }
  function adopt() {
    if (!page.route.path || page.route.kind !== "file" || !status) return;
    drafts.observe(status.root, page.route.path, page.file);
    if (!draft() || !page.file) beforeCompare = undefined;
  }
  function paint(anchor?: ScrollAnchor) {
    // Outside explicit edit/compare mode the screen always shows the disk.
    stopJump();
    showPage(surface, page, beforeCompare ? draft()?.text : undefined);
    if (anchor) surface.restore(anchor);
    header();
    progress();
    if (draft()) draftActions();
    else if (drafts.current && drafts.current.root !== status?.root) displaced();
  }
  function redraw() {
    paint(surface.capture());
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
    marked = !!draft();
    if (marked) {
      const mark = action("Draft", draftActions, "draft");
      mark.title = say("Draft");
      bar.append(mark);
    }
    if (beforeCompare) bar.append(action("Back", backFromCompare));
    else if (surface.editing) bar.append(action("Done", redraw), tagged("Save", save));
    else if (path && file) {
      bar.append(icon("search", "Find", nav.find));
      if (changed(path)) bar.append(changesKey(path, false));
      if (file.editable && !stale() && !committing()) bar.append(tagged("Edit", edit));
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

  function displaced() {
    report(
      "A draft from another folder is still open.",
      action("Copy draft", copyDraft),
      action("Discard draft", discard),
    );
  }
  function copyDraft() {
    if (drafts.current) copy(drafts.current.text);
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
  function draftActions() {
    if (!draft()) return;
    const actions = [];
    if (!stale() && !beforeCompare) actions.push(action("Save", attempt(save)));
    if (page.file && !beforeCompare)
      actions.push(
        action("Compare", () => {
          beforeCompare = surface.capture();
          paint(beforeCompare);
        }),
      );
    actions.push(action("Copy draft", copyDraft), action("Discard draft", discard));
    report(
      stale() ? "The file changed on disk. Your draft is safe." : "You have unsaved changes.",
      ...actions,
    );
  }
  function backFromCompare() {
    const anchor = beforeCompare ?? surface.capture();
    beforeCompare = undefined;
    paint(anchor);
  }
  function discard() {
    modal(
      "Discard draft",
      [el("p", "", say("The text you typed will be lost."))],
      [
        action("Cancel", () => panel.close()),
        action(
          "Discard draft",
          () => {
            panel.close();
            const here = !!draft();
            drafts.discard();
            report();
            if (here) backFromCompare();
            else progress();
          },
          "primary",
        ),
      ],
    );
  }
  const goDraft = attempt(async () => {
    const file = drafts.current;
    if (!file || file.root !== status?.root) return;
    if (!draft()) await open({ kind: "file", path: file.path });
    if (page.file && draft() && !beforeCompare) {
      beforeCompare = surface.capture();
      paint(beforeCompare);
    } else draftActions();
  });

  async function edit() {
    const path = page.route.path;
    if (!status || !page.file?.editable || !path || writing || attaching || committing()) return;
    if (drafts.current && !draft()) {
      if (drafts.current.root !== status.root) displaced();
      else
        report(
          "Save or discard this draft before editing another file.",
          action("View draft", goDraft),
        );
      return;
    }
    if (stale()) {
      draftActions();
      return;
    }
    report();
    const label = document.querySelector<HTMLButtonElement>("header .raised");
    if (label) {
      label.disabled = true;
      label.textContent = say("Loading…");
    }
    try {
      attaching = surface.edit(path, draft()?.text ?? page.file.text);
      await attaching;
    } finally {
      attaching = undefined;
      header();
      void live.flush();
    }
  }
  // A key only marks the draft. The editor's whole text is taken and handed to
  // the app once typing pauses, or after three seconds of typing without a pause.
  let pause: number | undefined,
    typingSince = 0,
    marked = false;
  function settle() {
    clearTimeout(pause);
    pause = undefined;
    const now = draft();
    if (!!now !== marked) header();
    if (now && tooLarge(now.text))
      report("The draft is too large to save. Copy it before closing.");
  }
  surface.onEdit = (read) => {
    if (!status || !page.file || !page.route.path) return;
    stopJump();
    document.querySelector("header .saved")?.remove();
    drafts.typing(status.root, page.route.path, page.file, read);
    const now = performance.now();
    if (pause === undefined) typingSince = now;
    clearTimeout(pause);
    pause = window.setTimeout(settle, now - typingSince > 3000 ? 0 : 400);
  };
  // Leaving the page may end it. Hand over what was typed first.
  window.addEventListener("blur", settle);
  document.addEventListener("visibilitychange", settle);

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
        : drafts.queued && !writing
          ? "Waiting to save. Keep Code open."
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
    else if (drafts.queued && !writing) {
      const cancel = action("Cancel", () => {
        drafts.queued = undefined;
        progress();
      });
      cancel.onmousedown = (e) => e.preventDefault();
      operation.append(cancel);
    }
  }
  function temporary() {
    if (status) status = { ...status, committing: true, index: "" };
    progress();
    header();
  }
  async function write(job: () => Promise<void>) {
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
  async function save() {
    const current = page;
    if (attaching) await attaching;
    if (page !== current || beforeCompare || !status || !page.route.path) return;
    if (!drafts.request(status.root, page.route.path, page.file)) {
      draftActions();
      return;
    }
    await flushSave();
  }
  async function flushSave() {
    if (!drafts.queued || writing) return;
    if (!pipe.ready || committing()) {
      progress();
      return;
    }
    await write(async () => {
      while (drafts.queued && pipe.ready && !committing()) {
        const file = drafts.queued;
        if (!draft() || status?.root !== file.root || page.file?.version !== file.version) {
          drafts.queued = undefined;
          report("You have unsaved changes.", action("View draft", goDraft));
          return;
        }
        try {
          const result = await pipe.call("save", {
            path: file.path,
            text: file.text,
            version: file.version,
          });
          if (page.route.path !== file.path || status.root !== file.root) return;
          const after = surface.content ?? draft()?.text ?? file.text;
          page.file = { ...page.file, text: file.text, version: result.version };
          drafts.acknowledge(file, result.version, after);
          report();
          if (!surface.editing) redraw();
          if (!drafts.current)
            setTimeout(() => {
              if (!drafts.current && page.route.path === file.path) saved();
            }, 0);
        } catch (error) {
          if (error instanceof Error && error.message === "offline" && !pipe.ready) return;
          if (error instanceof Error && error.message === "committing") {
            temporary();
            return;
          }
          drafts.queued = undefined;
          if (error instanceof Error && ["changed", "missing"].includes(error.message)) {
            live.changed({ file: true });
            return;
          }
          throw error;
        }
      }
    });
  }
  async function stage() {
    const { route, diff, index } = page;
    if (!diff || !index || index !== status?.index || committing()) return;
    await write(async () => {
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
          if (here && token === generation && !surface.editing && !drafts.current) {
            await open({ kind: "commit", commit: result.head });
            return;
          }
          sidebar.refresh(result);
        }
        live.changed();
        header();
        await flushSave();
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
    if (drafts.current) {
      if (drafts.current.root === status?.root && !surface.editing)
        entries.push(action("View draft", goDraft));
      entries.push(action("Copy draft", copyDraft), action("Discard draft", discard));
    }
    if (!surface.editing && !beforeCompare) {
      if (surface.wraps) {
        const wrap = action("Wrap lines", () => {
          surface.wrap = !surface.wrap;
          redraw();
        });
        wrap.setAttribute("aria-pressed", String(surface.wrap));
        entries.push(wrap);
      }
      if (page.file && page.route.path)
        entries.push(
          action("Open in plain text", () => {
            const anchor = surface.capture();
            surface.fileView(page.route.path!, page.file!.text, true);
            surface.restore(anchor);
          }),
        );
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
    save,
    quick: nav.quick,
    find: () => {
      if (page.route.path) nav.find();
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
      settle();
      stopJump();
      pipe.detach();
      live.disconnect();
      generation++;
      loading = false;
      workspace.removeAttribute("aria-busy");
      if (!commits.running && !drafts.queued)
        report("The connection was lost. Check the result before trying again.");
    },
    deliver: (frame: string) => pipe.deliver(frame),
    restyle: (theme: Theme) => surface.theme(theme),
    rescale,
    serve(on: boolean) {
      servers = on;
    },
    show,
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
