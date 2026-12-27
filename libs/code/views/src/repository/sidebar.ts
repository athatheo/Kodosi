import type { FileTree, GitStatus, GitStatusEntry } from "@pierre/trees";
import type { Bridge, Commit, Listing, Revision, Route, Status } from "../bridge";
import { workspace } from "../controls";
import { action, attempt, button, el, glyph, nameOf, sheet, treeAppearance } from "../ui";
import { say, treeLabels } from "../words";
import { commitGraph } from "./graph";

const list = document.getElementById("list")!;
const tabs = document.querySelector("nav")!;
const repository = document.getElementById("repository")!;

// A folder too large to list in full says so under the list, where it is cut.
const partial = el("small", "partial", say("The list is incomplete."));
partial.hidden = true;
list.after(partial);

function children(result: Listing) {
  if (result.truncated) partial.hidden = false;
  const paths = result.entries.map((e) => e.path + (e.directory ? "/" : ""));
  return { paths, unloadedDirectories: paths.filter((p) => p.endsWith("/")) };
}

function gitStatus(letter: string): GitStatus {
  switch (letter) {
    case "A":
      return "added";
    case "D":
      return "deleted";
    case "?":
      return "untracked";
    case "R":
      return "renamed";
    default:
      return "modified";
  }
}
function marks(status?: Status): GitStatusEntry[] {
  return (
    status?.files.map((f) => ({ path: f.path, status: gitStatus(f.unstaged || f.staged) })) ?? []
  );
}

type Changed = { path: string; status: string };
interface Directory {
  dirs: Map<string, Directory>;
  files: Changed[];
}
function directory(): Directory {
  return { dirs: new Map(), files: [] };
}

