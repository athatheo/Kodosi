import "./base.css";
import type { ToView } from "@notes/contract";
import { language, useLanguage } from "@notes/words";
import type { ShareTarget } from "./share";
import { type Host, Sheet } from "./sheet";

type Theme = Readonly<Record<string, string>>;

export interface Options extends Omit<Host, "copy"> {
  theme?: Theme;
  language?: string;
  scale?: number;
  targets?: readonly ShareTarget[];
  ready?(): void;
  copy?(text: string): void;
}

export interface Hosted {
  deliver(frame: string): void;
  show(): void;
  hide(): void;
  dismiss(): void;
  afterSaves(done: () => void): void;
  reopen(): void;
  restyle(theme: Theme): void;
  rescale(scale: number): void;
  setTargets(targets: readonly ShareTarget[]): void;
  pen: {
    down(x: number, y: number): void;
    up(
      points: readonly number[],
      straight: boolean,
      erasing: boolean,
    ): true | readonly number[] | undefined;
    cancel(): void;
  };
}

function restyle(theme: Theme): void {
  const root = document.documentElement;
  for (const [name, value] of Object.entries(theme)) {
    if (name === "scheme" || name === "motion" || name === "paper" || name === "typeface")
      root.dataset[name] = value;
    else root.style.setProperty(`--${name}`, value);
  }
}

function rescale(scale: number): void {
  document.documentElement.style.setProperty("--scale", String(scale));
}

export function hosted(options: Options, post: (frame: string) => void): Hosted {
  for (const [index, face] of ["Regular", "Medium", "SemiBold", "Bold", "Heavy"].entries()) {
    document.fonts.add(
      new FontFace("App UI", `url(fonts/${face}.otf)`, {
        weight: String(400 + 100 * index),
        display: "swap",
      }),
    );
  }
  restyle(options.theme ?? {});
  rescale(options.scale ?? 1);
  useLanguage(options.language);
  document.documentElement.lang = language();
  const { copy, ready, targets, ...hooks } = options;
  const host: Host = {
    ...hooks,
    copy: async (text: string) => (copy ? copy(text) : navigator.clipboard.writeText(text)),
  };
  const sheet = new Sheet(host, (message) => post(JSON.stringify(message)));
  if (targets) sheet.setTargets(targets);
  ready?.();
  return {
    deliver: (frame) => sheet.take(JSON.parse(frame) as ToView),
    show: () => sheet.show(),
    hide: () => sheet.hide(),
    dismiss: () => sheet.dismiss(),
    afterSaves: (done) => sheet.afterSaves(done),
    reopen: () => sheet.reopen(),
    restyle: (theme) => {
      restyle(theme);
      sheet.onResize();
    },
    rescale: (scale) => {
      rescale(scale);
      sheet.onResize();
    },
    setTargets: (targets) => sheet.setTargets(targets),
    pen: {
      down: (x, y) => sheet.pen?.down(x, y),
      up: (points, straight, erasing) => sheet.pen?.up(points, straight, erasing),
      cancel: () => sheet.cancelPen(),
    },
  };
}

declare global {
  interface Window {
    notesView: { hosted: typeof hosted };
  }
}

window.notesView = { hosted };
