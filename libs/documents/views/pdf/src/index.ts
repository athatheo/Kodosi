import {
  Bar,
  type Fitting,
  gap,
  type Key,
  keyOf,
  readOnly,
  rule,
  type Toggles,
  wellOf,
  Zoom,
} from "@documents/bar";
import {
  type Area,
  areaOf,
  batchOf,
  type Client,
  colorOf,
  type Editor,
  Outbox,
  type Person,
  type Pictures,
  type Sent,
  Status,
  settled,
} from "@documents/client";
import type { Changed, ClosedReason, Peer } from "@documents/contract";
import { ArrowDown, ArrowUp, Eraser, RotateCw, StickyNote, Trash } from "lucide";
// QtWebEngine 6.14 and other older host webviews lack APIs that the modern build uses.
import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import "./pdf.css";
import { say } from "@documents/words";

const MOST_PIXELS = 4096 * 4096;
const DATA = new URL("pdfjs/", document.baseURI);
const LOADING = {
  cMapUrl: new URL("cmaps/", DATA).href,
  standardFontDataUrl: new URL("standard_fonts/", DATA).href,
  wasmUrl: new URL("wasm/", DATA).href,
  iccUrl: new URL("iccs/", DATA).href,
  enableHWA: true,
  // pdf.js fetches through the page for custom URL schemes, which leaves ICC colours unconverted.
  useWorkerFetch: true,
  canvasMaxAreaInBytes: MOST_PIXELS * 4,
};

interface Page {
  id: string;
  width: number;
  height: number;
  rotation: number;
}

type Rect = [number, number, number, number];

interface Note {
  page: string;
  kind: string;
  rect: Rect;
  text: string;
  color?: string;
  author: string;
}

interface Snapshot {
  asset: string;
  pages: Page[];
  notes: Record<string, Note>;
  fields: Record<string, string>;
}

interface Place {
  page?: string;
  note?: string;
}

type PageWork =
  | { kind: "order"; pages: string[] }
  | { kind: "rotate"; page: string; degrees: number }
  | { kind: "remove"; page: string }
  | { kind: "redact"; page: string; rects: Rect[] };

type Change =
  | { kind: "note"; id: string; note: Note | null }
  | { kind: "field"; name: string; value: string | null }
  | { kind: "work"; work: PageWork }
  | { kind: "worked"; work: PageWork; asset: string; pages: Page[] }
  | { kind: "base"; asset: string }
  | { kind: "group"; changes: Change[] };

interface Annotation {
  subtype: string;
  fieldName?: string;
  fieldType?: string;
  fieldValue?: unknown;
  rect: Rect;
  checkBox?: boolean;
  radioButton?: boolean;
  exportValue?: string;
  options?: { exportValue: string; displayValue: string }[];
  url?: string;
  dest?: string | unknown[] | null;
}

type Tool = "read" | "note" | "redact";

interface Holder {
  element: HTMLElement;
  layer: HTMLElement;
  page: pdfjs.PDFPageProxy | undefined;
  viewport: pdfjs.PageViewport | undefined;
  annotations?: Annotation[];
  layered: boolean;
  canvas: HTMLCanvasElement | undefined;
  drawn: number | undefined;
  near: boolean;
}

interface Rendering {
  holder: Holder;
  scale: number;
  task: pdfjs.RenderTask;
}

const ACTUAL = pdfjs.PixelsPerInch.PDF_TO_CSS_UNITS;
const SPACE = 12;
const REDRAW_MS = 150;
const NOTE_POINTS = 24;
const REDACT_LEAST_POINTS = 3;
const RIGHT_ANGLE = 90;
const NOTE_COLOR = "FFD400";

function sizeOf(page: Page): [number, number] {
  return page.rotation % 180 === 0 ? [page.width, page.height] : [page.height, page.width];
}

function cover(element: HTMLElement, viewport: pdfjs.PageViewport, box: Rect): void {
  const [left, top, right, bottom] = box;
  element.style.left = `${(left / viewport.width) * 100}%`;
  element.style.top = `${(top / viewport.height) * 100}%`;
  element.style.width = `${((right - left) / viewport.width) * 100}%`;
  element.style.height = `${((bottom - top) / viewport.height) * 100}%`;
}

