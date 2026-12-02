import "./base.css";
import type { ToView } from "@notes/contract";
import { language, useLanguage } from "@notes/words";
import { Sheet } from "./sheet";

type Theme = Readonly<Record<string, string>>;

export interface Options {
  frame: "desk" | "fill";
  theme?: Theme;
  language?: string;
  scale?: number;
  ready?(): void;
  close?(): void;
  copy?(text: string): void;
  ink?(state: string): void;
  drawn?(stroke: number): void;
}

export interface Hosted {
  deliver(frame: string): void;
  show(): void;
  hide(): void;
  restyle(theme: Theme): void;
  rescale(scale: number): void;
  pen: {
    down(x: number, y: number): void;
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
