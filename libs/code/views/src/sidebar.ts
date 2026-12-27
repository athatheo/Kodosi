import type { FileTree } from "@pierre/trees";
import type { Bridge, Commit, Listing, Revision, Status, Target } from "./bridge";
import { action, attempt, button, el, nameOf, report } from "./ui";
import { say, treeLabels, type Word } from "./words";

export type Route = Pick<Target, "kind" | "path" | "staged" | "commit">;
const list = document.getElementById("list")!;
const tabs = document.querySelector("nav")!;
const repository = document.getElementById("repository")!;

function children(result: Listing) {
  if (result.truncated) report("The list is incomplete.");
  const paths = result.entries.map((e) => e.path + (e.directory ? "/" : ""));
  return { paths, unloadedDirectories: paths.filter((p) => p.endsWith("/")) };
}

function section(label: Word, items: HTMLElement[], open = true) {
  const holder = el("details");
  holder.open = open;
  holder.append(el("summary", "", say(label)), ...items);
  return holder;
}

export class Sidebar {
  private commit: () => void;
  private bridge: Bridge;
  private select: (route: Route) => void;
  private tree?: FileTree;
  private generation = 0;
  private commits: Commit[] = [];
  private more = false;
  private historyHead?: string;
  private expanded: readonly string[] = [];
  private git = false;
  private path?: string;
  private status?: Status;
  private route?: Route;
  private revision?: Revision;
  constructor(bridge: Bridge, select: (route: Route) => void, commit: () => void) {
    this.commit = commit;
    this.bridge = bridge;
    this.select = select;
  }
  get reviewing() {
    return this.git;
  }
  private toggle(git: boolean) {
    if (git === this.git) return;
    this.git = git;
    this.render();
  }
  private header(status: Status) {
    tabs.hidden = !status.git;
    tabs.replaceChildren(
      ...(["Folder", "Git"] as const).map((label, index) => {
        const tab = action(
          label,
          () => this.toggle(index === 1),
          this.git === (index === 1) ? "chosen" : "",
        );
        tab.setAttribute("aria-pressed", String(tab.className === "chosen"));
        return tab;
      }),
    );
    repository.replaceChildren(el("strong", "cut grow", status.name));
    if (status.git)
      repository.append(
        el(
          "small",
          "cut",
          status.branch === "(detached)" ? status.head.slice(0, 8) : status.branch,
        ),
      );
  }
  reset() {
    this.historyHead = undefined;
    this.expanded = [];
    this.commits = [];
    this.path = undefined;
    this.tree?.cleanUp();
    this.tree = undefined;
    this.generation++;
  }
  update(status: Status, route: Route, revision?: Revision, force = false) {
    const path = route.path;
    const git = status.git && route.kind !== "file";
    const reuse = !force && this.status?.root === status.root && this.git === git && this.tree;
    this.route = route;
    this.revision = revision;
    this.status = status;
    this.path = path;
    this.git = git;
    if (reuse && path && reuse.getItem(path)) {
      reuse.restoreSelection([path], path);
      reuse.scrollToPath(path, { focus: false });
      return;
    }
    this.render();
  }
  refresh(status: Status) {
    this.status = status;
    if (this.git) this.render();
    else this.header(status);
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
    this.header(status);
    document.getElementById("staged")?.remove();
    if (this.git && status.index && !status.truncated && status.files.some((f) => f.staged)) {
      const commit = action("Commit staged", this.commit, "raised");
      commit.id = "staged";
      list.after(commit);
    }
    list.className = this.git ? "git" : "files";
    list.replaceChildren();
    if (!this.git) {
      attempt(() => this.browse(generation))();
      return;
    }
    if (status.truncated) list.append(el("small", "", say("The list is incomplete.")));
    const unstaged = status.files.filter((f) => f.unstaged).map((f) => f.path);
    const staged = status.files.filter((f) => f.staged).map((f) => f.path);
    const changes = this.groups(unstaged, false);
    if (!unstaged.length && !staged.length) changes.push(el("p", "quiet", say("No changes")));
    if (staged.length) changes.push(section("Staged", this.groups(staged, true)));
    list.append(section("Changes", changes));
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
      icons: { set: "none" },
      nameTruncationPriority: "start",
      unsafeCSS: `
        [data-item-type="file"] > [data-item-section="icon"] {display:none}
        [data-item-selected="true"] {box-shadow:inset 3px 0 var(--trees-accent),0 1px 3px #0001}
      `,
      search: false,
      renaming: false,
      dragAndDrop: false,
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
    if (selected[0]) tree.scrollToPath(selected[0], { focus: false });
  }
  private groups(paths: string[], staged: boolean, commit?: string) {
    const folders = new Map<string, HTMLElement[]>();
    for (const path of paths) {
      const dir = path.slice(0, Math.max(path.lastIndexOf("/"), 0));
      const row = button(
        nameOf(path),
        () =>
          this.select(commit ? { kind: "commit", path, commit } : { kind: "diff", path, staged }),
        "path",
      );
      row.title = path;
      if (
        this.path === path &&
        this.route?.kind !== "file" &&
        (this.route?.commit ?? undefined) === commit &&
        !!this.route?.staged === staged
      )
        row.classList.add("current");
      if (!folders.has(dir)) folders.set(dir, []);
      folders.get(dir)!.push(row);
    }
    const result: HTMLElement[] = [];
    for (const [dir, rows] of folders) {
      if (!dir) {
        result.push(...rows);
        continue;
      }
      const parent = el("details", "directory");
      parent.open = true;
      parent.append(el("summary", "cut", dir), ...rows);
      result.push(parent);
    }
    return result;
  }
  private async history(skip: number, generation: number) {
    const head = this.status?.head;
    const page = await this.bridge.call("history", { skip, head: head || undefined });
    if (generation !== this.generation) return;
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
    for (const c of history) {
      const row = button("", () => this.select({ kind: "commit", commit: c.oid }), "revision");
      row.title = c.subject + " · " + c.author + " · " + c.oid;
      row.append(
        el("span", "grow cut", c.subject),
        el(
          "small",
          "",
          new Date(c.time * 1000).toLocaleDateString(document.documentElement.lang, {
            day: "numeric",
            month: "short",
          }),
        ),
      );
      items.push(row);
      if (c.oid === current?.oid) {
        items.push(
          ...this.groups(
            current.files.map((f) => f.path),
            false,
            c.oid,
          ),
        );
        if (current.truncated) items.push(el("small", "", say("The list is incomplete.")));
      }
    }
    if (this.more)
      items.push(
        action(
          "More",
          attempt(() => this.history(this.commits.length, this.generation)),
        ),
      );
    if (!items.length) items.push(el("p", "quiet", say("No commits")));
    const group = section("Commits", items);
    if (list.lastElementChild?.id === "history") list.lastElementChild.remove();
    group.id = "history";
    list.append(group);
  }
}
