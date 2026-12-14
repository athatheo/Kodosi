import "./base.css";
import type { ToView } from "@notes/contract";
import { language, useLanguage } from "@notes/words";
import type { PickedFile } from "./attachments";
import type { SharePayload, ShareTarget } from "./share";
import { type Host, type ImportedMarkdown, Sheet } from "./sheet";

type Theme = Readonly<Record<string, string>>;

export interface Options {
  theme?: Theme;
  language?: string;
  scale?: number;
  targets?: readonly ShareTarget[];
  ready?(): void;
  close?(): void;
  copy?(text: string): void;
  ink?(state: string): void;
  drawn?(stroke: number): void;
  penSettings?: Host["penSettings"];
  send?(targetId: string, payload: SharePayload): Promise<boolean> | boolean | void;
  share?(payload: SharePayload): void;
  pickFile?(): Promise<readonly PickedFile[] | undefined>;
  readClipboardImage?(): Promise<PickedFile | null | undefined>;
  importMarkdown?(): Promise<readonly ImportedMarkdown[] | undefined>;
  saveFile?(file: { name: string; mime: string; data: string }): void;
  showFile?(path: string): Promise<boolean> | boolean | void;
  openUrl?(url: string): void;
  canAttach?: boolean;
  canImport?: boolean;
  canExport?: boolean;
}

export interface Hosted {
  deliver(frame: string): void;
  show(): void;
  hide(): void;
  afterSaves(done: () => void): void;
  /** Messages from the notebook may have been lost, so the visible page asks for what it waits for again. */
  reopen(): void;
  restyle(theme: Theme): void;
  rescale(scale: number): void;
  setTargets(targets: readonly ShareTarget[]): void;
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
  restyle(options.theme ?? {});
  rescale(options.scale ?? 1);
  useLanguage(options.language);
  document.documentElement.lang = language();
  const { ink, drawn } = options;
  const host = {
    close: options.close,
    copy: async (text: string) =>
      options.copy ? options.copy(text) : navigator.clipboard.writeText(text),
    ink: ink && drawn ? { ink, drawn } : undefined,
    penSettings: options.penSettings,
    send: options.send,
    share: options.share,
    pickFile: options.pickFile,
    readClipboardImage: options.readClipboardImage,
    importMarkdown: options.importMarkdown,
    saveFile: options.saveFile,
    showFile: options.showFile,
    openUrl: options.openUrl,
    canAttach: options.canAttach ?? true,
    canImport: options.canImport ?? true,
    canExport: options.canExport ?? true,
  };
  const sheet = new Sheet(host, (message) => post(JSON.stringify(message)));
  if (options.targets) sheet.setTargets(options.targets);
  options.ready?.();
  return {
    deliver: (frame) => sheet.take(JSON.parse(frame) as ToView),
    show: () => sheet.show(),
    hide: () => sheet.hide(),
    afterSaves: (done) => sheet.afterSaves(done),
    reopen: () => sheet.reopen(),
    restyle: (theme) => {
      restyle(theme);
      sheet.pen?.update();
    },
    rescale: (scale) => {
      rescale(scale);
      sheet.onResize();
    },
    setTargets: (targets) => sheet.setTargets(targets),
    pen: {
      down: (x, y) => sheet.pen?.down(x, y),
      up: (stroke, points, straight) => sheet.pen?.up(stroke, points, straight),
      cancel: () => sheet.pen?.cancel(),
    },
  };
}

declare global {
  interface Window {
    notesView: { hosted: typeof hosted };
  }
}

window.notesView = { hosted };
