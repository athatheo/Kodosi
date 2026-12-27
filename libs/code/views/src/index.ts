import "./code.css";
import {
  Bridge,
  type Draft,
  type Options,
  type Patch,
  type Revision,
  type Source,
  type Status,
  type Target,
  type Theme,
} from "./bridge";
import { type Route, Sidebar } from "./sidebar";
import { configure, Surface, small } from "./surface";
import { action, attempt, button, el, explain, icon, modal, nameOf, panel, report } from "./ui";
import { say, useLanguage } from "./words";

const workspace = document.querySelector("main")!;
const toolbar = document.querySelector("header")!;
const review = document.getElementById("review")!;
const busy = (value: boolean) => workspace.setAttribute("aria-busy", String(value));
const limit = 1024 * 1024;

// The native client retains one private draft independently of the page. A
// second file may be reviewed without replacing the unsaved copy.
function hosted(options: Options, post: (base64: string) => void) {
  const pipe = new Bridge(post),
    surface = new Surface();
  const sidebar = new Sidebar(pipe, (route) => attempt(() => open(route))(), commit);
  let status: Status | undefined,
    route: Route = { kind: "file" },
    source: Source | undefined,
    patch: Patch | undefined,
    revision: Revision | undefined;
  let draft = options.lastDraft,
    pending: Target | undefined,
    requested = options.target;
  let generation = 0,
    stamp = 0,
    writing = false,
    compare = false;
  const history: Route[] = [];
  const offsets = new Map<string, number>();
  const keyOf = ({ kind, path, commit, staged }: Route) =>
    JSON.stringify([kind, path, commit, staged]);
  let commitMessage = "";
  let reviewedIndex: string | undefined;
  let checking = false;
  let pos = -1;
  let first = true;
  let lastInteraction = -Infinity;
  const plain = () =>
    surface.content ?? (route.kind === "file" ? activeText() : patch?.patch) ?? "";
  const hasDraft = () =>
    !!draft && draft.root === status?.root && draft.path === route.path && route.kind === "file";
  const activeText = () => (hasDraft() ? draft!.text : (source?.text ?? ""));
  const keep = (value?: Draft) => {
    draft = value;
    options.draft(value ?? null);
  };
  function hold(target?: Target) {
    pending = target;
    options.pending?.(target ?? null);
  }
  function show(target: Target, force = false) {
    if (!target || (!force && target.at <= stamp)) return;
    if (!status || !pipe.ready) {
      requested = target;
      return;
    }
    if (target.root && target.root !== status.root) {
      requested = target;
      report("The session is in another folder.");
      return;
    }
    stamp = target.at;
    const occupied =
      writing ||
      surface.editing ||
      panel.open ||
      window.getSelection()?.toString() ||
      performance.now() - lastInteraction < 700;
    if (writing || (!force && occupied)) {
      hold(target);
      return;
    }
    hold();
    attempt(() => open(target, true, target))();
  }

  async function connect() {
    const token = ++generation;

    busy(true);
    try {
      const next = await pipe.start();
      if (token !== generation) return;
      if (status && status.root !== next.root) {
        sidebar.reset();
        hold();
        panel.close();
        history.length = 0;
        commitMessage = "";
        offsets.clear();
        pos = -1;
        route = { kind: "file" };
        surface.reset();
        source = patch = revision = undefined;
      }
      if (first && options.lastRoute?.root === next.root) route = options.lastRoute;
      first = false;
      status = next;
      const target = requested;
      requested = undefined;
      if (surface.editing) {
        if (target && target.at > stamp) hold(target);
        sidebar.update(next, route, revision, true);
        report();
        return;
      }
      if (draft?.root === next.root) {
        if (target && target.at > stamp) hold(target);
        await open({ kind: "file", path: draft.path });
        if (pending)
          report(
            "An agent pointed here.",
            action("Show", () => show(pending!, true)),
          );
      } else if (target && target.at > stamp) show(target);
      else await open(route, false);
    } finally {
      busy(false);
    }
  }
  // Observe only the visible view. An agent's writes may update its contents,
  // never its focus, current route, or selection. Do not fetch an unchanged file.
  async function observe() {
    if (
      !status ||
      checking ||
      writing ||
      !pipe.ready ||
      document.hidden ||
      panel.open ||
      workspace.getAttribute("aria-busy") === "true" ||
      window.getSelection()?.toString() ||
      performance.now() - lastInteraction < 1200
    )
      return;
    const token = generation;
    checking = true;
    try {
      if (status.git && (sidebar.reviewing || route.kind === "diff")) {
        const current = await pipe.call("status");
        if (token !== generation || writing) return;
        if (JSON.stringify(current) !== JSON.stringify(status)) {
          status = current;
          sidebar.refresh(current);
          if (patch && current.index !== reviewedIndex) header();
        }
      }
      if (!route.path || route.commit || hasDraft() || surface.editing || compare) return;
      const version = patch?.version ?? source?.version;
      if (!version) return;
      const now = await pipe.call("version", { path: route.path, staged: !!route.staged });
      if (
        token !== generation ||
        writing ||
        surface.editing ||
        panel.open ||
        hasDraft() ||
        (now.version === version && (!patch || status.index === reviewedIndex))
      )
        return;
      if (now.version === "deleted" && source) {
        report("The file is missing.");
        return;
      }
      if (!window.getSelection()?.toString() && performance.now() - lastInteraction > 1200)
        await open(route, false);
    } catch {
      // The next focus or explicit refresh retries. Leave the last good view intact.
    } finally {
      checking = false;
    }
  }
  window.setInterval(() => void observe(), 7000);
  window.addEventListener("focus", () => void observe());
  async function refresh() {
    const token = generation;
    const next = await pipe.call("status");
    if (token !== generation) return;
    if (status?.root !== next.root) {
      report("The session is in another folder.");
      return;
    }
    status = next;
    if (surface.editing) {
      sidebar.update(next, route, revision, true);
      return;
    }
    await open(route, false);
  }
  function currentLine(next: Route) {
    if (next.kind === "file" && route.kind === "diff" && next.path === route.path)
      return surface.topLine();
  }
  async function open(next: Route, push = true, target?: Target) {
    if (writing || !status || !pipe.ready) return;
    if (document.documentElement.clientWidth < 410 && (next.path || next.kind !== "file"))
      workspace.classList.add("collapsed");
    const token = ++generation;
    panel.close();
    document.getElementById("find")?.remove();
    report();
    busy(true);
    const previous = route;
    const prevKey = keyOf(route);
    offsets.delete(prevKey);
    offsets.set(prevKey, surface.root.scrollTop);
    if (offsets.size > 60) offsets.delete(offsets.keys().next().value!);
    const corresponding = currentLine(next);

    let current: Route = {
        kind: next.kind,
        path: next.path,
        commit: next.commit,
        staged: next.staged,
      },
      selected: Revision | undefined,
      data: Source | undefined,
      delta: Patch | undefined;
    try {
      if (target?.at && current.kind !== "file") {
        const updated = await pipe.call("status");
        if (token !== generation) return;
        status = updated;
      }
      if (current.kind === "commit" && current.commit) {
        selected = await pipe.call("commit", { commit: current.commit });
        current.path ??= selected.files[0]?.path;
      } else if (current.kind === "diff" && !current.path) {
        const first = status.files.find((f) => (current.staged ? f.staged : f.unstaged));
        current.path = first?.path;
      }
      if (token !== generation) return;
      if (current.path) {
        if (current.kind === "file") {
          data = await pipe.call("read", { path: current.path });
        } else {
          delta = await pipe.call("diff", {
            path: current.path,
            commit: current.commit,
            staged: !!current.staged,
          });
        }
      }
    } catch (error) {
      if (token !== generation) return;
      sidebar.update(status, previous, revision);
      report(
        explain(error),
        action(
          "Retry",
          attempt(() => open(next, push, target)),
        ),
      );
      return;
    } finally {
      if (token === generation) busy(false);
    }
    if (token !== generation) return;
    route = current;
    options.visited?.({ root: status.root, ...current });
    revision = selected;
    source = data;
    patch = delta;
    reviewedIndex = delta ? status.index : undefined;
    compare = false;
    if (push && current.path) {
      history.splice(pos + 1);
      history.push(current);
      if (history.length > 60) history.shift();
      pos = history.length - 1;
    }
    sidebar.update(status, current, selected, !push);
    draw();
    const saved = offsets.get(keyOf(current));
    if (saved !== undefined && !target && !corresponding) surface.root.scrollTop = saved;
    if (corresponding && current.path && !target)
      surface.show({
        kind: "file",
        root: status.root,
        at: 0,
        from: corresponding,
        to: corresponding,
      });
    if (target?.version && target.version !== data?.version)
      report("The file changed since the agent pointed here.");
    else if (target?.from && !hasDraft()) surface.show(target);
    if (hasDraft() && draft?.version !== source?.version) conflict();
    if (draft && draft.root !== status.root) displaced();
  }
  function displaced() {
    report(
      "A draft from another folder is still open.",
      action("Copy", () => options.copy?.(draft!.text)),
      action("Discard draft", discard),
    );
  }
  function draw() {
    const path = route.path;
    review.replaceChildren();
    if (!path) {
      surface.reset();
      surface.root.append(
        el("p", "empty", say(route.kind === "file" ? "Select a file" : "No changes")),
      );
    } else if (source) {
      surface.fileView(path, activeText());
    } else if (patch) {
      const title = revision?.subject ?? say(route.staged ? "Staged" : "Working tree");
      review.append(el("strong", "cut grow", title));
      if (revision) {
        const meta = el("small", "cut", revision.oid.slice(0, 8) + " · " + revision.author);
        meta.title = new Date(revision.time * 1000).toLocaleString();
        review.append(meta);
      }
      if (!patch.truncated && small(patch.patch)) {
        review.append(
          action(surface.split ? "Unified" : "Split", () => {
            surface.split = !surface.split;
            draw();
          }),
        );
      }
      surface.patchView(patch.patch);
      if (patch.truncated) report("Only part of this diff is shown.");
    }
    options.preview(plain());
    header();
  }
  function header() {
    const path = route.path;
    toolbar.replaceChildren(
      icon("sidebar", "Files and changes", () => workspace.classList.toggle("collapsed")),
    );
    if (pos > 0)
      toolbar.append(
        icon(
          "back",
          "Back",
          attempt(() => open(history[--pos]!, false)),
        ),
      );
    if (pos + 1 < history.length)
      toolbar.append(
        icon(
          "forward",
          "Forward",
          attempt(() => open(history[++pos]!, false)),
        ),
      );
    const title = el("strong", "cut grow", path ? nameOf(path) : status?.name);
    title.title = path ?? "";
    if (path && path.includes("/"))
      title.prepend(el("span", "directory", path.slice(0, path.lastIndexOf("/") + 1)));
    toolbar.append(title);

    if (path && hasDraft()) toolbar.append(el("small", "draft", say("Draft")));
    if (path && compare) {
      toolbar.append(
        action("Back", () => {
          compare = false;
          draw();
          conflict();
        }),
      );
    } else if (path && surface.editing) {
      toolbar.append(
        action("Done", () => {
          draw();
          if (hasDraft()) draftActions();
        }),
        action("Save", attempt(save), "primary"),
      );
    } else if (path && source && !compare) {
      toolbar.append(icon("search", "Find", find));
      if (source.editable) toolbar.append(action("Edit", attempt(edit), "raised"));
    } else if (path && patch) {
      if (
        !route.commit &&
        !patch.truncated &&
        status?.index &&
        status.index === reviewedIndex &&
        (patch.patch || status.files.some((f) => f.path === path && f.unstaged === "U"))
      ) {
        toolbar.append(action(route.staged ? "Unstage" : "Stage", attempt(stage), "raised"));
      }
      toolbar.append(
        action(
          route.commit ? "Working tree" : "Open file",
          attempt(() => open({ kind: "file", path })),
        ),
      );
    }
    toolbar.append(icon("more", "More", more));
    for (const node of toolbar.querySelectorAll("button")) node.disabled = writing;
  }
  function draftActions() {
    report(
      "You have unsaved changes.",
      action("Save", attempt(save)),
      action("Discard draft", discard),
    );
  }
  function discard() {
    modal(
      "Discard draft",
      [el("p", "", say("Save a copy of your draft before discarding it."))],
      [
        action("Cancel", () => panel.close()),
        action(
          "Discard draft",
          () => {
            panel.close();
            keep();
            report();
            compare = false;
            draw();
            attempt(refresh)();
          },
          "primary",
        ),
      ],
    );
  }
  function conflict() {
    report(
      "The file changed on disk. Your draft is safe.",
      action(
        "Compare",
        attempt(async () => {
          if (!draft || !route.path || !hasDraft()) return;
          const token = generation;
          const disk = await pipe.call("read", { path: route.path });
          if (token !== generation || !draft) return;
          source = disk;
          surface.compare(route.path, disk.text, draft.text);
          compare = true;
          header();
          report(
            "Compare",
            action("Use the version on disk", discard),
            action("Keep draft", () => {
              if (!draft) return;
              keep({ ...draft, version: disk.version });
              compare = false;
              draw();
              draftActions();
            }),
          );
        }),
      ),
      action("Discard draft", discard),
    );
  }
  async function edit() {
    if (!status || !source?.editable || !route.path || writing) return;
    if (draft && draft.root !== status.root) {
      displaced();
      return;
    }
    if (draft && !hasDraft()) {
      report(
        "Save or discard this draft before editing another file.",
        action(
          "View draft",
          attempt(async () => {
            if (draft?.root === status?.root) await open({ kind: "file", path: draft?.path });
          }),
        ),
      );
      return;
    }
    compare = false;
    report();
    await surface.edit(route.path, activeText());
    header();
  }
  surface.onEdit = (text) => {
    if (!status || !source || !route.path) return;
    if (
      text.length > limit ||
      (text.length > limit / 4 && new TextEncoder().encode(text).length > limit)
    ) {
      report("The draft is too large to save. Copy it before closing.");
    }
    const had = hasDraft();
    keep(
      text === source.text
        ? undefined
        : { root: status.root, path: route.path, version: draft?.version ?? source.version, text },
    );
    if (had !== hasDraft()) header();
  };
  async function mutation(job: () => Promise<void>) {
    if (writing) return;
    writing = true;
    header();
    try {
      await job();
    } finally {
      writing = false;
      header();
    }
  }
  async function save() {
    if (compare || !draft || !hasDraft() || !source || !route.path) return;
    const saving = draft;
    const current = source;
    if (new TextEncoder().encode(saving.text).length > limit) throw Error("tooLarge");
    await mutation(async () => {
      try {
        const reply = await pipe.call("save", {
          path: saving.path,
          text: saving.text,
          version: saving.version,
        });
        current.text = saving.text;
        current.version = reply.version;
        const after = surface.content ?? saving.text;
        keep(
          after === saving.text ? undefined : { ...saving, version: reply.version, text: after },
        );
        options.preview(after);
        if (!draft) report("Saved");
        if (status) {
          status = await pipe.call("status");
          sidebar.update(status, route, revision);
        }
      } catch (error) {
        if (error instanceof Error && error.message === "changed") {
          conflict();
          return;
        }
        throw error;
      }
    });
  }
  async function stage() {
    if (status?.index !== reviewedIndex) {
      report("The repository changed. Refresh and try again.");
      return;
    }
    if (!patch || !status || !route.path || draft?.path === route.path) {
      report("You have unsaved changes.");
      return;
    }
    await mutation(async () => {
      status = await pipe.call(route.staged ? "unstage" : "stage", {
        path: route.path,
        index: reviewedIndex,
        version: patch!.version,
      });
    });
    await open({ ...route, staged: !route.staged });
  }
  function commit() {
    if (writing) return;
    if (status?.files.some((f) => f.unstaged === "U")) {
      report("Resolve conflicts before committing.");
      return;
    }
    if (!status?.index || status.truncated) {
      report("Too many changes to commit safely.");
      return;
    }
    const paths = status.files.filter((f) => f.staged).map((f) => el("div", "filename", f.path));
    if (!paths.length) {
      report("No changes");
      return;
    }
    const stamp = status.index;
    const entry = el("textarea");
    entry.placeholder = say("Commit message");
    entry.maxLength = 2000;
    const list = el("div", "results");
    list.append(...paths);
    entry.value = commitMessage;
    const problem = el("pre", "error");
    problem.hidden = true;
    const submit = action(
      "Commit staged",
      attempt(async () => {
        const message = entry.value.trim();
        if (!message || writing) return;
        submit.disabled = true;
        entry.readOnly = true;
        try {
          await mutation(async () => {
            status = await pipe.call("commitStaged", { index: stamp, message });
          });
          commitMessage = "";
          panel.close();
          await open({ kind: "commit", commit: status?.head });
        } catch (error) {
          const detail =
            error instanceof Error && typeof error.cause === "string" ? error.cause : "";
          problem.textContent = [say(explain(error)), detail].filter(Boolean).join("\n");
          problem.hidden = false;
          if (!panel.open) report("Commit failed");
          entry.readOnly = false;
          // Never repeat a write after an uncertain result or a changed index.
          submit.disabled = !(error instanceof Error && error.message === "git");
        }
      }),
      "primary",
    );
    submit.disabled = !entry.value.trim();
    entry.oninput = () => {
      commitMessage = entry.value;
      if (problem.hidden) submit.disabled = !commitMessage.trim();
    };
    modal(
      "Commit",
      [el("p", "", say("All staged files will go into this commit.")), list, entry, problem],
      [submit],
    );
    entry.focus();
  }
  function find() {
    const field = el("input");
    field.placeholder = say("Find in file");
    document.getElementById("find")?.remove();
    const bar = el("div");
    bar.id = "find";
    let next = -1;
    const run = (delta: number) => {
      if (!field.value) return;
      next += delta;
      surface.find(field.value, next);
    };
    field.oninput = () => {
      next = -1;
    };
    field.onkeydown = (e) => {
      if (e.key === "Enter") run(e.shiftKey ? -1 : 1);
    };
    bar.append(
      field,
      action("Previous", () => run(-1)),
      action("Next", () => run(1)),
      icon("close", "Close search", () => bar.remove()),
    );
    toolbar.after(bar);
    field.focus();
  }
  function quick() {
    const field = el("input"),
      results = el("div", "results");
    field.placeholder = say("Search files");
    let timer: number | undefined;
    field.oninput = () => {
      clearTimeout(timer);
      const query = field.value;
      timer = window.setTimeout(
        attempt(async () => {
          const answer = await pipe.call("search", { query });
          if (field.value !== query || !field.isConnected) return;
          results.replaceChildren(
            ...answer.paths.map((path) =>
              button(
                path,
                attempt(() => open({ kind: "file", path })),
                "path",
              ),
            ),
          );
          if (!answer.paths.length) results.append(el("p", "quiet", say("No matches")));
          if (answer.truncated) results.append(el("small", "", say("The list is incomplete.")));
        }),
        160,
      );
    };
    field.onkeydown = (e) => {
      if (e.key === "Enter") results.querySelector("button")?.click();
    };
    modal("Go to file", [field, results]);
    field.focus();
  }
  function download(then?: () => Promise<void>) {
    const get = action(
      "Download",
      attempt(async () => {
        panel.close();
        report("Downloading…");
        await pipe.call("installTypescript");
        report("Installed");
        await then?.();
      }),
      "primary",
    );
    modal(
      "Download TypeScript tools?",
      [
        el(
          "p",
          "",
          say(
            "Install the TypeScript language server on the session computer to jump between files. This requires Node.js and npm.",
          ),
        ),
        el("small", "", "TypeScript 5.9.3 · typescript-language-server 5.1.3 · npm"),
      ],
      [action("Not now", () => panel.close()), get],
    );
  }
  surface.onToken = (line, column, choice) => {
    const path = route.path,
      token = generation;
    async function jump(implementation: boolean) {
      if (!path || token !== generation || !pipe.ready) return;
      panel.close();
      report("Loading…");
      try {
        const text = activeText();
        const { locations } = await pipe.call("jump", {
          path,
          line,
          column,
          implementation,
          text,
        });
        if (token !== generation || text !== activeText()) return;
        report();
        const openAt = async (where: (typeof locations)[number]) =>
          open({ kind: "file", path: where.path }, true, {
            kind: "file",
            at: 0,
            root: status!.root,
            from: where.line,
            to: where.line,
          });
        if (!locations.length) report("No location found.");
        else if (locations.length === 1) await openAt(locations[0]!);
        else
          modal(
            "Code navigation",
            locations.map((place) =>
              button(
                place.path + ":" + place.line,
                attempt(() => openAt(place)),
                "path",
              ),
            ),
          );
      } catch (error) {
        if (token !== generation) return;
        report();
        if (error instanceof Error && error.message === "noServer" && /\.[cm]?[jt]sx?$/.test(path))
          download(() => jump(implementation));
        else throw error;
      }
    }
    if (choice !== undefined) {
      attempt(() => jump(choice))();
      return;
    }
    modal(
      "Code navigation",
      [],
      [
        action(
          "Go to definition",
          attempt(() => jump(false)),
        ),
        action(
          "Go to implementation",
          attempt(() => jump(true)),
        ),
      ],
    );
  };
  function more() {
    const entries = [action("Go to file", quick), action("Refresh", attempt(refresh))];
    if (surface.editing) {
      entries.push(
        action("Go to definition", () => surface.jump(false)),
        action("Go to implementation", () => surface.jump(true)),
      );
    }
    if (draft && draft.root === status?.root) {
      entries.push(
        action(
          "View draft",
          attempt(() => open({ kind: "file", path: draft?.path })),
        ),
      );
      entries.push(action("Discard draft", discard));
    }
    if (!surface.editing) {
      entries.push(
        action("Wrap lines", () => {
          surface.wrap = !surface.wrap;
          draw();
        }),
      );
      if (source && route.path)
        entries.push(
          action("Open in plain text", () => surface.fileView(route.path!, activeText(), true)),
        );
    }
    if (route.path)
      entries.push(
        action(
          source ? "Copy file" : "Copy",
          attempt(async () => {
            if (options.copy) options.copy(plain());
            else await navigator.clipboard.writeText(plain());
            report("Copied");
          }),
        ),
      );
    if (status?.git && status.files.some((f) => f.staged) && !document.getElementById("staged"))
      entries.push(action("Commit staged", commit));
    entries.push(
      action(
        "Code navigation",
        attempt(async () => {
          const state = await pipe.call("tools");
          if (state.typescript) report("Installed");
          else download();
        }),
      ),
    );
    for (const node of entries)
      node.addEventListener("click", () => panel.close(), { capture: true });
    modal("More", entries);
  }
  window.addEventListener("keydown", (event) => {
    if (panel.open || event.defaultPrevented) return;
    if (event.key === "Escape") {
      document.getElementById("find")?.remove();
      surface.clear();
      report();
      return;
    }
    if (event.key === "F12" && surface.editing) {
      event.preventDefault();
      surface.jump(event.altKey);
      return;
    }
    if (!(event.metaKey || event.ctrlKey)) return;
    const keys: Record<string, () => void> = {
      p: quick,
      b: () => workspace.classList.toggle("collapsed"),
      s: attempt(save),
    };
    if (!surface.editing && route.path) keys.f = find;
    const fn = keys[event.key.toLowerCase()];
    if (fn) {
      event.preventDefault();
      fn();
    }
  });
  for (const key of ["pointerdown", "wheel", "keydown"])
    window.addEventListener(
      key,
      () => {
        lastInteraction = performance.now();
      },
      { passive: true },
    );
  document.querySelector("section")?.addEventListener("click", (event) => {
    if (event.target === event.currentTarget && workspace.clientWidth < 410)
      workspace.classList.add("collapsed");
  });
  const language = options.language || "en";
  document.documentElement.lang = language;
  useLanguage(language);
  configure(language);
  surface.theme(options.theme);
  header();
  queueMicrotask(() => options.ready());
  return {
    attach: attempt(connect),
    detach() {
      pipe.detach();
      generation++;
      report("The connection was lost. Check the result before trying again.");
    },
    deliver: (frame: string) => pipe.deliver(frame),
    restyle: (theme: Theme) => surface.theme(theme),
    show,
    plain,
    ping: () => true,
  };
}

declare global {
  interface Window {
    codeView: { hosted: typeof hosted };
  }
}
window.codeView = { hosted };
