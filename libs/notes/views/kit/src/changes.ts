import type { Body, Changes, FileMeta, Ink, InkChange, Stroke } from "@notes/contract";
import { sameSketch } from "./ink";

type Splice = NonNullable<Changes["text"]>;
export interface TextStep {
  before: string;
  splice: Splice;
}

export function compose(first: Splice | undefined, next: Splice, text: string): Splice {
  if (!first) return next;
  const at = Math.min(first.at, next.at);
  const end = Math.max(
    first.at + first.remove,
    next.at + next.remove - first.insert.length + first.remove,
  );
  const until = Math.max(
    next.at + next.insert.length,
    first.at + first.insert.length - next.remove + next.insert.length,
  );
  return { at, remove: end - at, insert: text.slice(at, until) };
}

function betweenPair(text: string, at: number): boolean {
  const code = text.charCodeAt(at);
  return code >= 0xdc00 && code <= 0xdfff;
}

export function splice(before: string, after: string): Changes["text"] {
  if (before === after) return undefined;
  const end = Math.min(before.length, after.length);
  let at = 0;
  while (at < end && before.charCodeAt(at) === after.charCodeAt(at)) at++;
  if (betweenPair(before, at)) at--;
  let kept = 0;
  while (
    kept < end - at &&
    before.charCodeAt(before.length - kept - 1) === after.charCodeAt(after.length - kept - 1)
  )
    kept++;
  if (kept && betweenPair(before, before.length - kept)) kept--;
  return { at, remove: before.length - kept - at, insert: after.slice(at, after.length - kept) };
}

function drawing(before: Ink | undefined, after: Ink): InkChange | undefined {
  if (before === after) return undefined;
  const old = before?.strokes ?? [];
  const now = after.strokes;
  const rows: [number, number][] = [];
  const keep = (stroke: Stroke, was: Stroke) => {
    if (stroke.row !== undefined && was.row !== stroke.row) rows.push([stroke.id, stroke.row]);
  };
  let common = 0;
  while (common < old.length && old[common]?.id === now[common]?.id) {
    keep(now[common]!, old[common]!);
    common++;
  }
  const sketchChanged = !sameSketch(before?.sketch, after.sketch);
  if (
    !sketchChanged &&
    !rows.length &&
    common === old.length &&
    common === now.length &&
    before?.height === after.height &&
    before.paper === after.paper
  )
    return undefined;
  const insert: [number, Stroke][] = [];
  const positions = new Map<number, number>();
  for (let i = common; i < old.length; i++) {
    const stroke = old[i];
    if (stroke) positions.set(stroke.id, i);
  }
  let previous = common - 1;
  for (let i = common; i < now.length; i++) {
    const stroke = now[i];
    if (!stroke) continue;
    const index = positions.get(stroke.id);
    if (index !== undefined && index > previous) {
      keep(stroke, old[index]!);
      previous = index;
      positions.delete(stroke.id);
    } else {
      insert.push([i, stroke]);
    }
  }
  return {
    height: after.height,
    ...(rows.length && { rows }),
    ...(sketchChanged && { sketch: after.sketch ?? [] }),
    ...(after.paper && { paper: after.paper }),
    ...(positions.size && { remove: [...positions.keys()] }),
    ...(insert.length && { insert }),
  };
}

function sameFile(a: FileMeta, b: FileMeta): boolean {
  return (
    a === b ||
    (a.name === b.name && a.mime === b.mime && a.size === b.size && a.localPath === b.localPath)
  );
}

export function sameFiles(
  one: Readonly<Record<string, FileMeta>>,
  other: Readonly<Record<string, FileMeta>>,
): boolean {
  if (one === other) return true;
  const keys = Object.keys(one);
  return (
    keys.length === Object.keys(other).length &&
    keys.every((key) => {
      const a = one[key];
      const b = other[key];
      return a && b && sameFile(a, b);
    })
  );
}

function entries<T, D>(
  before: Record<string, T>,
  after: Record<string, T>,
  changed: (old: T | undefined, next: T) => D | undefined,
): Record<string, D | null> | undefined {
  if (before === after) return undefined;
  const entries: [string, D | null][] = [];
  for (const id of Object.keys(before)) if (!Object.hasOwn(after, id)) entries.push([id, null]);
  for (const [id, value] of Object.entries(after)) {
    const difference = changed(Object.hasOwn(before, id) ? before[id] : undefined, value);
    if (difference !== undefined) entries.push([id, difference]);
  }
  return entries.length ? Object.fromEntries(entries) : undefined;
}

export function changes(
  before: Body,
  after: Body,
  text = splice(before.text, after.text),
): Changes {
  const ink = entries(before.ink, after.ink, drawing);
  const files = entries(before.files, after.files, (old, next) =>
    old && sameFile(old, next) ? undefined : next,
  );
  return { ...(text && { text }), ...(ink && { ink }), ...(files && { files }) };
}