export class Sidebar {
  private tree?: FileTree;
  private generation = 0;
  private commits: Commit[] = [];
  private more = false;
  private historyHead?: string;
  private expanded: readonly string[] = [];
  private git = false;
  get visible() {
    return !workspace.classList.contains("collapsed");
  }
  get reviewing() {
    return this.visible && this.git;
  }
  get folders() {
    if (!this.visible) return [];
    // When the Git tree replaces the folder tree, continue following the
    // directories of its changed files and the folders the person opened.
    const folders = new Set<string>();
    for (const dir of this.tree?.getExpandedPaths() ?? this.expanded) {
      folders.add(dir.replace(/\/$/, ""));
      if (folders.size >= 24) break;
    }
    if (this.git && this.status)
      for (const { path } of this.status.files) {
        if (folders.size >= 24) break;
        const end = path.lastIndexOf("/");
        if (end > 0) folders.add(path.slice(0, end));
      }
    return [...folders];
  }
  private get path() {
    return this.route?.path;
  }
  private status?: Status;
  private route?: Route;
  private revision?: Revision;
  private folded = new Set<string>();
  private expandedCommit?: string;
  private commitOpen = true;
  private revealGitRow = false;
  constructor(
    private bridge: Bridge,
    private select: (route: Route) => void,
    private commit: () => void,
    private sync: () => void,
    private watch: () => void,
  ) {
    new ResizeObserver(() => this.reveal()).observe(list);
    list.addEventListener("keydown", (event) => this.step(event));
    list.addEventListener("focusin", (event) => {
      if (event.target instanceof HTMLElement && event.target.dataset.nav) this.stop(event.target);
    });
  }
  // The Git list is one Tab stop. Arrow keys move between its rows and open
  // or close a folder, as in a tree.
  private stop(row?: HTMLElement) {
    if (!this.git) return;
    const rows = list.querySelectorAll<HTMLElement>("[data-nav]");
    const keep = row ?? list.querySelector<HTMLElement>(".current") ?? rows[0];
    for (const each of rows) each.tabIndex = each === keep ? 0 : -1;
  }
  private step(event: KeyboardEvent) {
    const from = event.target;
    if (!this.git || !(from instanceof HTMLElement) || !from.dataset.nav) return;
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const holder = from.parentElement instanceof HTMLDetailsElement ? from.parentElement : null;
    const fold = from.tagName === "SUMMARY" ? holder : null;
    // A row inside a closed folder has no box.
    const rows = [...list.querySelectorAll<HTMLElement>("[data-nav]")].filter(
      (row) => row.getClientRects().length,
    );
    const at = rows.indexOf(from);
    let to: HTMLElement | null | undefined;
    if (event.key === "ArrowDown") to = rows[at + 1];
    else if (event.key === "ArrowUp") to = rows[at - 1];
    else if (event.key === "Home") to = rows[0];
    else if (event.key === "End") to = rows.at(-1);
    else if (event.key === "ArrowRight" && fold) {
      if (fold.open) to = rows[at + 1];
      else fold.open = true;
    } else if (event.key === "ArrowLeft") {
      if (fold?.open) fold.open = false;
      else to = from.parentElement?.closest("details")?.querySelector<HTMLElement>("summary");
      if (to === from) to = holder?.parentElement?.closest("details")?.querySelector("summary");
    } else return;
    event.preventDefault();
    if (!to) return;
    to.focus();
    to.scrollIntoView({ block: "nearest" });
  }
  toggle(show = !this.visible) {
    if (show === this.visible) return;
    workspace.classList.toggle("collapsed", !show);
    this.render();
    this.watch();
    if (show) this.sync();
  }
  private tab(git: boolean) {
    if (git === this.git) return;
    this.git = git;
    this.render();
    this.watch();
    if (git) this.sync();
  }
  private header(status: Status) {
    tabs.hidden = !status.git;
    tabs.replaceChildren(
      ...(["Folder", "Git"] as const).map((label, index) => {
        const tab = action(
          label,
          () => this.tab(index === 1),
          this.git === (index === 1) ? "chosen" : "",
        );
        tab.prepend(glyph(index ? "branch" : this.git ? "folder" : "folderOpen"));
        tab.setAttribute("aria-pressed", String(tab.className === "chosen"));
        return tab;
      }),
    );
    repository.replaceChildren(glyph("repo"), el("strong", "cut grow", status.name));
    if (status.git)
      repository.append(
        glyph("branch"),
        el(
          "small",
          "cut",
          status.branch === "(detached)" ? status.head.slice(0, 8) : status.branch,
        ),
      );
  }
  reset() {
    this.historyHead = undefined;
    this.route = undefined;
    this.folded.clear();
    this.expandedCommit = undefined;
    this.expanded = [];
    this.commits = [];

    this.tree?.cleanUp();
    this.tree = undefined;
    this.generation++;
  }
  update(status: Status, route: Route, revision?: Revision, force = false) {
    const path = route.path;
    // Keep the active tab when the same file switches between source and diff.
    const sameFile =
      this.status?.root === status.root &&
      this.path === path &&
      this.route?.commit === route.commit &&
      (this.route?.kind === route.kind || (!!path && !route.commit));
    const git = status.git && (sameFile ? this.git : route.kind !== "file");
    const changed = status !== this.status;
    const reuse = !force && this.status?.root === status.root && this.git === git && this.tree;
    this.revealGitRow =
      git &&
      !!path &&
      (this.path !== path ||
        this.route?.commit !== route.commit ||
        this.route?.kind !== route.kind ||
        !!this.route?.staged !== !!route.staged);
    this.route = route;
    if (this.expandedCommit !== revision?.oid) {
      this.expandedCommit = revision?.oid;
      this.commitOpen = true;
    }
    this.revision = revision;
    this.status = status;

    this.git = git;
    if (!this.visible) return;
    if (reuse && path && reuse.getItem(path)) {
      if (changed) reuse.setGitStatus(marks(status));
      reuse.restoreSelection([path], path);
      reuse.scrollToPath(path, { focus: false });
      return;
    }
    this.render();
  }
  // An explicit reveal can land in a collapsed folder or far outside a long
  // list. Open just its ancestors. Background refreshes leave the list alone.
  private reveal() {
    if (!this.revealGitRow || !list.clientHeight) return;
    const row = list.querySelector(".current");
    if (!row) return;
    this.revealGitRow = false;
    for (let parent = row.parentElement; parent && parent !== list; parent = parent.parentElement) {
      if (parent instanceof HTMLDetailsElement) parent.open = true;
    }
    row.scrollIntoView({ block: "nearest" });
  }
  refresh(status: Status) {
    this.status = status;
    if (!this.visible) return;
    if (this.git && !status.git) {
      this.tab(false);
      return;
    }
    if (this.git) {
      const active = document.activeElement;
      const key =
        active instanceof HTMLElement && list.contains(active) ? active.dataset.nav : undefined;
      this.render();
      this.watch();
      if (key)
        Array.from(list.querySelectorAll<HTMLElement>("[data-nav]"))
          .find((row) => row.dataset.nav === key)
          ?.focus({ preventScroll: true });
      return;
    }
    this.header(status);
    const tree = this.tree;
    if (!tree) return;
    tree.setGitStatus(marks(status));
  }
  async refreshFolders(paths?: string[]) {
    const tree = this.tree;
    if (!tree) return;
    const visible = ["", ...this.folders];
    const changed = paths ? visible.filter((p) => paths.includes(p)) : visible;
    for (const dir of changed.sort((a, b) => a.length - b.length)) {
      if (tree !== this.tree) return;
      if (dir && !tree.getItem(dir + "/")) continue;
      const listing = await this.bridge.call("list", { path: dir });
      if (tree !== this.tree) return;
      if (!listing.truncated) tree.replaceChildren(dir ? dir + "/" : null, children(listing));
    }
  }
  private render() {
    const status = this.status;
    if (!status) return;
    const generation = ++this.generation;
    if (this.tree) {
      this.expanded = [...this.tree.getExpandedPaths()];
      this.tree.cleanUp();
      this.tree = undefined;
    }
    document.getElementById("staged")?.remove();
    list.replaceChildren();
    if (!this.visible) return;
    this.header(status);
    if (this.git && status.index && !status.truncated && status.files.some((f) => f.staged)) {
      const commit = action("Commit staged", this.commit, "raised");
      commit.id = "staged";
      list.after(commit);
    }
    list.className = this.git ? "git" : "files";
    partial.hidden = true;
    if (!this.git) {
      attempt(() => this.browse(generation))();
      return;
    }
    if (status.truncated) list.append(el("small", "", say("The list is incomplete.")));
    const unstaged = status.files
      .filter((f) => f.unstaged)
      .map((f) => ({ path: f.path, status: f.unstaged }));
    const staged = status.files
      .filter((f) => f.staged)
      .map((f) => ({ path: f.path, status: f.staged }));
    const changes = this.groups(unstaged, false);
    if (!unstaged.length && !staged.length) changes.push(el("p", "quiet", say("No changes")));
    if (staged.length)
      changes.push(this.section("Staged", this.groups(staged, true), staged.length));
    list.append(this.section("Changes", changes, unstaged.length));
    this.stop();
    if (!this.revision) this.reveal();
    if (this.historyHead === status.head) this.fillHistory();
    else attempt(() => this.history(0, generation))();
  }
  private async browse(generation: number) {
    const [{ FileTree }, initial] = await Promise.all([
      import("@pierre/trees"),
      this.bridge.call("list"),
    ]);
    if (generation !== this.generation) return;
    const path = this.path;
    const state = children(initial);
    // Only expand ancestors of a requested path. Ordinary directories are fetched
    // on demand even in a very large worktree.
    const parents: string[] = [];
    for (const part of path?.split("/").slice(0, -1) ?? []) {
      const dir = (parents.at(-1) ?? "") + part + "/";
      if (parents.length >= 24 || !state.unloadedDirectories.includes(dir)) break;
      const loaded = children(await this.bridge.call("list", { path: dir.slice(0, -1) }));
      if (generation !== this.generation) return;
      parents.push(dir);
      state.unloadedDirectories = state.unloadedDirectories.filter((p) => p !== dir);
      state.unloadedDirectories.push(...loaded.unloadedDirectories);
      state.paths.push(...loaded.paths);
    }
    const selected = path && state.paths.includes(path) ? [path] : [];
    const tree = (this.tree = new FileTree({
      ...state,
      initialSelectedPaths: selected,
      flattenEmptyDirectories: false,
      initialExpansion: "closed",
      initialExpandedPaths: [
        ...new Set([...parents, ...this.expanded.filter((p) => state.paths.includes(p))]),
      ],
      labels: treeLabels(),
      ...treeAppearance,
      gitStatus: marks(this.status),
      nameTruncationPriority: "start",
      stickyFolders: true,
      itemHeight: 28,
      search: false,
      renaming: false,
      dragAndDrop: false,
      onExpandedChange: () => queueMicrotask(this.watch),
      onSelectionChange: (paths) => {
        const file = paths.at(-1);
        if (file && !file.endsWith("/") && file !== this.path && generation === this.generation)
          this.select({ kind: "file", path: file });
      },
    }));
    tree.loadOnExpand(async (dir) =>
      children(await this.bridge.call("list", { path: dir.replace(/\/$/, "") })),
    );
    tree.render({ containerWrapper: list });
    this.watch();
    if (selected[0]) tree.scrollToPath(selected[0], { focus: false });
  }
  private fold(key: string, summary: HTMLElement, children: HTMLElement[], cls: string) {
    const holder = el("details", cls);
    holder.open = !this.folded.has(key);
    summary.dataset.nav = key;
    summary.prepend(glyph("forward"));
    holder.append(summary, ...children);
    holder.ontoggle = () => {
      if (!holder.isConnected) return;
      if (holder.open) this.folded.delete(key);
      else this.folded.add(key);
    };
    return holder;
  }
  private section(label: "Changes" | "Commits" | "Staged", items: HTMLElement[], count?: number) {
    const summary = el("summary");
    summary.append(
      glyph(label === "Commits" ? "history" : "diff"),
      el("span", "grow cut", say(label)),
    );
    if (count) summary.append(el("small", "count", String(count)));
    return this.fold(label, summary, items, "group");
  }
  private groups(paths: Changed[], staged: boolean, commit?: string) {
    const root = directory();
    for (const entry of paths) {
      let dir = root;
      for (const part of entry.path.split("/").slice(0, -1)) {
        if (!dir.dirs.has(part)) dir.dirs.set(part, directory());
        dir = dir.dirs.get(part)!;
      }
      dir.files.push(entry);
    }
    const titles = treeLabels().gitStatusTitles;
    const render = (dir: Directory, parent: string): HTMLElement[] => {
      const result: HTMLElement[] = [];
      for (const [name, child] of dir.dirs) {
        let path = parent + name,
          current = child;
        // Fold a long chain of otherwise empty directories into a single label.
        let label = name;
        while (current.files.length === 0 && current.dirs.size === 1 && parent.length > 0) {
          const [next, sub] = current.dirs.entries().next().value!;
          label += "/" + next;
          path += "/" + next;
          current = sub;
        }
        const summary = el("summary");
        summary.append(glyph("folder"), glyph("folderOpen"), el("span", "grow cut", label));
        summary.title = path;
        const kids = el("div", "children");
        kids.append(...render(current, path + "/"));
        result.push(
          this.fold(
            (commit ?? (staged ? "index" : "work")) + ":" + path,
            summary,
            [kids],
            "folder",
          ),
        );
      }
      for (const { path, status } of dir.files) {
        const row = button(
          "",
          () =>
            this.select(commit ? { kind: "commit", path, commit } : { kind: "diff", path, staged }),
          "path",
        );
        row.dataset.nav = JSON.stringify([commit, staged, path]);
        row.title = path;
        const badge = el("small", "badge " + gitStatus(status), status);
        badge.title =
          status === "U" ? say("Resolve conflicts before committing.") : titles[gitStatus(status)];
        badge.setAttribute("aria-label", badge.title);
        row.append(sheet(), el("span", "cut grow", nameOf(path)), badge);
        if (
          this.path === path &&
          this.route?.kind !== "file" &&
          (this.route?.commit ?? undefined) === commit &&
          !!this.route?.staged === staged
        ) {
          row.classList.add("current");
          row.setAttribute("aria-current", "true");
        }
        result.push(row);
      }
      return result;
    };
    return render(root, "");
  }
  private async history(skip: number, generation: number) {
    const head = this.status?.head;
    const page = head
      ? await this.bridge.call("history", { skip, head })
      : { commits: [], more: false };
    if (generation !== this.generation || (skip && this.commits.length !== skip)) return;
    this.commits = skip ? [...this.commits, ...page.commits] : page.commits;
    this.more = page.more && this.commits.length < 500;
    this.historyHead = head;
    this.fillHistory();
  }
  private fillHistory() {
    const items: HTMLElement[] = [];
    const current = this.revision;
    const history =
      current && !this.commits.some((c) => c.oid === current.oid)
        ? [current, ...this.commits]
        : this.commits;
    const graph = commitGraph(this.commits);
    const date = new Intl.DateTimeFormat(document.documentElement.lang, {
      day: "numeric",
      month: "short",
    });
    for (const c of history) {
      const rail = graph.get(c.oid) ?? commitGraph([c]).get(c.oid)!;
      const row = button(
        "",
        () => {
          if (this.revision?.oid === c.oid) {
            this.commitOpen = !this.commitOpen;
            this.fillHistory();
          } else this.select({ kind: "commit", commit: c.oid });
        },
        "revision",
      );
      row.setAttribute("aria-expanded", String(current?.oid === c.oid && this.commitOpen));
      row.append(rail.node);
      row.dataset.nav = c.oid;
      row.title = c.subject + " · " + c.author + " · " + c.oid;
      row.append(el("span", "grow cut", c.subject), el("small", "", date.format(c.time * 1000)));
      items.push(row);
      if (c.oid === current?.oid && this.commitOpen) {
        const expanded = el("div", "revision-files");
        expanded.style.paddingLeft = Number(rail.node.getAttribute("width")) + 4 + "px";
        expanded.append(rail.rails(), ...this.groups(current.files, false, c.oid));
        items.push(expanded);
        if (current.truncated) items.push(el("small", "", say("The list is incomplete.")));
      }
    }
    if (this.more) {
      const more = action(
        "More",
        attempt(async () => {
          more.disabled = true;
          try {
            await this.history(this.commits.length, this.generation);
          } finally {
            more.disabled = false;
          }
        }),
      );
      items.push(more);
    }
    if (!items.length) items.push(el("p", "quiet", say("No commits")));
    const group = this.section("Commits", items);
    if (list.lastElementChild?.id === "history") list.lastElementChild.remove();
    group.id = "history";
    list.append(group);
    if (this.revision) this.reveal();
    const held = document.activeElement;
    this.stop(held instanceof HTMLElement && list.contains(held) ? held : undefined);
  }
}
