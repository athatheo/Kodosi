import type { Bridge, Patch, Revision, Route, Source, Status } from "../bridge";
import type { ScrollAnchor } from "../editor/viewport";
import { explain } from "../ui";
import type { Word } from "../words";

export interface Page {
  route: Route;
  file?: Source;
  diff?: Patch;
  revision?: Revision;
  index?: string;
  error?: Word;
}

// Only a refresh of the current route can reuse its file or patch. Paths in
// the same commit share the immutable commit details.
export async function readPage(
  pipe: Bridge,
  status: Status,
  route: Route,
  current: Page,
): Promise<Page> {
  const { kind, staged, commit } = route;
  let { path } = route;
  const previous = current.route === route ? current : undefined;
  let revision: Revision | undefined;
  try {
    if (kind === "commit" && commit) {
      revision =
        current.revision?.oid === commit ? current.revision : await pipe.call("commit", { commit });
      path ??= revision.files[0]?.path;
    }
    if (kind === "diff" && !path)
      path = status.files.find((f) => (staged ? f.staged : f.unstaged))?.path;
    if (!path) return { route, revision };
    const value =
      kind === "file"
        ? await pipe.call("read", {
            path,
            knownVersion: previous?.file?.committing ? undefined : previous?.file?.version,
          })
        : await pipe.call("diff", {
            path,
            staged: !!staged,
            commit,
            knownVersion:
              status.index === previous?.index && !previous?.diff?.committing
                ? previous?.diff?.version
                : undefined,
          });
    if ("unchanged" in value) {
      if (!previous) throw Error("invalid");
      // A hook can temporarily change the working file or its permissions.
      if (value.committing && previous.file)
        return { ...previous, file: { ...previous.file, committing: true } };
      // The same bytes can become writable, or stop being so.
      const file = previous.file;
      if (file && value.editable !== undefined && value.editable !== file.editable)
        return { ...previous, file: { ...file, editable: value.editable } };
      return previous;
    }
    return "text" in value
      ? { route, file: value }
      : { route: { kind, path, commit, staged }, diff: value, index: status.index, revision };
  } catch (error) {
    // A deleted or inaccessible file cannot keep advertising an old buffer
    // as current. Continue watching the path for a later replacement.
    if (error instanceof Error && ["missing", "binary", "tooLarge"].includes(error.message))
      return { route: { kind, path, commit, staged }, revision, error: explain(error) };
    throw error;
  }
}

// The first line at or below `line` that a patch shows on its new side.
export function shownFrom(patch: string, line: number) {
  for (const [, start, count = "1"] of patch.matchAll(
    /^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@/gm,
  )) {
    const first = Number(start);
    if (first + Number(count) > line) return Math.max(first, line);
  }
}

export function sameStatus(a: Status, b: Status) {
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

function key(route: Route) {
  return JSON.stringify([route.kind, route.path, route.commit, !!route.staged]);
}

export class Locations {
  private entries: Route[] = [];
  private cursor = -1;
  private offsets = new Map<string, ScrollAnchor>();

  remember(route: Route, place: ScrollAnchor) {
    if (!route.path) return;
    const id = key(route);
    this.offsets.delete(id);
    this.offsets.set(id, place);
    if (this.offsets.size > 60) this.offsets.delete(this.offsets.keys().next().value!);
  }
  position(route: Route) {
    return this.offsets.get(key(route));
  }
  adjacent(step: number) {
    return this.entries[this.cursor + step];
  }
  visit(route: Route, step?: number) {
    if (step !== undefined) {
      this.cursor += step;
      return;
    }
    const current = this.adjacent(0);
    if (!route.path || (current && key(current) === key(route))) return;
    this.entries.splice(this.cursor + 1);
    this.entries.push(route);
    if (this.entries.length > 60) this.entries.shift();
    this.cursor = this.entries.length - 1;
  }
}
