import type { Commit } from "../bridge";

const colors = ["var(--accent)", "var(--ready)", "var(--ink-soft)"];
const x = (lane: number) => 8 + 10 * lane;
const svg = <K extends keyof SVGElementTagNameMap>(tag: K) =>
  document.createElementNS("http://www.w3.org/2000/svg", tag);

function canvas(width: number) {
  const root = svg("svg");
  root.setAttribute("aria-hidden", "true");
  root.setAttribute("width", String(width));
  root.setAttribute("height", "100%");
  root.style.cssText = "display:block;flex:none;pointer-events:none";
  return root;
}

function line(root: SVGElement, lane: number, d: string) {
  const path = svg("path");
  path.setAttribute("d", d);
  path.setAttribute("fill", "none");
  path.setAttribute("stroke", colors[lane]!);
  path.setAttribute("stroke-opacity", "0.68");
  path.setAttribute("stroke-width", "1.5");
  path.setAttribute("vector-effect", "non-scaling-stroke");
  root.append(path);
}

// Git visits children before parents. Each lane is waiting for one specific
// object. A branch ends when it reaches a parent another lane already expects.
export function commitGraph(commits: readonly Commit[]) {
  const visible = new Set(commits.map((c) => c.oid));
  let width = 16;
  let lanes: string[] = [];
  const rows = commits.map(({ oid, parents }) => {
    const before = lanes;
    const incoming = before.indexOf(oid);
    // Leave room for the subject even with many simultaneous branches. A
    // clipped branch resumes with an unconnected dot, never an invented edge.
    const lane = incoming < 0 ? Math.min(before.length, colors.length - 1) : incoming;
    lanes = before.filter((_, i) => i !== lane);
    const forks = parents.filter((p) => visible.has(p) && !lanes.includes(p));
    lanes.splice(lane, 0, ...forks.slice(0, colors.length));
    lanes.length = Math.min(lanes.length, colors.length);
    // A lane can pass through several rows before reaching a commit.
    width = Math.max(width, x(Math.max(lane, before.length - 1, lanes.length - 1)) + 8);
    return { oid, parents, before, lane, after: lanes };
  });
  const result = new Map<string, { node: SVGSVGElement; rails: () => SVGSVGElement }>();
  for (const { oid, parents, before, lane, after } of rows) {
    // Stretch just the paths as the text size changes. The dot stays round.
    const node = canvas(width);
    const paths = svg("svg");
    paths.setAttribute("viewBox", `0 0 ${width} 32`);
    paths.setAttribute("preserveAspectRatio", "none");
    node.append(paths);
    before.forEach((p, i) => {
      if (i !== lane || p === oid) line(paths, i, `M${x(i)} 0V16`);
    });
    after.forEach((parent, to) => {
      const connect = (from: number) =>
        line(paths, Math.max(from, to), `M${x(from)} 16C${x(from)} 24 ${x(to)} 24 ${x(to)} 32`);
      const pass = before.indexOf(parent);
      if (pass >= 0) connect(pass);
      if (parents.includes(parent)) connect(lane);
    });
    const dot = svg("circle");
    dot.setAttribute("cx", String(x(lane)));
    dot.setAttribute("cy", "50%");
    dot.setAttribute("r", "3");
    dot.setAttribute("stroke-width", "1.5");
    dot.setAttribute("stroke", colors[lane]!);
    dot.setAttribute("fill", parents.length > 1 ? "var(--surface)" : colors[lane]!);
    node.append(dot);
    const rails = () => {
      const root = canvas(width);
      root.setAttribute("viewBox", `0 0 ${width} 32`);
      root.setAttribute("preserveAspectRatio", "none");
      after.forEach((_, i) => line(root, i, `M${x(i)} 0V32`));
      return root;
    };
    result.set(oid, { node, rails });
  }
  return result;
}
