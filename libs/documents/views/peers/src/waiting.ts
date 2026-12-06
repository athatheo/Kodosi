import type { Sent } from "@documents/client";
import type { Node as ProseNode } from "@tiptap/pm/model";
import type { EditorState } from "@tiptap/pm/state";
import { ReplaceStep, Step, Transform } from "@tiptap/pm/transform";
import { sendableSteps } from "prosemirror-collab";

interface Carried {
  steps: Step[];
  lost: string | undefined;
}

type Range = [number, number];

function alike(a: ProseNode, b: ProseNode): boolean {
  if (a === b) return true;
  if (a.text !== b.text || a.childCount !== b.childCount) return false;
  const attrs = a.attrs.id === b.attrs.id ? b.attrs : { ...b.attrs, id: a.attrs.id };
  if (!a.hasMarkup(b.type, attrs, b.marks)) return false;
  for (let index = 0; index < a.childCount; index++) {
    if (!alike(a.child(index), b.child(index))) return false;
  }
  return true;
}

function changed(doc: ProseNode, other: ProseNode): Range | null {
  const most = Math.min(doc.childCount, other.childCount);
  let first = 0;
  while (first < most && doc.child(first).eq(other.child(first))) first++;
  let last = 0;
  while (
    last < most - first &&
    doc.child(doc.childCount - 1 - last).eq(other.child(other.childCount - 1 - last))
  ) {
    last++;
  }
  const end = doc.childCount - last;
  if (first < end) return [first, end];
  if (doc.childCount === other.childCount) return null;
  return [Math.max(0, first - 1), Math.min(doc.childCount, end + 1)];
}

function around(a: Range | null, b: Range | null): Range | null {
  if (!a || !b) return a ?? b;
  return [Math.min(a[0], b[0]), Math.max(a[1], b[1])];
}

function placeOf(doc: ProseNode, [from, to]: Range, snapshot: ProseNode): number | null {
  let place: number | null = null;
  for (let at = 0; at + to - from <= snapshot.childCount; at++) {
    let same = true;
    for (let index = from; same && index < to; index++) {
      same = alike(doc.child(index), snapshot.child(at + index - from));
    }
    if (same && place !== null) return null;
    if (same) place = at;
  }
  return place;
}

function onlyPlaceOf(doc: ProseNode, block: ProseNode): number | null {
  let place: number | null = null;
  let count = 0;
  doc.forEach((child, _offset, index) => {
    if (alike(child, block)) {
      count++;
      place = index;
    }
  });
  return count === 1 ? place : null;
}

function anchorOf(base: ProseNode, index: number, snapshot: ProseNode): number | null {
  const block = base.child(index);
  return onlyPlaceOf(base, block) === index ? onlyPlaceOf(snapshot, block) : null;
}

function anchored(base: ProseNode, [first, end]: Range, snapshot: ProseNode, at: number): boolean {
  for (let index = first - 1; index >= 0; index--) {
    const there = anchorOf(base, index, snapshot);
    if (there !== null) {
      if (there >= at) return false;
      break;
    }
  }
  for (let index = end; index < base.childCount; index++) {
    const there = anchorOf(base, index, snapshot);
    if (there !== null) return there >= at + end - first;
  }
  return true;
}

function startOf(doc: ProseNode, block: number): number {
  let pos = 0;
  for (let index = 0; index < block; index++) pos += doc.child(index).nodeSize;
  return pos;
}

function rebase(typed: Transform, from: number, over: Transform): Step[] {
  const mapping = typed.mapping.slice(from).invert();
  mapping.appendMapping(over.mapping);
  const moved = new Transform(over.doc);
  for (let index = from; index < typed.steps.length; index++) {
    const mirror = typed.steps.length - 1 - index;
    const mapped = (typed.steps[index] as Step).map(mapping.slice(mirror + 1));
    if (mapped && !moved.maybeStep(mapped).failed) {
      mapping.appendMap(mapped.getMap(), mirror);
    }
  }
  return moved.steps;
}