function boxOf(from: [number, number], to: [number, number]): Rect {
  return [
    Math.min(from[0], to[0]),
    Math.min(from[1], to[1]),
    Math.max(from[0], to[0]),
    Math.max(from[1], to[1]),
  ];
}

class PdfEditor implements Editor, Pictures {
  private readonly client: Client;
  private readonly pagesRoot: HTMLElement;
  private readonly bar: Bar;
  private readonly status: Status;
  private readonly zoom: Zoom;
  private readonly outbox = new Outbox<Change>();
  private readonly holders = new Map<string, Holder>();
  private readonly held = new Set<Holder>();
  private rendering: Rendering | undefined;
  private drawing = false;
  private readonly idle: (() => void)[] = [];
  private readonly layering = new Set<Promise<void>>();
  private scale = 1;
  private resting = 0;
  private tools: Toggles | undefined;
  private pageKeys: Key[] = [];
  private snapshot: Snapshot | undefined;
  private loading: pdfjs.PDFDocumentLoadingTask | undefined;
  private document: pdfjs.PDFDocumentProxy | undefined;
  private visible: IntersectionObserver | undefined;
  private people: readonly Peer[] = [];
  private canEdit = true;
  private tool: Tool = "read";
  private page: string | null = null;
  private here: Place = {};
  private opened: Promise<void> = Promise.resolve();
  private opening = 0;
  private requested: string | undefined;
  private readonly worker = pdfjs.PDFWorker.create({
    port: new Worker(new URL("./worker.ts", import.meta.url), { type: "module" }),
  });

  constructor(root: HTMLElement, client: Client) {
    this.client = client;
    this.status = new Status(root);
    this.bar = new Bar(root, say("Pages"));
    root.append(this.bar.element);
    this.pagesRoot = root.appendChild(document.createElement("div"));
    this.pagesRoot.className = "document-page pdf-pages";
    this.pagesRoot.style.setProperty("--space", `${SPACE}px`);
    this.pagesRoot.addEventListener(
      "scroll",
      () => {
        this.placeInView();
        this.releaseHidden();
      },
      { passive: true },
    );
    this.zoom = new Zoom({
      area: this.pagesRoot,
      inset: 0,
      fits: () => this.fits(),
      scale: (scale) => this.zoomTo(scale),
    });
  }

  private fits(): Record<Fitting, number> {
    let width = 0;
    let height = 0;
    for (const page of this.snapshot?.pages ?? []) {
      const [across, down] = sizeOf(page);
      width = Math.max(width, across);
      height = Math.max(height, down);
    }
    const across = (this.pagesRoot.clientWidth - 1) / (width * ACTUAL + 2 * SPACE);
    const down = (this.pagesRoot.clientHeight - 1) / (height * ACTUAL + 2 * SPACE);
    return { width: across, page: Math.min(across, down) };
  }

  private zoomTo(scale: number): void {
    this.scale = scale;
    this.pagesRoot.style.setProperty("--zoom", String(scale));
    const rendering = this.rendering;
    if (rendering && rendering.scale !== scale && rendering.holder.canvas) rendering.task.cancel();
    clearTimeout(this.resting);
    this.resting = window.setTimeout(() => {
      this.resting = 0;
      this.wake();
    }, REDRAW_MS);
  }

  private placeAt(page: string, note?: string): void {
    if (this.here.page === page && this.here.note === note) return;
    this.here = note ? { page, note } : { page };
    this.client.place(this.here);
  }

  private placeInView(): void {
    const view = this.pagesRoot.getBoundingClientRect();
    const middle = view.top + view.height / 2;
    let nearest: string | undefined;
    let distance = Number.POSITIVE_INFINITY;
    for (const [id, holder] of this.holders) {
      const box = holder.element.getBoundingClientRect();
      const away = Math.max(0, box.top - middle, middle - box.bottom);
      if (away < distance) {
        distance = away;
        nearest = id;
      }
    }
    if (nearest && nearest !== this.here.page) this.placeAt(nearest);
  }

