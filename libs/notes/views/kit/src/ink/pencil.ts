type XY = readonly [number, number];

const INK = "#282523";
const MOST_BYTES = 160 * 1024;
const MOST_PATHS = 2048;

function opening(height: number): string {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="${height}" viewBox="0 0 1000 ${height}" fill="none" stroke-linecap="round" stroke-linejoin="round">`;
}

// Only the pen's path records cross into a note. Do not mount, fetch or evaluate supplied markup.
export function readSketch(source: string) {
  if (source.length > MOST_BYTES) return;
  const lines = source.trim().split(/\r?\n/);
  if (lines.length < 3 || lines.length > MOST_PATHS + 2 || lines.pop() !== "</svg>") return;
  const first = lines.shift();
  const height = Number(first?.match(/height="(\d+)"/)?.[1]);
  if (!(height >= 80 && height <= 4000) || first !== opening(height)) return;
  const paths = [];
  for (const line of lines) {
    const path =
      /^<path d="(M[MLHVQCSTZmlhvqcstz\d., -]+)" (?:fill="#([\da-f]{6})"|stroke="#([\da-f]{6})" stroke-width="(\d+(?:\.\d)?)")\/>$/i.exec(
        line,
      );
    if (!path?.[1]) return;
    const tenths = path[4] ? Math.round(Number(path[4]) * 10) : 0;
    if (path[4] && (tenths < 1 || tenths > 1000)) return;
    const rgb = Number.parseInt(path[2] ?? path[3] ?? "", 16);
    paths.push({ d: path[1], rgb, tenths });
  }
  return { height, paths };
}

export type Sketch = NonNullable<ReturnType<typeof readSketch>>;

export function pencil(height = 640, seed = 4591) {
  const paths: Sketch["paths"] = [];
  const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
  const wiggle = (amount: number) => (random() * 2 - 1) * amount;
  const round = (n: number) => Math.round(n * 10) / 10;

  function paint(d: string, color: string, width: number) {
    if (!/^#[\da-f]{6}$/i.test(color)) throw new Error(`Expected #rrggbb, got ${color}`);
    const rgb = Number.parseInt(color.slice(1), 16);
    const tenths = Math.round(width * 10);
    const previous = paths.at(-1);
    if (tenths && previous?.rgb === rgb && previous.tenths === tenths && d.startsWith("M")) {
      previous.d += d;
    } else {
      paths.push({ d, rgb, tenths });
    }
  }

  function path(d: string, width = 1.6, color = INK, fill?: string) {
    const clean = d.replace(/-?(?:\d*\.)?\d+(?:e[+-]?\d+)?/gi, (n) => String(round(Number(n))));
    if (fill) paint(clean, fill, 0);
    if (width) paint(clean, color, width);
  }

  function line([x, y]: XY, [u, v]: XY, width = 1.5, color = INK, roughness = 1) {
    const drift = Math.min(1, Math.hypot(u - x, v - y) / 80) * roughness;
    const at = (a: number, b: number, t: number) => round(a + (b - a) * t + wiggle(drift * 1.8));
    const tip = (n: number) => round(n + wiggle(roughness * 0.6));
    const start = `M${tip(x)} ${tip(y)}`;
    const bend = `C${at(x, u, 0.42)} ${at(y, v, 0.42)} ${at(x, u, 0.73)} ${at(y, v, 0.73)}`;
    paint(
      roughness ? `${start}${bend} ${tip(u)} ${tip(v)}` : `${start}L${tip(u)} ${tip(v)}`,
      color,
      width,
    );
  }

  function polygon(points: readonly XY[], fill?: string, width = 1.5, color = INK) {
    if (fill) path(`M${points.map(([x, y]) => `${x} ${y}`).join("L")}Z`, 0, color, fill);
    if (width) points.forEach((a, i) => line(a, points[(i + 1) % points.length]!, width, color));
  }

  function svg(): string {
    const body = paths.map(({ d, rgb, tenths }) => {
      const color = `#${rgb.toString(16).padStart(6, "0")}`;
      const style = tenths ? `stroke="${color}" stroke-width="${tenths / 10}"` : `fill="${color}"`;
      return `<path d="${d}" ${style}/>`;
    });
    const source = [opening(height), ...body, "</svg>"].join("\n");
    if (!readSketch(source)) throw new Error("Invalid or oversized sketch");
    return source;
  }

  return { line, path, polygon, random, svg };
}

/** Whether a file is a drawing that goes on the paper of the notes. */
export function isSketch(name: string): boolean {
  return /\.ink\.svg$/i.test(name);
}
