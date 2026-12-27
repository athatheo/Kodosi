import type { Body, LeafSummary } from "@notes/contract";
import { shown } from "../page/inline";
import { isNonEditableBlock, parse } from "../page/lines";

/** The first two lines that have words, as they look, and the open tasks. */
function read(text: string): Pick<LeafSummary, "title" | "preview" | "openTasks"> {
  const said: string[] = [];
  let openTasks = 0;
  for (const line of parse(text)) {
    if (line.kind === "open") openTasks += 1;
    if (said.length === 2 || isNonEditableBlock(line)) continue;
    const raw = line.kind === "table" ? line.text.replace(/[|-]+/g, " ") : line.text;
    const words = shown(raw).replace(/\s+/g, " ").trim();
    if (words && words !== said[0]) said.push(words);
  }
  const [title = "", preview = ""] = said;
  return { title: title.slice(0, 120), preview: preview.slice(0, 160), openTasks };
}

const known = new WeakMap<Body, LeafSummary>();

/** What a list says of a page. One that has nothing on it gets none. */
export function summaryOf(body: Body): LeafSummary | undefined {
  const { text, ink, files } = body;
  const [hasInk, hasFiles] = [ink, files].map((all) => Object.keys(all).length > 0);
  if (!text.trim() && !hasInk && !hasFiles) return undefined;
  const summary = known.get(body) ?? { ...read(text), hasInk: !!hasInk, hasFiles: !!hasFiles };
  known.set(body, summary);
  return summary;
}

/** Strip formatting marks from the notebook's summary of a page outside this view. */
export function unmarked(summary: LeafSummary): LeafSummary {
  const { title, preview } = read(`${summary.title}\n${summary.preview}`);
  return { ...summary, title, preview };
}