  private showBar(): void {
    if (!this.canEdit) {
      this.tools = undefined;
      this.pageKeys = [];
      this.bar.show(readOnly(), gap(), this.zoom.element, this.status.element);
      this.pick("read");
      return;
    }
    const toggle = (tool: Tool) => () => this.pick(this.tool === tool ? "read" : tool);
    this.tools = wellOf(say("Tools"), [
      { label: say("Note"), icon: StickyNote, press: toggle("note") },
      { label: say("Redact"), icon: Eraser, press: toggle("redact") },
    ]);
    this.pageKeys = [
      keyOf({
        label: say("Rotate"),
        icon: RotateCw,
        press: () => this.work({ kind: "rotate", degrees: RIGHT_ANGLE }),
      }),
      keyOf({ label: say("Move up"), icon: ArrowUp, press: () => this.movePage(-1) }),
      keyOf({ label: say("Move down"), icon: ArrowDown, press: () => this.movePage(1) }),
      keyOf({
        label: say("Remove page"),
        icon: Trash,
        press: () => this.work({ kind: "remove" }),
      }),
    ];
    this.bar.show(
      this.tools.element,
      rule(),
      ...this.pageKeys.map((key) => key.element),
      gap(),
      this.zoom.element,
      this.status.element,
    );
    this.pick(this.tool);
    this.showPicked();
  }

  private pick(tool: Tool): void {
    this.tool = tool;
    this.tools?.show([{ active: tool === "note" }, { active: tool === "redact" }]);
    this.pagesRoot.dataset.tool = tool;
  }

  private showPicked(): void {
    const pages = this.snapshot?.pages ?? [];
    const index = pages.findIndex((page) => page.id === this.page);
    const enabled = [
      index >= 0,
      index > 0,
      index >= 0 && index + 1 < pages.length,
      index >= 0 && pages.length > 1,
    ];
    for (const [i, key] of this.pageKeys.entries()) key.show({ enabled: enabled[i] ?? false });
  }

  private work(work: { kind: "rotate"; degrees: number } | { kind: "remove" }): void {
    if (this.page) this.change({ kind: "work", work: { ...work, page: this.page } });
  }

  private movePage(step: number): void {
    const pages = this.snapshot?.pages.map((page) => page.id) ?? [];
    const from = this.page ? pages.indexOf(this.page) : -1;
    const to = from + step;
    if (from < 0 || to < 0 || to >= pages.length) return;
    const [moved] = pages.splice(from, 1);
    if (moved) pages.splice(to, 0, moved);
    this.change({ kind: "work", work: { kind: "order", pages } });
  }

  load(raw: unknown, person: Person, sent: Sent): void {
    const dropped = this.outbox.loaded(sent);
    const snapshot = raw as Snapshot;
    // After a reconnect we may have missed a redaction and its change list.
    if (this.snapshot && this.snapshot.asset !== snapshot.asset) this.discardPending();
    if (dropped) this.status.kept("");
    this.snapshot = snapshot;
    this.canEdit = person.canEdit;
    this.showBar();
    this.reload();
  }

  private discardPending(): void {
    if (!this.outbox.unanswered().length) return;
    this.outbox.clear();
    this.status.kept("");
  }

  private reload(): void {
    const snapshot = this.snapshot;
    if (!snapshot) return;
    // Drop old text, fields and pixels immediately, including during a slow redaction reload.
    if (this.requested && this.requested !== snapshot.asset)
      this.client.forgetAsset(this.requested);
    this.requested = snapshot.asset;
    this.document = undefined;
    const previous = this.loading;
    this.loading = undefined;
    this.buildPages(snapshot);
    this.opened = this.openFile(++this.opening, snapshot.asset, previous);
    this.opened.catch(console.error);
  }

  private async openFile(
    opening: number,
    asset: string,
    previous?: pdfjs.PDFDocumentLoadingTask,
  ): Promise<void> {
    try {
      const [bytes] = await Promise.all([this.client.asset(asset), previous?.destroy()]);
      if (opening !== this.opening) return;
      this.loading = pdfjs.getDocument({ ...LOADING, worker: this.worker, data: bytes.slice() });
      const pdf = await this.loading.promise;
      if (opening !== this.opening) return;
      this.document = pdf;
      this.wake();
    } catch (error) {
      if (opening === this.opening) throw error;
    }
  }

