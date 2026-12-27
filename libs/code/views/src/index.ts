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
import { CommitDialog } from "./commit";
import { navigation } from "./navigation";
import { reconcile, sameDraft, sameVersion } from "./save";
import { type Route, Sidebar } from "./sidebar";
import { configure, type ScrollAnchor, Surface, small } from "./surface";
import {
  action,
  attempt,
  el,
  explain,
  glyph,
  icon,
  modal,
  nameOf,
  panel,
  report,
  sheet,
} from "./ui";
import { say, useLanguage } from "./words";

const workspace = document.querySelector("main")!;
const toolbar = document.querySelector("header")!;
const review = document.getElementById("review")!;
const busy = (value: boolean) => workspace.setAttribute("aria-busy", String(value));
const limit = 1024 * 1024;
const narrow = matchMedia("(max-width: 409px)");
const mac = navigator.platform.startsWith("Mac");

// The native client retains one private draft independently of the page. A
// second file may be reviewed without replacing the unsaved copy.
function hosted(options: Options, post: (base64: string) => void) {
  const pipe = new Bridge(post),
    surface = new Surface();
  const sidebar = new Sidebar(
    pipe,
    (route) => attempt(() => open(route))(),
    commit,
    () => void observe(true),
  );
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
  const offsets = new Map<string, ScrollAnchor>();
  let beforeCompare: ScrollAnchor | undefined;
  const keyOf = ({ kind, path, commit, staged }: Route) =>
    JSON.stringify([kind, path, commit, !!staged]);
  let scrollTimer: number | undefined;
  surface.root.addEventListener(
    "scroll",
    () => {
      if (!status || !route.path || compare || scrollTimer !== undefined) return;
      scrollTimer = window.setTimeout(() => {
        scrollTimer = undefined;
        if (status && route.path && !compare)
          options.visited?.({
            root: status.root,
            ...route,
            top: Math.round(surface.root.scrollTop),
          });
      }, 120);
    },
    { passive: true },
  );
  let attaching: Promise<void> | undefined;
  let recovery: { root: string; id: string; path: string } | undefined;
  let commits = new CommitDialog();
  let deferred: Draft | undefined;
  let unknownWrite = false;
  let afterHook: Target | undefined;
  const committing = () => commits.running || !!status?.committing;
  const operation = el("div", "operation row");
  operation.setAttribute("role", "status");
  operation.hidden = true;
  surface.root.after(operation);
  let poll: number | undefined;
  function progress() {
    const button = document.getElementById("staged");
    if (button instanceof HTMLButtonElement) button.disabled = committing();
    const label = commits.uncertain
      ? "The commit result is unknown. Check Git before trying again."
      : unknownWrite
        ? "The connection was lost. Check the result before trying again."
        : deferred
          ? "Waiting to save. Keep Code open."
          : committing()
            ? "Committing changes…"
            : undefined;
    operation.hidden = !label;
    if (label) {
      operation.replaceChildren(el("span", "grow", say(label)));
      if (commits.uncertain || unknownWrite)
        operation.append(
          icon("close", "Close", () => {
            commits.uncertain = unknownWrite = false;
            progress();
          }),
        );
      else if (deferred) {
        const cancel = action("Cancel", () => {
          deferred = undefined;
          progress();
        });
        // Keep typing in the editor after dismissing a pending save.
        cancel.onmousedown = (event) => event.preventDefault();
        operation.append(cancel);
      }
    }
    if (status?.committing && !commits.running && poll === undefined && pipe.ready) {
      poll = window.setTimeout(async () => {
        const root = status?.root;
        try {
          if (!status?.committing || !pipe.ready || document.hidden) return;
          const next = await pipe.call("status");
          if (next.root === root && status?.root === root && !next.committing)
            await finishCommit(next, false);
        } catch {
          /* Reattach will request a fresh status. */
        } finally {
          poll = undefined;
          progress();
        }
      }, 1500);
    }
  }
  function temporary() {
    if (status) status = { ...status, committing: true, index: "" };
    progress();
    header();
  }
  function later(file: Draft) {
    if (!status || !sameDraft(file, draft, status.root)) return;
    deferred = file;
    report();
    progress();
  }
  async function resumeSave() {
    const file = deferred;
    if (!file || !status || writing || !pipe.ready || committing()) return;
    deferred = undefined;
    progress();
    if (!sameDraft(file, draft, status.root) || !hasDraft() || compare) {
      if (draft && !hasDraft())
        report(
          "You have unsaved changes.",
          action(
            "View draft",
            attempt(() => open({ kind: "file", path: draft?.path })),
          ),
        );
      return;
    }
    await save(false, file);
  }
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
    if (deferred && (!value || !sameDraft(deferred, value, value.root))) {
      deferred = undefined;
      progress();
    }
    options.draft(value ?? null);
  };
  function hold(target?: Target) {
    pending = target;
    options.pending?.(target ?? null);
  }
  function show(target: Target, force = false) {
    if (!target || (!force && (target.at <= stamp || (pending && pending.at >= target.at)))) return;
    if (!status || !pipe.ready) {
      requested = target;
      return;
    }
    if (target.root && target.root !== status.root) {
      requested = target;
      report("The session is in another folder.");
      return;
    }
    if (target.kind === "open") {
      stamp = target.at;
      requested = undefined;
      hold();
      return;
    }
    const occupied =
      writing ||
      attaching ||
      surface.editing ||
      panel.open ||
      window.getSelection()?.toString() ||
      performance.now() - lastInteraction < 700;
    if (writing || (!force && occupied)) {
      requested = undefined;
      hold(target);
      return;
    }
    // A worker can disappear during a reveal. Keep the pending read until
    // the replacement page has an actual destination. Writes never use this path.
    requested = target;
    attempt(() => open(target, true, target))();
  }

  async function offer(root: string) {
    if (draft || !options.recover || !options.claim) return;
    const candidate = await options.recover(root);
    if (!candidate || draft || status?.root !== root || !pipe.ready) return;
    recovery = { ...candidate, root };
    if (
      !surface.editing &&
      !attaching &&
      !panel.open &&
      document.querySelector("#notice")?.hasAttribute("hidden")
    )
      report("Draft from a closed session", action("View draft", showRecovery));
  }
  function showRecovery() {
    const item = recovery;
    if (!item || draft || writing || item.root !== status?.root) return;
    const take = (discard: boolean) =>
      attempt(async () => {
        if (
          !options.claim ||
          draft ||
          attaching ||
          surface.editing ||
          writing ||
          item !== recovery ||
          status?.root !== item.root
        )
          return;
        panel.close();
        let claimed = false;
        await mutation(async () => {
          const saved = await options.claim!(item.root, item.id, discard);
          if (item !== recovery || status?.root !== item.root) return;
          recovery = undefined;
          report();
          if (saved && !discard && !draft && saved.root === item.root && saved.path === item.path) {
            draft = saved;
            claimed = true;
          }
        });
        if (claimed) await open({ kind: "file", path: item.path });
      });
    modal(
      "View draft",
      [el("p", "filename", item.path)],
      [
        action("Discard draft", () =>
          modal(
            "Discard draft",
            [el("p", "filename", item.path)],
            [action("Cancel", showRecovery), action("Discard draft", take(true), "primary")],
          ),
        ),
        action("View draft", take(false), "primary"),
      ],
    );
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
        commits = new CommitDialog();
        unknownWrite = false;
        afterHook = deferred = undefined;
        recovery = undefined;
        offsets.clear();
        pos = -1;
        route = { kind: "file" };
        surface.reset();
        source = patch = revision = undefined;
      }
      if (first && options.lastRoute?.root === next.root) {
        const { top, ...saved } = options.lastRoute;
        if (top) offsets.set(keyOf(saved), { top });
        route = saved;
      }
      const initial = first;
      first = false;
      status = next;
      progress();
      if (requested?.kind === "open") show(requested);
      const target = requested;
      requested = undefined;
      if (surface.editing) {
        if (target && target.at > stamp) hold(target);
        sidebar.update(next, route, revision, true);
        report();
        return;
      }
      if (draft?.root === next.root && (initial || hasDraft() || !route.path)) {
        if (target && target.at > stamp) hold(target);
        await open({ kind: "file", path: draft.path }, initial);
        if (pending)
          report(
            "An agent pointed here.",
            action("Show", () => show(pending!, true)),
          );
      } else if (target && target.at > stamp) show(target);
      else await open(route, false);
      if (!draft) attempt(() => offer(next.root))();
    } finally {
      busy(false);
      progress();
      if (pipe.ready) await resumeSave();
    }
  }
  // Observe only the visible view. An agent's writes may update its contents,
  // never its focus, current route, or selection. Do not fetch an unchanged file.
  async function observe(requested = false) {
    if (
      !status ||
      checking ||
      committing() ||
      attaching ||
      writing ||
      !pipe.ready ||
      document.hidden ||
      panel.open ||
      workspace.getAttribute("aria-busy") === "true" ||
      window.getSelection()?.toString() ||
      (!requested && performance.now() - lastInteraction < 1200)
    )
      return;
    const token = generation;
    checking = true;
    try {
      if (status.git && (!workspace.classList.contains("collapsed") || route.kind === "diff")) {
        const current = await pipe.call("status");
        if (token !== generation || writing) return;
        if (current.committing) {
          temporary();
          return;
        }
        if (JSON.stringify(current) !== JSON.stringify(status)) {
          status = current;
          await sidebar.refresh(current);
          if (token !== generation || writing) return;
          if (patch && current.index !== reviewedIndex) header();
        }
      }
      if (requested || !route.path || route.commit || hasDraft() || surface.editing || compare)
        return;
      const version = patch?.version ?? source?.version;
      if (!version) return;
      const now = await pipe.call("version", { path: route.path, staged: !!route.staged });
      if (token === generation && now.committing) {
        temporary();
        return;
      }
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
    progress();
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
    if (narrow.matches && (next.path || next.kind !== "file")) workspace.classList.add("collapsed");
    const token = ++generation;
    panel.close();
    if (keyOf(next) !== keyOf(route)) document.getElementById("find")?.remove();
    report();
    busy(true);
    const previous = route;
    const prevKey = keyOf(route);
    if (source || patch) {
      offsets.delete(prevKey);
      offsets.set(prevKey, compare && beforeCompare ? beforeCompare : surface.capture());
    }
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
      if (
        current.kind === "file" &&
        draft &&
        draft.root === status.root &&
        draft.path === current.path
      ) {
        // The disk copy can disappear while the page is closed. Keep the
        // private draft readable and copyable without recreating that file.
        data = { text: "", version: "", editable: false };
        if (error instanceof Error && error.message === "missing") missingDraft();
        else
          report(
            explain(error),
            action("Copy", () => options.copy?.(draft!.text)),
            action("Discard draft", discard),
          );
      } else {
        sidebar.update(status, previous, revision);
        report(
          explain(error),
          action(
            "Retry",
            attempt(() => open(next, push, target)),
          ),
        );
        return;
      }
    } finally {
      if (token === generation) busy(false);
    }
    if (token !== generation) return;
    if (target?.at && requested?.at === target.at) {
      requested = undefined;
      stamp = target.at;
      hold();
    }
    route = current;
    options.visited?.({
      root: status.root,
      ...current,
      top: offsets.get(keyOf(current))?.top ?? 0,
    });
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
    const transient = !!(data?.committing || delta?.committing || committing());
    afterHook = transient ? target : undefined;
    if (transient && !current.commit) {
      if (data) {
        data.committing = true;
        data.editable = false;
      }
      if (delta) delta.committing = true;
      temporary();
    }
    sidebar.update(status, current, selected, !push);
    draw();
    const saved = offsets.get(keyOf(current));
    if (saved !== undefined && !target && !corresponding) surface.restore(saved);
    if (corresponding && current.path && !target)
      surface.show({
        kind: "file",
        root: status.root,
        at: 0,
        from: corresponding,
        to: corresponding,
      });
    if (transient && !current.commit) return;
    if (target?.version && target.version !== (data?.version ?? delta?.version))
      report("The file changed since the agent pointed here.");
    else if (target?.from && (!hasDraft() || !target.at)) surface.show(target);
    if (hasDraft() && source?.version && draft && !sameVersion(draft.version, source.version))
      conflict();
    if (draft && draft.root !== status.root) displaced();
  }
  function displaced() {
    report(
      "A draft from another folder is still open.",
      action("Copy", () => options.copy?.(draft!.text)),
      action("Discard draft", discard),
    );
  }
  function redraw(anchor = surface.capture()) {
    draw();
    surface.restore(anchor);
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
        const hunk = patch.patch.indexOf("\n@@ ");
        if (hunk >= 0) {
          const body = patch.patch.slice(hunk);
          const additions = body.match(/^\+/gm)?.length ?? 0;
          const deletions = body.match(/^-/gm)?.length ?? 0;
          if (additions) review.append(el("small", "additions", "+" + additions));
          if (deletions) review.append(el("small", "deletions", "−" + deletions));
        }
        review.append(
          action(surface.split ? "Unified" : "Split", () => {
            surface.split = !surface.split;
            redraw();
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
    if (path) toolbar.append(sheet(path));
    toolbar.append(title);

    if (path && hasDraft()) {
      const indicator = el("small", "draft", say("Draft"));
      indicator.title = say("Draft");
      toolbar.append(indicator);
    }
    if (path && compare) {
      toolbar.append(
        action("Back", () => {
          compare = false;
          redraw(beforeCompare);
          conflict();
        }),
      );
    } else if (path && surface.editing) {
      toolbar.append(
        action("Done", () => {
          redraw();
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
        !committing() &&
        !patch.truncated &&
        status?.index &&
        status.index === reviewedIndex &&
        (patch.patch || status.files.some((f) => f.path === path && f.unstaged === "U"))
      ) {
        toolbar.append(action(route.staged ? "Unstage" : "Stage", attempt(stage), "raised"));
      }
      const label = route.commit ? "Working tree" : "Open file";
      const file = icon(
        "doc",
        label,
        attempt(() => open({ kind: "file", path })),
      );
      file.classList.add("open-file");
      file.append(el("span", "cut", say(label)));
      toolbar.append(file);
    }
    toolbar.append(icon("more", "More", more));
    const key = toolbar.querySelector("button.raised, button.primary");
    if (key && source) key.prepend(glyph(surface.editing ? "save" : "edit"));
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
            const place = compare ? beforeCompare : surface.capture();
            compare = false;
            redraw(place);
            attempt(refresh)();
          },
          "primary",
        ),
      ],
    );
  }
  function missingDraft() {
    report(
      "The file is missing.",
      action(
        "Save as a new file",
        attempt(() => save(true)),
      ),
      action("Copy", () => options.copy?.(draft!.text)),
      action("Discard draft", discard),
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
          if (disk.committing) {
            temporary();
            return;
          }
          source = disk;
          beforeCompare = surface.capture();
          surface.compare(route.path, disk.text, draft.text);
          surface.restore(beforeCompare);
          compare = true;
          header();
          report(
            "Compare",
            action("Use the version on disk", discard),
            action("Keep draft", () => {
              if (!draft) return;
              keep({ ...draft, version: disk.version });
              compare = false;
              redraw(beforeCompare);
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
    const label = toolbar.querySelector<HTMLButtonElement>(".raised");
    if (label) {
      label.disabled = true;
      label.textContent = say("Loading…");
    }
    const loading = surface.edit(route.path, activeText());
    attaching = loading;
    try {
      await loading;
    } finally {
      if (attaching === loading) attaching = undefined;
      header();
    }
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
    toolbar.querySelector(".saved")?.remove();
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
  type Save = { source: Source; requested?: string };
  let pendingSave: Save | undefined;
  async function save(recreate = false, resume?: Draft) {
    // The first keystrokes may be in the handoff buffer until Pierre attaches.
    // Honour the shortcut only for the document that received it.
    if (attaching) {
      const current = source,
        token = generation;
      await attaching;
      if (source !== current || generation !== token || !surface.editing) return;
    }
    if (pendingSave && pendingSave.source === source && surface.editing) {
      // A slow connection can leave the prior Save in flight. Snapshot only
      // what this next keystroke asked to save, never text typed after it.
      pendingSave.requested = surface.content;
      return;
    }
    if (writing || compare || !draft || !hasDraft() || !source || !route.path) return;
    const file = resume ?? draft;
    if (!status || !sameDraft(file, draft, status.root)) return;
    if (!pipe.ready || committing()) {
      if (recreate) {
        missingDraft();
        return;
      }
      later(file);
      return;
    }
    if (!source.editable && !recreate) {
      if (!source.version) missingDraft();
      return;
    }
    const current = source;
    const token = generation;
    await mutation(async () => {
      const job: Save = { source: current };
      pendingSave = job;
      let saving = file;
      let confirmed = false;
      try {
        let written: Source | undefined;
        if (resume) {
          const disk = await pipe.call("read", { path: file.path });
          if (!sameDraft(file, draft, status?.root ?? "") || token !== generation) return;
          written = reconcile(file, current, disk);
        }
        for (;;) {
          confirmed = false;
          if (new TextEncoder().encode(saving.text).length > limit) throw Error("tooLarge");
          if (!recreate && !written && !sameVersion(saving.version, current.version))
            throw Error("changed");
          const reply =
            written ??
            (await pipe.call("save", {
              path: saving.path,
              text: saving.text,
              version: saving.version,
              recreate,
            }));
          written = undefined;
          confirmed = true;
          if (current !== source || token !== generation) return;
          if (recreate) current.editable = true;
          recreate = false;
          current.text = saving.text;
          current.version = reply.version;
          const after = surface.content ?? draft?.text ?? saving.text;
          keep(
            after === saving.text ? undefined : { ...saving, version: reply.version, text: after },
          );
          options.preview(after);
          report();
          if (status) {
            const next = await pipe.call("status");
            if (current !== source || token !== generation || next.root !== file.root) return;
            status = next;
            progress();
            sidebar.update(status, route, revision);
          }
          if (job.requested === undefined || job.requested === current.text) break;
          saving = { ...file, version: reply.version, text: job.requested };
          job.requested = undefined;
        }
        if (!draft) {
          const done = el("small", "saved", say("Saved"));
          setTimeout(() => {
            if (!draft && source === current) {
              toolbar.querySelector("strong")?.after(done);
              setTimeout(() => done.remove(), 1800);
            }
          }, 0);
        }
      } catch (error) {
        if (
          error instanceof Error &&
          (error.message === "offline" || error.message === "committing")
        ) {
          if (error.message === "offline" && pipe.ready && token === generation) {
            unknownWrite = true;
            progress();
            return;
          }
          if (error.message === "committing") temporary();
          if (recreate) {
            missingDraft();
            return;
          }
          if (job.requested !== undefined && draft) later({ ...draft, text: job.requested });
          else if (!confirmed) later(saving);
          return;
        }
        if (error instanceof Error && error.message === "missing") {
          missingDraft();
          return;
        }
        if (error instanceof Error && error.message === "changed") {
          conflict();
          return;
        }
        throw error;
      } finally {
        pendingSave = undefined;
      }
    });
    if (pipe.ready && deferred && !committing()) await resumeSave();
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
      try {
        status = await pipe.call(route.staged ? "unstage" : "stage", {
          path: route.path,
          index: reviewedIndex,
          version: patch!.version,
        });
      } catch (error) {
        if (error instanceof Error && error.message === "offline") {
          unknownWrite = true;
          progress();
        }
        if (error instanceof Error && error.message === "committing") temporary();
        throw error;
      }
    });
    await open({ ...route, staged: !route.staged });
  }
  async function finishCommit(next: Status | undefined, follow: boolean) {
    if (next && next.root === status?.root) status = next;
    progress();
    header();
    if (!status || !next || !pipe.ready || next.root !== status.root || next.committing) return;
    if (follow && !draft && !surface.editing) {
      await open({ kind: "commit", commit: next.head });
      return;
    }
    if (follow) report("Changes committed");
    sidebar.update(status, route, revision);
    if (!surface.editing && (source?.committing || patch?.committing)) {
      if (panel.open) {
        const token = generation;
        panel.addEventListener(
          "close",
          () => {
            if (token === generation && !panel.open && pipe.ready && !committing())
              attempt(refresh)();
          },
          { once: true },
        );
        return;
      }
      const target = afterHook;
      afterHook = undefined;
      await open(route, false, target);
    }
    await resumeSave();
  }
  function commit() {
    if (writing || committing() || !status || !pipe.ready) return;
    const dialog = commits;
    const token = generation;
    dialog.show(
      status,
      async (index, message) => {
        progress();
        header();
        try {
          return await pipe.call("commitStaged", { index, message });
        } catch (error) {
          if (error instanceof Error && error.message === "committing") temporary();
          throw error;
        }
      },
      async (result, here) => {
        if (dialog !== commits) return;
        // A rejecting hook can restore a temporary stash too. Re-read Git
        // before continuing a Save that waited for this commit to finish.
        if (!result && !dialog.uncertain && pipe.ready) {
          const latest = await pipe.call("status");
          if (dialog === commits) await finishCommit(latest, false);
        } else await finishCommit(result, here && token === generation);
      },
    );
  }
  const { find, quick } = navigation(
    pipe,
    surface,
    () => ({ path: route.path, text: activeText(), generation }),
    (path, line) =>
      open(
        { kind: "file", path },
        true,
        line ? { kind: "file", at: 0, root: status!.root, from: line, to: line } : undefined,
      ),
  );
  function more() {
    const entries = [action("Go to file", quick), action("Refresh", attempt(refresh))];
    if (recovery && !draft && !surface.editing) entries.push(action("View draft", showRecovery));
    if (surface.editing) {
      entries.push(
        action("Go to definition", () => surface.jump(false)),
        action("Go to implementation", () => surface.jump(true)),
      );
    }
    if (draft) {
      if (draft.root !== status?.root)
        entries.push(action("Copy", () => options.copy?.(draft!.text)));
      else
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
          redraw();
        }),
      );
      if (source && route.path)
        entries.push(
          action("Open in plain text", () => {
            const anchor = surface.capture();
            surface.fileView(route.path!, activeText(), true);
            surface.restore(anchor);
          }),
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
    if (
      !committing() &&
      status?.git &&
      status.files.some((f) => f.staged) &&
      !document.getElementById("staged")
    )
      entries.push(action("Commit staged", commit));
    for (const node of entries)
      node.addEventListener("click", () => panel.close(), { capture: true });
    modal("More", entries);
  }
  // Reserve Save for the active document even if the embedded editor handles
  // its own keys. Never fall through to a browser's Save Page command.
  window.addEventListener(
    "keydown",
    (event) => {
      if (
        !(mac ? event.metaKey : event.ctrlKey) ||
        (event.key.toLowerCase() !== "s" && event.code !== "KeyS") ||
        event.altKey ||
        event.shiftKey ||
        event.isComposing
      )
        return;
      event.preventDefault();
      if (!panel.open && !event.repeat) attempt(save)();
    },
    true,
  );
  window.addEventListener("keydown", (event) => {
    if (panel.open || event.defaultPrevented) return;
    if (event.key === "Escape") {
      if (narrow.matches && !workspace.classList.contains("collapsed")) {
        workspace.classList.add("collapsed");
        return;
      }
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
    if (!(mac ? event.metaKey : event.ctrlKey)) return;
    const keys: Record<string, () => void> = {
      p: quick,
      b: () => workspace.classList.toggle("collapsed"),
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
        afterHook = undefined;
      },
      { passive: true },
    );
  document.querySelector("section")?.addEventListener("click", (event) => {
    if (event.target === event.currentTarget && narrow.matches)
      workspace.classList.add("collapsed");
  });
  // A second click on the selected row doesn't change Pierre's selection.
  document.getElementById("list")?.addEventListener("click", (event) => {
    if (
      narrow.matches &&
      event
        .composedPath()
        .some(
          (part) =>
            part instanceof HTMLElement &&
            part.dataset.itemType === "file" &&
            part.dataset.itemPath === route.path,
        )
    )
      workspace.classList.add("collapsed");
  });
  const language = options.language || "en";
  document.documentElement.lang = language;
  useLanguage(language);
  for (const [index, face] of ["Regular", "Medium", "SemiBold", "Bold", "Heavy"].entries()) {
    document.fonts.add(
      new FontFace("App UI", `url(fonts/${face}.otf)`, {
        weight: String(400 + index * 100),
        display: "swap",
      }),
    );
  }
  const rescale = (scale: number) =>
    document.documentElement.style.setProperty("--scale", String(scale));
  rescale(options.scale ?? 1);
  configure(language);
  surface.theme(options.theme);
  header();
  queueMicrotask(() => options.ready());
  return {
    attach: attempt(connect),
    detach() {
      pipe.detach();
      generation++;
      if (!commits.running && !deferred)
        report("The connection was lost. Check the result before trying again.");
    },
    deliver: (frame: string) => pipe.deliver(frame),
    restyle: (theme: Theme) => surface.theme(theme),
    rescale,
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
