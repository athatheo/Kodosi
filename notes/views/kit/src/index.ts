import "./base.css";
import type { ToView } from "@notes/contract";
import { language, useLanguage } from "@notes/words";
import { Sheet } from "./sheet";

/**
 * CSS custom properties without the leading "--", plus three optional settings of the app: `scheme` ("light" or
 * "dark"), `motion` ("reduce" when the person asked the app for less motion), and `paper` ("on" on an e-paper
 * screen).
 */
type Theme = Readonly<Record<string, string>>;

export interface Options {
  /** `desk`: the view is transparent and the page draws its own sheet over the app. `fill`: the page fills the view. */
  frame: "desk" | "fill";
  theme?: Theme;
  language?: string;
  /** The person's text size as a factor, where 1 is the app's default. */
  scale?: number;
  ready?(): void;
  /** Asks the host to dismiss the page. */
  close?(): void;
  /** Writes text to the system clipboard. Without it, the page uses the browser's clipboard API. */
  copy?(text: string): void;
  /**
   * A host that draws the pencil's strokes itself gets, as JSON, where it takes the pencil and what the pencil
   * draws with, each time that changes, and draws there through `Hosted.pen`.
   */
  ink?(state: string): void;
  /** The page shows the host's stroke `stroke` now, so the host stops drawing it. */
  drawn?(stroke: number): void;
}

export interface Hosted {
  /** Delivers a `notes.frame` message from the notebook. */
  deliver(frame: string): void;
  /** Call each time the page becomes visible. */
  show(): void;
  hide(): void;
  restyle(theme: Theme): void;
  rescale(scale: number): void;
  /** Strokes that the host draws, in CSS pixels of the viewport. */
  pen: {
    down(x: number, y: number): void;
    /** `points` holds `x`, `y` and the pressure from 0 to 1 of each point, one after another. */
    up(stroke: number, points: readonly number[], straight: boolean): void;
    cancel(): void;
  };
}

function restyle(theme: Theme): void {
  const root = document.documentElement;
  for (const [name, value] of Object.entries(theme)) {
    if (name === "scheme" || name === "motion" || name === "paper") root.dataset[name] = value;
    else root.style.setProperty(`--${name}`, value);
  }
}

function rescale(scale: number): void {
  document.documentElement.style.setProperty("--scale", String(scale));
}

export function hosted(options: Options, post: (frame: string) => void): Hosted {
  document.documentElement.dataset.frame = options.frame;
  restyle(options.theme ?? {});
  rescale(options.scale ?? 1);
  const sheet = useLanguage(options.language)
    .catch(console.error)
    .then(() => {
      document.documentElement.lang = language();
      const { ink, drawn } = options;
      const host = {
        close: () => options.close?.(),
        copy: async (text: string) =>
          options.copy ? options.copy(text) : navigator.clipboard.writeText(text),
        ink: ink && drawn ? { ink, drawn } : undefined,
      };
      const sheet = new Sheet(host, (message) => post(JSON.stringify(message)));
      options.ready?.();
      return sheet;
    });
  return {
    deliver: (frame) => void sheet.then((page) => page.take(JSON.parse(frame) as ToView)),
    show: () => void sheet.then((page) => page.show()),
    hide: () => void sheet.then((page) => page.hide()),
    restyle: (theme) => {
      restyle(theme);
      void sheet.then((page) => page.pen?.update());
    },
    rescale,
    pen: {
      down: (x, y) => void sheet.then((page) => page.pen?.down(x, y)),
      up: (stroke, points, straight) =>
        void sheet.then((page) => page.pen?.up(stroke, points, straight)),
      cancel: () => void sheet.then((page) => page.pen?.cancel()),
    },
  };
}

declare global {
  interface Window {
    notesView: { hosted: typeof hosted };
  }
}

window.notesView = { hosted };