  private buildPages(snapshot: Snapshot): void {
    this.visible?.disconnect();
    this.rendering?.task.cancel();
    this.holders.clear();
    this.held.clear();
    this.layering.clear();
    const fragment = document.createDocumentFragment();
    this.visible = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const id = (entry.target as HTMLElement).dataset.page;
          const holder = id ? this.holders.get(id) : undefined;
          if (!holder || holder.element !== entry.target) continue;
          holder.near = entry.isIntersecting;
          if (!holder.near) this.dropPicture(holder);
        }
        this.wake();
      },
      { root: this.pagesRoot, rootMargin: "100% 0px" },
    );
    for (const page of snapshot.pages) {
      const [width, height] = sizeOf(page);
      const element = fragment.appendChild(document.createElement("div"));
      element.className = "pdf-page";
      element.dataset.page = page.id;
      element.style.width = `calc(var(--zoom) * ${width * ACTUAL}px)`;
      element.style.height = `calc(var(--zoom) * ${height * ACTUAL}px)`;
      element.addEventListener("pointerdown", () => {
        this.page = page.id;
        this.showPicked();
        this.placeAt(page.id);
      });
      const layer = element.appendChild(document.createElement("div"));
      layer.className = "pdf-layer";
      this.holders.set(page.id, {
        element,
        layer,
        page: undefined,
        viewport: undefined,
        layered: false,
        canvas: undefined,
        drawn: undefined,
        near: false,
      });
      this.visible.observe(element);
    }
    this.pagesRoot.replaceChildren(fragment);
    this.zoom.refit();
    if (!this.page || !this.holders.has(this.page)) this.page = snapshot.pages[0]?.id ?? null;
    this.showPicked();
    this.here = {};
    this.placeInView();
  }

  private wake(): void {
    if (this.drawing) return;
    this.drawing = true;
    this.drawAll().catch(console.error);
  }

  private async drawAll(): Promise<void> {
    try {
      for (let next = this.nextPage(); next; next = this.nextPage()) await this.drawPage(...next);
    } finally {
      this.drawing = false;
      for (const done of this.idle.splice(0)) done();
    }
  }

  private async drawn(): Promise<void> {
    this.wake();
    if (this.drawing) await new Promise<void>((done) => this.idle.push(done));
    await Promise.all(this.layering);
  }

  private nextPage(): [string, Holder] | undefined {
    if (!this.document) return undefined;
    const view = this.viewArea();
    let next: [string, Holder] | undefined;
    let least = Number.POSITIVE_INFINITY;
    for (const entry of this.holders) {
      const holder = entry[1];
      if (!holder.near || (holder.layered && !this.wantsPicture(holder))) continue;
      const box = holder.element.getBoundingClientRect();
      const shown = Math.min(box.bottom, view.bottom) - Math.max(box.top, view.top);
      const away = shown > 0 ? -shown : Math.max(box.top - view.bottom, view.top - box.bottom);
      if (away < least) {
        least = away;
        next = entry;
      }
    }
    return next;
  }

  private wantsPicture(holder: Holder): boolean {
    return holder.near && holder.drawn !== this.scale && !(this.resting && holder.canvas);
  }

  private viewArea(): { top: number; bottom: number } {
    const area = this.pagesRoot.getBoundingClientRect();
    return { top: Math.max(area.top, 0), bottom: Math.min(area.bottom, window.innerHeight) };
  }

  private inView(holder: Holder): boolean {
    const box = holder.element.getBoundingClientRect();
    const view = this.viewArea();
    return box.bottom > view.top && box.top < view.bottom;
  }

  private async drawPage(id: string, holder: Holder): Promise<void> {
    const scale = this.wantsPicture(holder) ? this.scale : undefined;
    const layers = !holder.layered;
    holder.layered = true;
    if (scale !== undefined) holder.drawn = scale;
    const page = await this.pageOf(id, holder).catch((error: unknown) => {
      console.error(error);
      return undefined;
    });
    if (!page || this.holders.get(id) !== holder) return;
    if (layers) {
      const layered = this.drawLayers(id, holder, page)
        .catch(console.error)
        .finally(() => this.layering.delete(layered));
      this.layering.add(layered);
    }
    if (scale !== undefined) await this.drawPicture(holder, page, scale);
    if (!this.inView(holder)) this.release(holder);
  }

  private async pageOf(id: string, holder: Holder): Promise<pdfjs.PDFPageProxy | undefined> {
    const pdf = this.document;
    const index = this.snapshot?.pages.findIndex((page) => page.id === id) ?? -1;
    if (!pdf || index < 0) return undefined;
    holder.page ??= await pdf.getPage(index + 1);
    return holder.page;
  }

  private async drawLayers(id: string, holder: Holder, page: pdfjs.PDFPageProxy): Promise<void> {
    const viewport = page.getViewport({ scale: ACTUAL });
    holder.viewport = viewport;
    const text = document.createElement("div");
    text.className = "textLayer";
    text.style.setProperty("--total-scale-factor", `calc(var(--zoom) * ${ACTUAL})`);
    holder.element.insertBefore(text, holder.layer);
    await new pdfjs.TextLayer({
      textContentSource: page.streamTextContent(),
      container: text,
      viewport,
    }).render();
    const annotations = (await page.getAnnotations()) as Annotation[];
    if (this.holders.get(id) !== holder) return;
    holder.annotations = annotations;
    this.bindPointer(id, holder);
    this.drawLayer(id, holder, annotations);
  }

  private async drawPicture(
    holder: Holder,
    page: pdfjs.PDFPageProxy,
    scale: number,
  ): Promise<void> {
    const viewport = page.getViewport({ scale: ACTUAL * scale });
    const area = viewport.width * viewport.height;
    const ratio = Math.min(window.devicePixelRatio || 1, Math.sqrt(MOST_PIXELS / area));
    const canvas = document.createElement("canvas");
    canvas.width = Math.floor(viewport.width * ratio);
    canvas.height = Math.floor(viewport.height * ratio);
    const task = page.render({ canvas, viewport, transform: [ratio, 0, 0, ratio, 0, 0] });
    this.rendering = { holder, scale, task };
    this.held.add(holder);
    try {
      await task.promise;
    } catch (error) {
      if (!(error instanceof pdfjs.RenderingCancelledException)) console.error(error);
      else if (holder.drawn === scale) holder.drawn = undefined;
      return;
    } finally {
      this.rendering = undefined;
    }
    holder.canvas?.remove();
    holder.canvas = canvas;
    holder.element.prepend(canvas);
  }

  private dropPicture(holder: Holder): void {
    if (this.rendering?.holder === holder) this.rendering.task.cancel();
    holder.canvas?.remove();
    holder.canvas = undefined;
    holder.drawn = undefined;
    this.release(holder);
  }

  private release(holder: Holder): void {
    if (this.held.delete(holder)) holder.page?.cleanup();
  }

  private releaseHidden(): void {
    for (const holder of this.held) {
      if (!this.inView(holder)) this.release(holder);
    }
  }

  private bindPointer(id: string, holder: Holder): void {
    let drag: { pointer: number; start: [number, number]; box: HTMLElement } | undefined;
    const cancel = (event: PointerEvent) => {
      if (drag?.pointer !== event.pointerId) return;
      drag.box.remove();
      drag = undefined;
    };
    holder.element.addEventListener("pointercancel", cancel);
    holder.element.addEventListener("lostpointercapture", cancel);
    const pointOf = (event: PointerEvent): [number, number] => {
      const frame = holder.element.getBoundingClientRect();
      const scale = frame.width / (holder.viewport?.width || frame.width);
      return [(event.clientX - frame.left) / scale, (event.clientY - frame.top) / scale];
    };
    holder.element.addEventListener("pointerdown", (event) => {
      if (!this.canEdit || !event.isPrimary || event.button !== 0 || drag) return;
      if (this.tool === "note") {
        this.addNote(id, holder, pointOf(event));
        this.pick("read");
      } else if (this.tool === "redact") {
        event.preventDefault();
        holder.element.setPointerCapture(event.pointerId);
        const box = holder.element.appendChild(document.createElement("div"));
        box.className = "pdf-redaction";
        drag = { pointer: event.pointerId, start: pointOf(event), box };
      }
    });
    holder.element.addEventListener("pointermove", (event) => {
      if (drag?.pointer !== event.pointerId || !holder.viewport) return;
      cover(drag.box, holder.viewport, boxOf(drag.start, pointOf(event)));
    });
    holder.element.addEventListener("pointerup", (event) => {
      if (drag?.pointer !== event.pointerId) return;
      const rect = this.pdfRect(holder, drag.start, pointOf(event));
      cancel(event);
      if (this.tool !== "redact" || !this.canEdit) return;
      this.pick("read");
      if (rect) this.change({ kind: "work", work: { kind: "redact", page: id, rects: [rect] } });
    });
  }

  private pdfRect(holder: Holder, from: [number, number], to: [number, number]): Rect | null {
    const viewport = holder.viewport;
    if (!viewport) return null;
    const rect = boxOf(
      viewport.convertToPdfPoint(from[0], from[1]) as [number, number],
      viewport.convertToPdfPoint(to[0], to[1]) as [number, number],
    );
    const large =
      rect[2] - rect[0] > REDACT_LEAST_POINTS && rect[3] - rect[1] > REDACT_LEAST_POINTS;
    return large ? rect : null;
  }

  private drawLayer(id: string, holder: Holder, annotations: Annotation[]): void {
    const viewport = holder.viewport;
    if (!viewport) return;
    holder.layer.replaceChildren();
    for (const link of annotations) {
      if (link.subtype === "Link") this.drawLink(holder, viewport, link);
    }
    for (const widget of annotations) this.drawField(holder, viewport, widget);
    this.drawNotes(id, holder);
  }

  private drawNotes(id: string, holder: Holder): void {
    const viewport = holder.viewport;
    if (!viewport) return;
    for (const mark of holder.layer.querySelectorAll(".pdf-note")) mark.remove();
    // Keep drafts separate. A refused edit must disappear even when the host
    // never saw its id and therefore cannot send a deletion for it.
    const edits = new Map<string, Note | null>();
    for (const change of this.outbox.unanswered()) {
      if (change.kind === "note") edits.set(change.id, change.note);
    }
    for (const [noteId, note] of Object.entries(this.snapshot?.notes ?? {})) {
      if (note.page === id && !edits.has(noteId)) this.drawNote(holder, viewport, noteId, note);
    }
    for (const [noteId, note] of edits) {
      if (note?.page === id) this.drawNote(holder, viewport, noteId, note);
    }
    this.drawPeople(id, holder);
  }

  private drawPeople(id: string, holder: Holder): void {
    holder.layer.querySelector(".pdf-people")?.remove();
    for (const note of holder.layer.querySelectorAll<HTMLElement>(".pdf-note")) {
      const chosen = this.people.find(
        (peer) => (peer.place as Place | null)?.note === note.dataset.note,
      );
      note.style.outline = chosen ? `2px solid ${colorOf(chosen.person)}` : "";
    }
    const here = this.people.filter((peer) => (peer.place as Place | null)?.page === id);
    if (!here.length) return;
    const people = holder.layer.appendChild(document.createElement("div"));
    people.className = "pdf-people";
    for (const peer of here) {
      const mark = people.appendChild(document.createElement("span"));
      mark.className = "pdf-peer";
      mark.textContent = peer.name;
      mark.style.background = colorOf(peer.person);
    }
  }

  private place(element: HTMLElement, viewport: pdfjs.PageViewport, rect: Rect): void {
    cover(
      element,
      viewport,
      boxOf(
        viewport.convertToViewportPoint(rect[0], rect[1]) as [number, number],
        viewport.convertToViewportPoint(rect[2], rect[3]) as [number, number],
      ),
    );
  }

  private drawNote(holder: Holder, viewport: pdfjs.PageViewport, id: string, note: Note): void {
    const mark = holder.layer.appendChild(document.createElement("button"));
    mark.type = "button";
    mark.className = "pdf-note";
    mark.title = note.author ? `${note.author}: ${note.text}` : note.text;
    this.place(mark, viewport, note.rect);
    if (note.color) mark.style.background = `#${note.color}66`;
    mark.dataset.note = id;
    mark.addEventListener("click", (event) => {
      event.stopPropagation();
      this.placeAt(note.page, id);
      if (!this.canEdit) return;
      const text = window.prompt(say("Note"), note.text);
      if (text !== null) this.change({ kind: "note", id, note: text ? { ...note, text } : null });
    });
  }

  private drawLink(holder: Holder, viewport: pdfjs.PageViewport, link: Annotation): void {
    if (!link.url && !link.dest) return;
    const mark = holder.layer.appendChild(document.createElement("a"));
    mark.className = "pdf-link";
    this.place(mark, viewport, link.rect);
    if (link.url) {
      mark.href = link.url;
      mark.target = "_blank";
      mark.rel = "noopener";
      mark.title = link.url;
      return;
    }
    mark.href = "#";
    mark.addEventListener("click", (event) => {
      event.preventDefault();
      this.goTo(link.dest).catch(console.error);
    });
  }

  private async goTo(dest: Annotation["dest"]): Promise<void> {
    const pdf = this.document;
    const explicit = typeof dest === "string" ? await pdf?.getDestination(dest) : dest;
    const target = explicit?.[0];
    if (!pdf || !explicit || target === undefined || target === null) return;
    const index =
      typeof target === "number"
        ? target
        : await pdf.getPageIndex(target as Parameters<typeof pdf.getPageIndex>[0]);
    const id = this.snapshot?.pages[index]?.id;
    const holder = id ? this.holders.get(id) : undefined;
    if (!holder) return;
    const kind = (explicit[1] as { name?: string } | null | undefined)?.name;
    const top =
      kind === "XYZ" ? explicit[3] : kind === "FitH" || kind === "FitBH" ? explicit[2] : null;
    const page = await pdf.getPage(index + 1);
    const [, down] =
      typeof top === "number"
        ? page.getViewport({ scale: ACTUAL }).convertToViewportPoint(0, top)
        : [0, 0];
    const area = this.pagesRoot.getBoundingClientRect();
    const box = holder.element.getBoundingClientRect();
    this.pagesRoot.scrollTop += box.top - area.top + Math.max(0, down ?? 0) * this.scale;
  }

  private drawField(holder: Holder, viewport: pdfjs.PageViewport, widget: Annotation): void {
    const name = widget.fieldName;
    if (widget.subtype !== "Widget" || !name) return;
    const pending = this.outbox.unanswered().findLast((c) => c.kind === "field" && c.name === name);
    const known =
      pending?.kind === "field"
        ? (pending.value ?? "")
        : (this.snapshot?.fields[name] ?? String(widget.fieldValue ?? ""));
    const set = (value: string) => this.change({ kind: "field", name, value });
    let input: HTMLInputElement | HTMLSelectElement;
    if (widget.fieldType === "Ch") {
      const select = document.createElement("select");
      for (const option of widget.options ?? []) {
        select.add(new Option(option.displayValue, option.exportValue));
      }
      select.value = known;
      select.addEventListener("change", () => set(select.value));
      input = select;
    } else if (widget.fieldType === "Btn") {
      if (!widget.checkBox && !widget.radioButton) return;
      const box = document.createElement("input");
      box.type = widget.radioButton ? "radio" : "checkbox";
      box.checked = known === widget.exportValue;
      box.addEventListener("change", () =>
        set(box.checked ? (widget.exportValue ?? "Yes") : "Off"),
      );
      input = box;
    } else {
      const field = document.createElement("input");
      field.value = known;
      field.addEventListener("change", () => set(field.value));
      input = field;
    }
    input.className = "pdf-field";
    input.disabled = !this.canEdit;
    input.ariaLabel = name;
    this.place(input, viewport, widget.rect);
    holder.layer.appendChild(input);
  }

  private refresh(change: Change): void {
    if (change.kind === "group") {
      for (const item of change.changes) this.refresh(item);
      return;
    }
    for (const [id, holder] of this.holders) {
      if (!holder.annotations || !holder.viewport) continue;
      if (change.kind === "note") {
        this.drawNotes(id, holder);
      } else if (change.kind === "field") {
        for (const input of holder.layer.querySelectorAll(".pdf-field")) {
          if (input.ariaLabel === change.name) input.remove();
        }
        for (const widget of holder.annotations) {
          if (widget.fieldName === change.name) this.drawField(holder, holder.viewport, widget);
        }
      }
    }
  }

  private addNote(page: string, holder: Holder, at: [number, number]): void {
    const viewport = holder.viewport;
    const text = window.prompt(say("Note"));
    if (!text || !viewport) return;
    const [x, y] = viewport.convertToPdfPoint(at[0], at[1]) as [number, number];
    this.change({
      kind: "note",
      id: crypto.randomUUID(),
      note: {
        page,
        kind: "Text",
        rect: [x, y - NOTE_POINTS, x + NOTE_POINTS, y],
        text,
        color: NOTE_COLOR,
        author: "",
      },
    });
  }

  private change(change: Change): void {
    if (!this.canEdit) return;
    this.outbox.add(change);
    this.client.pull();
    if (change.kind === "note") this.refresh(change);
  }

  private removeRedactedDrafts(work: Extract<PageWork, { kind: "redact" }>): void {
    const hits = ([left, bottom, right, top]: Rect) =>
      work.rects.some(([x, y, maxX, maxY]) => left < maxX && bottom < maxY && right > x && top > y);
    const widgets = this.holders.get(work.page)?.annotations;
    let dropped = false;
    this.outbox.move((draft) => {
      if (draft.kind === "note" && draft.note?.page === work.page && hits(draft.note.rect)) {
        dropped = true;
        return null;
      }
      if (
        draft.kind === "field" &&
        widgets?.some((w) => w.fieldName === draft.name && hits(w.rect))
      ) {
        dropped = true;
        return null;
      }
      return draft;
    });
    if (dropped) this.status.kept("");
  }

  private showChange(change: Change): void {
    const snapshot = this.snapshot;
    if (!snapshot) return;
    switch (change.kind) {
      case "note":
        if (change.note) snapshot.notes[change.id] = change.note;
        else delete snapshot.notes[change.id];
        break;
      case "field":
        snapshot.fields[change.name] = change.value ?? "";
        break;
      case "worked":
        if (change.work.kind === "redact") this.removeRedactedDrafts(change.work);
        snapshot.asset = change.asset;
        snapshot.pages = change.pages;
        break;
      case "base":
        snapshot.asset = change.asset;
        break;
      case "group":
        for (const inner of change.changes) this.showChange(inner);
        break;
      case "work":
        break;
    }
  }

  private reloads(change: Change): boolean {
    if (change.kind === "group") return change.changes.some((inner) => this.reloads(inner));
    return change.kind === "worked" || change.kind === "base";
  }

  batch(): unknown | null {
    return batchOf(this.outbox.next());
  }

  apply(changed: Changed, own: boolean): void {
    if (!own) this.status.edited(changed.client);
    if (own) this.outbox.answered();
    const change = changed.body as Change;
    this.showChange(change);
    if (this.reloads(change)) this.reload();
    else if (!own) this.refresh(change);
  }

  peers(peers: readonly Peer[]): void {
    const pages = new Set(
      [...this.people, ...peers].map((peer) => (peer.place as Place | null)?.page),
    );
    this.people = peers;
    this.status.peers(peers);
    for (const id of pages) {
      const holder = id ? this.holders.get(id) : undefined;
      if (id && holder?.annotations) this.drawPeople(id, holder);
    }
  }

  saved(_rev: number, waits: boolean): void {
    this.status.saved(waits);
  }

  closed(reason: ClosedReason): void {
    this.canEdit = false;
    for (const field of this.pagesRoot.querySelectorAll<HTMLInputElement | HTMLSelectElement>(
      ".pdf-field",
    ))
      field.disabled = true;
    for (const box of this.pagesRoot.querySelectorAll(".pdf-redaction")) box.remove();
    this.showBar();
    this.status.closed(reason);
  }

  selection(): string {
    return window.getSelection()?.toString() ?? "";
  }

  async pictures(): Promise<number> {
    await this.opened;
    await settled();
    clearTimeout(this.resting);
    this.resting = 0;
    await this.drawn();
    await settled();
    return this.snapshot?.pages.length ?? 0;
  }

  async picture(index: number): Promise<Area> {
    const id = this.snapshot?.pages[index]?.id;
    const holder = id ? this.holders.get(id) : undefined;
    if (!holder) throw new Error(`There is no page ${index + 1}.`);
    return areaOf(holder.element);
  }
}

export function createEditor(element: HTMLElement, client: Client): PdfEditor {
  return new PdfEditor(element, client);
}
