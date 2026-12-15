import type { Stroke } from "@notes/contract";
import { make } from "./dom";
import { preview } from "./ink";
import { boundsOf } from "./shapes";

const MAX_PIXELS = 4 * 1024 * 1024;
const MAX_SIDE = 8192;
const PADDING = 24;

export async function inkImage(
  strokes: readonly Stroke[],
  paper: HTMLElement,
): Promise<Blob | null> {
  const bounds = boundsOf(strokes);
  if (!bounds) return null;
  const width = bounds.right - bounds.left + 2 * PADDING;
  const height = bounds.bottom - bounds.top + 2 * PADDING;
  const scale = Math.min(
    3,
    MAX_SIDE / Math.max(width, height),
    Math.sqrt(MAX_PIXELS / (width * height)),
  );
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.floor(width * scale));
  canvas.height = Math.max(1, Math.floor(height * scale));
  const context = canvas.getContext("2d");
  if (!context) return null;
  const background = getComputedStyle(paper).backgroundColor;
  const swatch = make("span", "probe");
  paper.append(swatch);
  try {
    const colors = new Map<string, string>();
    const fill = (alpha: number) => {
      context.save();
      context.resetTransform();
      context.globalAlpha = alpha;
      context.fillStyle = background;
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.restore();
    };
    fill(1);
    context.scale(scale, scale);
    context.translate(PADDING - bounds.left, PADDING - bounds.top);
    context.lineCap = "round";
    context.lineJoin = "round";
    let started = performance.now();
    for (const tool of ["marker", "pen"]) {
      swatch.dataset.tool = tool;
      colors.clear();
      for (const stroke of strokes) {
        if ((stroke.tool ?? "pen") !== tool) continue;
        const name = stroke.color ?? "";
        let color = colors.get(name);
        if (!color) {
          swatch.dataset.color = name;
          color = getComputedStyle(swatch).color;
          colors.set(name, color);
        }
        const path = preview(stroke);
        const shape = new Path2D(path.getAttribute("d")!);
        if (path.hasAttribute("stroke-width")) {
          context.strokeStyle = color;
          context.lineWidth = stroke.width;
          context.stroke(shape);
        } else {
          context.fillStyle = color;
          context.fill(shape);
        }
        if (performance.now() - started > 12) {
          await new Promise((resolve) => requestAnimationFrame(resolve));
          started = performance.now();
        }
      }
      // The highlighters blend as a group, not once per crossing.
      if (tool === "marker" && colors.size) fill(1 - Number(getComputedStyle(swatch).opacity));
    }
    return await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  } finally {
    swatch.remove();
    canvas.width = 0;
  }
}
