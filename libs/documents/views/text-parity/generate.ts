import { readFileSync } from "node:fs";
import {
  type Attrs,
  Fragment,
  type Mark,
  type Node,
  type NodeType,
  Schema,
  type Slice,
} from "prosemirror-model";
import {
  AddMarkStep,
  canJoin,
  canSplit,
  RemoveMarkStep,
  ReplaceStep,
  Step,
  Transform,
} from "prosemirror-transform";

type Entry = { name: string; attrs?: Record<string, { default?: unknown }> };

const WORDS = ["word", "été", "日本語", "😀 smile", "a", " ", "x😀y", "long text here"];

class Random {
  private state: number;

  constructor(state: number) {
    this.state = state;
  }

  below(limit: number): number {
    this.state = (this.state + 0x6d2b79f5) | 0;
    let value = Math.imul(this.state ^ (this.state >>> 15), 1 | this.state);
    value = (value + Math.imul(value ^ (value >>> 7), 61 | value)) ^ value;
    const next = (value ^ (value >>> 14)) >>> 0;
    return limit > 0 ? next % limit : 0;
  }

  pick<T>(items: readonly T[]): T {
    return items[this.below(items.length)] as T;
  }
}

function schemaOf(spec: { nodes: Entry[]; marks: Entry[] }): Schema {
  const named = (entries: Entry[]) => Object.fromEntries(entries.map((one) => [one.name, one]));
  return new Schema({ nodes: named(spec.nodes), marks: named(spec.marks) });
}

/** One run of edits on a random document of a schema. */
class Case {
  private readonly schema: Schema;
  private readonly random: Random;

  constructor(schema: Schema, seed: number) {
    this.schema = schema;
    this.random = new Random(seed);
  }

  private attrs(spec: Entry["attrs"] = {}): Attrs {
    return Object.fromEntries(
      Object.entries(spec)
        .filter(([, { default: empty }]) => empty === undefined || this.random.below(4) === 0)
        .map(([name]) => [name, this.random.pick(["a", "b", 1, 2])]),
    );
  }

  private mark(): Mark | undefined {
    const type = this.random.pick(Object.values(this.schema.marks));
    return type?.create(this.attrs(type.spec.attrs as Entry["attrs"]));
  }

  private marks(): readonly Mark[] {
    let marks: readonly Mark[] = [];
    for (let count = this.random.below(3); count > 0; count--) {
      marks = this.mark()?.addToSet(marks) ?? marks;
    }
    return marks;
  }

  private text(): Node {
    return this.schema.text(this.random.pick(WORDS), this.marks());
  }

  private node(type: NodeType, depth = 0): Node {
    if (type.isText) return this.text();
    const match = type.contentMatch;
    const kinds = Array.from({ length: match.edgeCount }, (_, index) => match.edge(index).type);
    const shallow = depth < 4 ? kinds : kinds.filter((kind) => kind.name !== "table");
    const count = kinds.length ? this.random.below(4) + (match.validEnd ? 0 : 1) : 0;
    const children = Array.from({ length: count }, () =>
      this.node(this.random.pick(shallow), depth + 1),
    );
    return type.create(
      this.attrs(type.spec.attrs as Entry["attrs"]),
      Fragment.fromArray(children),
      type.isInline ? this.marks() : [],
    );
  }

  private range(doc: Node, longest = doc.content.size + 1): [number, number] {
    const size = doc.content.size;
    const from = whole(doc, this.random.below(size + 1));
    const to = whole(doc, Math.min(size, from + this.random.below(longest)));
    return [from, Math.max(from, to)];
  }

  private slice(from: Node): Slice {
    return from.slice(...this.range(from));
  }