function onto(typed: Transform, from: number, [first, end]: Range, snapshot: ProseNode) {
  const base = typed.docs[from] ?? typed.doc;
  const at = placeOf(base, [first, end], snapshot);
  if (at === null || !anchored(base, [first, end], snapshot, at)) return null;
  const blocks = end - first;
  const over = new Transform(base);
  const after = snapshot.slice(startOf(snapshot, at + blocks));
  const before = snapshot.slice(0, startOf(snapshot, at));
  if (
    over.maybeStep(new ReplaceStep(startOf(base, end), base.content.size, after)).failed ||
    over.maybeStep(new ReplaceStep(0, startOf(base, first), before)).failed
  ) {
    return null;
  }
  const steps = rebase(typed, from, over);
  const moved = new Transform(snapshot);
  if (steps.some((step) => moved.maybeStep(step).failed)) return null;
  const person = typed.doc;
  const last = person.childCount - (base.childCount - end);
  const expected: ProseNode[] = [];
  for (let index = 0; index < at; index++) expected.push(snapshot.child(index));
  const reopenedIds = new Map<unknown, unknown>();
  for (let offset = 0; offset < blocks; offset++) {
    const old = base.child(first + offset).attrs.id;
    const fresh = snapshot.child(at + offset).attrs.id;
    if (old !== fresh) reopenedIds.set(old, fresh);
  }
  for (let index = first; index < last; index++) {
    const block = person.child(index);
    const id = block.attrs.id;
    expected.push(
      reopenedIds.has(id)
        ? block.type.create({ ...block.attrs, id: reopenedIds.get(id) }, block.content, block.marks)
        : block,
    );
  }
  for (let index = at + blocks; index < snapshot.childCount; index++) {
    expected.push(snapshot.child(index));
  }
  const result = moved.doc;
  const same =
    result.childCount === expected.length &&
    expected.every((block, index) => result.child(index).eq(block));
  return same ? steps : null;
}

function way(typed: Transform, from: number, proving: boolean, snapshot: ProseNode) {
  const base = typed.docs[from] ?? typed.doc;
  if (alike(base, snapshot)) return onto(typed, from, [0, base.childCount], snapshot);
  const batch = proving ? changed(base, typed.docs[0] ?? typed.doc) : null;
  const range = around(changed(base, typed.doc), batch);
  return range ? onto(typed, from, range, snapshot) : [];
}

function textOf(typed: Transform, steps: readonly number[]): string {
  const ranges: Range[] = [];
  for (const index of steps) {
    const later = typed.mapping.slice(index + 1);
    typed.mapping.maps[index]?.forEach((_fromA, _toA, fromB, toB) => {
      const from = later.map(fromB, 1);
      const to = later.map(toB, -1);
      if (to > from) ranges.push([from, to]);
    });
  }
  ranges.sort(([a], [b]) => a - b);
  const joined: Range[] = [];
  for (const [from, to] of ranges) {
    const last = joined.at(-1);
    if (last && from <= last[1]) last[1] = Math.max(last[1], to);
    else joined.push([from, to]);
  }
  return joined
    .map(([from, to]) => typed.doc.textBetween(from, to, "\n"))
    .filter((text) => text.trim().length > 0)
    .join("\n");
}

function carry(
  confirmed: ProseNode,
  waiting: readonly Step[],
  count: number,
  sent: Sent,
  snapshot: ProseNode | null,
): Carried {
  const typed = new Transform(confirmed);
  for (const step of waiting) {
    if (typed.maybeStep(step).failed) break;
  }
  const batch = Math.min(count, typed.steps.length);
  const complete = typed.steps.length === waiting.length;
  const fits = (from: number, proving: boolean) =>
    complete && snapshot ? way(typed, from, proving, snapshot) : null;
  let steps: Step[] | null = null;
  if (sent === "none" || sent === "lost") steps = fits(0, false);
  else if (sent === "taken") steps = fits(batch, false);
  else if (sent === "unknown") {
    const all = fits(0, false);
    const rest = batch > 0 ? fits(batch, true) : null;
    const unchanged = alike(confirmed, typed.docs[batch] ?? typed.doc);
    steps = all && rest && !unchanged ? null : (all ?? rest);
  }
  if (steps) return { steps, lost: undefined };
  const shown = sent === "taken" ? batch : 0;
  const before = typed.docs[shown] ?? typed.doc;
  const gone = Array.from({ length: typed.steps.length - shown }, (_, index) => shown + index);
  return { steps: [], lost: alike(before, typed.doc) ? undefined : textOf(typed, gone) };
}

export class Waiting {
  private confirmed: ProseNode | undefined;
  private sent = 0;

  sending(steps: number): void {
    this.sent = steps;
  }

  changed(steps: readonly Step[], own: boolean): void {
    if (own) this.sent = 0;
    for (const step of steps) {
      if (this.confirmed) this.confirmed = step.apply(this.confirmed).doc ?? this.confirmed;
    }
  }

  loaded(snapshot: ProseNode, before: EditorState | undefined, sent: Sent): Carried {
    let waiting = before ? (sendableSteps(before)?.steps ?? []) : [];
    let confirmed = this.confirmed;
    const count = sent === "none" ? 0 : this.sent;
    this.confirmed = snapshot;
    this.sent = 0;
    if (!confirmed || waiting.length === 0) return { steps: [], lost: undefined };
    const schema = snapshot.type.schema;
    if (confirmed.type.schema !== schema) {
      try {
        const base = schema.nodeFromJSON(confirmed.toJSON());
        waiting = waiting.map((step) => Step.fromJSON(schema, step.toJSON()));
        confirmed = base;
      } catch {
        return carry(confirmed, waiting, count, sent, null);
      }
    }
    return carry(confirmed, waiting, count, sent, snapshot);
  }
}
