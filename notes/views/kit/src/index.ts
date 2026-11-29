import "./base.css";
import type { ToView } from "@notes/contract";
import { language, useLanguage } from "@notes/words";
import { Sheet } from "./sheet";

/**
 * CSS custom properties without the leading "--", plus two optional settings of the app: `scheme` ("light" or
 * "dark") and `motion` ("reduce" when the person asked the app for less motion).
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
}

export interface Hosted {
  /** Delivers a `notes.frame` message from the notebook. */
  deliver(frame: string): void;
  /** Call each time the page becomes visible. */
  show(): void;
  hide(): void;
  restyle(theme: Theme): void;
  rescale(scale: number): void;
}

function restyle(theme: Theme): void {
  const root = document.documentElement;
  for (const [name, value] of Object.entries(theme)) {
    if (name === "scheme" || name === "motion") root.dataset[name] = value;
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
      const host = {
        close: () => options.close?.(),
        copy: async (text: string) =>
          options.copy ? options.copy(text) : navigator.clipboard.writeText(text),
      };
      const sheet = new Sheet(host, (message) => post(JSON.stringify(message)));
      options.ready?.();
      return sheet;
    });
  return {
    deliver: (frame) => void sheet.then((page) => page.take(JSON.parse(frame) as ToView)),
    show: () => void sheet.then((page) => page.show()),
    hide: () => void sheet.then((page) => page.hide()),
    restyle,
    rescale,
  };
}

declare global {
  interface Window {
    notesView: { hosted: typeof hosted };
  }
}

window.notesView = { hosted };