  private edit(transform: Transform, other: Node): void {
    const doc = transform.doc;
    const [from, to] = this.range(doc, 12);
    const mark = this.mark();
    switch (this.random.below(11)) {
      case 0:
        if (doc.resolve(from).parent.inlineContent) transform.insert(from, this.text());
        break;
      case 1:
        transform.delete(from, to);
        break;
      case 2:
        transform.replace(from, to, this.slice(other));
        break;
      case 3:
        if (mark) transform.addMark(from, to, mark);
        break;
      case 4:
        if (mark) transform.removeMark(from, to, mark);
        break;
      case 5:
        if (canSplit(doc, from)) transform.split(from);
        break;
      case 6:
        if (canJoin(doc, from)) transform.join(from);
        break;
      case 7:
      case 8: {
        const node = doc.nodeAt(from);
        const [name] = Object.keys(node?.attrs ?? {});
        if (!node || !name) break;
        const attrs = { ...node.attrs, [name]: "c" };
        if (this.random.below(2) === 0) transform.setNodeAttribute(from, name, "c");
        else transform.setNodeMarkup(from, undefined, attrs);
        break;
      }
      case 9:
        if (mark) this.undoneMark(transform, from, to, mark);
        break;
      default:
        transform.deleteRange(from, to);
    }
  }

  private undoneMark(transform: Transform, from: number, to: number, mark: Mark): void {
    const first = transform.steps.length;
    if (this.random.below(2) === 0) transform.addMark(from, to, mark);
    else transform.removeMark(from, to, mark);
    for (let index = transform.steps.length - 1; index >= first; index--) {
      const step = transform.steps[index] as Step;
      transform.step(step.invert(transform.docs[index] as Node));
    }
  }

  /** A step that no editor makes, but that anyone could send. */
  private raw(doc: Node, other: Node): Step {
    const marks = Array.from({ length: this.random.below(4) }, () => this.markStep(doc));
    const kind = this.random.below(6);
    const mark = this.markStep(doc);
    if (kind === 0 && mark) return mark;
    if (kind === 1 && marks.every((step) => step !== undefined)) {
      return Step.fromJSON(this.schema, {
        stepType: "markSet",
        steps: marks.map((step) => step.toJSON()),
      });
    }
    return new ReplaceStep(...this.range(doc), this.slice(other), this.random.below(5) === 0);
  }

  private markStep(doc: Node): Step | undefined {
    const mark = this.mark();
    const kind = this.random.below(2) === 0 ? AddMarkStep : RemoveMarkStep;
    return mark && new kind(...this.range(doc), mark);
  }

  run() {
    const start = this.node(this.schema.topNodeType);
    const other = this.node(this.schema.topNodeType);
    let doc = start;
    const steps: { step: unknown; after: unknown }[] = [];
    for (let round = 0; round < 40; round++) {
      const transform = new Transform(doc);
      try {
        this.edit(transform, other);
      } catch {
        continue;
      }
      for (const [index, step] of transform.steps.entries()) {
        const after = transform.docs[index + 1] ?? transform.doc;
        steps.push({ step: step.toJSON(), after: after.toJSON() });
      }
      const raw = this.raw(transform.doc, other);
      const after = applied(raw, transform.doc);
      steps.push({ step: raw.toJSON(), after: after?.toJSON() ?? null });
      doc = after ?? transform.doc;
    }
    return { doc: start.toJSON(), steps };
  }
}

function applied(step: Step, doc: Node): Node | null {
  try {
    return step.apply(doc).doc;
  } catch {
    return null;
  }
}

/** ProseMirror counts in UTF-16. Positions must stay on character boundaries. */
function whole(doc: Node, position: number): number {
  const $position = doc.resolve(position);
  const text = $position.parent.maybeChild($position.index())?.text;
  const offset = $position.textOffset;
  const inPair = text && offset > 0 && (text.charCodeAt(offset) & 0xfc00) === 0xdc00;
  return inPair ? position + 1 : position;
}

const [first = 1, count = 1] = process.argv.slice(2).map(Number);
for (const format of ["docx", "pptx", "plain"]) {
  const file = new URL(`../../crates/${format}/schema.json`, import.meta.url);
  const spec = JSON.parse(readFileSync(file, "utf8"));
  console.log(JSON.stringify(spec));
  const schema = schemaOf(spec);
  for (let seed = first; seed < first + count; seed++) {
    console.log(JSON.stringify(new Case(schema, seed).run()));
  }
}
