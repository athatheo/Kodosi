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
import { ArrowDown, ArrowUp, Eraser, RotateCw, StickyNote, Trash2 } from "lucide";
// Use the legacy build because older host webviews (e.g. QtWebEngine 6.14) lack newer APIs
// such as Map.getOrInsertComputed.
import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
import "./pdf.css";
import { say } from "@documents/words";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

// Max backing canvas pixel area; above this, zoom scales the rasterized canvas instead.
const MOST_PIXELS = 4096 * 4096;
// The build copies the files that pdf.js loads by name to pdfjs/ next to the page.
const DATA = new URL("pdfjs/", document.baseURI);
const LOADING = {
  cMapUrl: new URL("cmaps/", DATA).href,
  standardFontDataUrl: new URL("standard_fonts/", DATA).href,
  wasmUrl: new URL("wasm/", DATA).href,
  iccUrl: new URL("iccs/", DATA).href,
  enableHWA: true,
  // The apps serve the views from their own schemes, from which pdf.js lets its worker fetch only
  // when told to; otherwise it fetches through the page and leaves ICC colours unconverted.
  useWorkerFetch: true,
  // pdf.js keeps an image at its full size up to the largest canvas that the browser allows, and
  // a 600 dpi scan layer then takes hundreds of megabytes, which phones run out of. No page here
  // draws more pixels than MOST_PIXELS, so pdf.js decodes larger images at a size that fits.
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
  /** Pre-sanitized web or mailto URL validated by pdf.js. */
  url?: string;
  dest?: string | unknown[] | null;
}

type Tool = "read" | "note" | "redact";

interface Holder {
  element: HTMLElement;
  layer: HTMLElement;
  page: pdfjs.PDFPageProxy | undefined;
  viewport: pdfjs.PageViewport | undefined;
  layered: boolean;
  canvas: HTMLCanvasElement | undefined;
  // The scale of the picture drawn or being drawn, kept after a failure so that it isn't retried.
  drawn: number | undefined;
  near: boolean;
}

interface Rendering {
  holder: Holder;
  scale: number;
  task: pdfjs.RenderTask;
}

const ACTUAL = pdfjs.PixelsPerInch.PDF_TO_CSS_UNITS;
// Page gap in CSS pixels at 100% zoom.
const SPACE = 12;
const REDRAW_MS = 150;
const NOTE_POINTS = 24;
const REDACT_LEAST_POINTS = 3;
const RIGHT_ANGLE = 90;
const NOTE_COLOR = "FFD400";

function sizeOf(page: Page): [number, number] {
  return page.rotation % 180 === 0 ? [page.width, page.height] : [page.height, page.width];
}

/** Positions an overlay using percentage coordinates so it stays aligned across zoom levels. */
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
  // The pages whose decoded images pdf.js keeps; only those on screen keep them, for redrawing.
  private readonly held = new Set<Holder>();
  private rendering: Rendering | undefined;
  private drawing = false;
  private readonly idle: (() => void)[] = [];
  // The text and links of a page don't hold up the picture of the next.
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
  // Opening the file again after a change of its pages keeps this worker, so pdf.js neither loads
  // its script nor fetches its WebAssembly again.
  private readonly worker = new pdfjs.PDFWorker();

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
    // A page with a picture shows it scaled until the zoom rests, so its redraw can wait.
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
        icon: Trash2,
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
    for (const key of this.pageKeys) key.show({ enabled: this.page !== null });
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
    if (this.outbox.loaded(sent)) this.status.kept("");
    this.snapshot = raw as Snapshot;
    for (const change of this.outbox.unanswered()) this.showChange(change);
    this.canEdit = person.canEdit;
    this.showBar();
    this.opened = this.openFile();
    this.opened.catch(console.error);
  }

  private async openFile(): Promise<void> {
    const snapshot = this.snapshot;
    if (!snapshot) return;
    const bytes = await this.client.asset(snapshot.asset);
    this.document = undefined;
    this.rendering?.task.cancel();
    await this.loading?.destroy();
    this.loading = pdfjs.getDocument({ ...LOADING, worker: this.worker, data: bytes.slice() });
    this.document = await this.loading.promise;
    this.buildPages(snapshot);
  }

  private buildPages(snapshot: Snapshot): void {
    this.visible?.disconnect();
    this.rendering?.task.cancel();
    this.holders.clear();
    this.held.clear();
    this.layering.clear();
    this.pagesRoot.replaceChildren();
    this.visible = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const id = (entry.target as HTMLElement).dataset.page;
          const holder = id ? this.holders.get(id) : undefined;
          if (!holder) continue;
          holder.near = entry.isIntersecting;
          if (!holder.near) this.dropPicture(holder);
        }
        this.wake();
      },
      { root: this.pagesRoot, rootMargin: "100% 0px" },
    );
    for (const page of snapshot.pages) {
      const [width, height] = sizeOf(page);
      const element = this.pagesRoot.appendChild(document.createElement("div"));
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
    this.zoom.refit();
    this.page ??= snapshot.pages[0]?.id ?? null;
    this.showPicked();
    this.here = {};
    this.placeInView();
  }

  // pdf.js draws pages that it is given together in turns, so the one on screen would wait for
  // the pages around it; the pages are drawn one at a time, the most visible first.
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
    if (!page) return;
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
    this.bindPointer(id, holder);
    this.drawLayer(id, holder, (await page.getAnnotations()) as Annotation[]);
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
    let start: [number, number] | null = null;
    let box: HTMLElement | null = null;
    const pointOf = (event: PointerEvent): [number, number] => {
      const frame = holder.element.getBoundingClientRect();
      const scale = frame.width / (holder.viewport?.width || frame.width);
      return [(event.clientX - frame.left) / scale, (event.clientY - frame.top) / scale];
    };
    holder.element.addEventListener("pointerdown", (event) => {
      if (this.tool === "note") {
        this.addNote(id, holder, pointOf(event));
        this.pick("read");
      } else if (this.tool === "redact") {
        event.preventDefault();
        start = pointOf(event);
        holder.element.setPointerCapture(event.pointerId);
        box = holder.element.appendChild(document.createElement("div"));
        box.className = "pdf-redaction";
      }
    });
    holder.element.addEventListener("pointermove", (event) => {
      if (!start || !box || !holder.viewport) return;
      cover(box, holder.viewport, boxOf(start, pointOf(event)));
    });
    holder.element.addEventListener("pointerup", (event) => {
      if (!start) return;
      const rect = this.pdfRect(holder, start, pointOf(event));
      start = null;
      box?.remove();
      box = null;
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
    for (const [noteId, note] of Object.entries(this.snapshot?.notes ?? {})) {
      if (note.page === id) this.drawNote(holder, viewport, noteId, note);
    }
    for (const widget of annotations) this.drawField(holder, viewport, widget);
    for (const peer of this.people) {
      if ((peer.place as Place | null)?.page !== id) continue;
      const mark = holder.layer.appendChild(document.createElement("span"));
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
    const chosen = this.people.find((peer) => (peer.place as Place | null)?.note === id);
    if (chosen) mark.style.outline = `2px solid ${colorOf(chosen.person)}`;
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
    const known = this.snapshot?.fields[name] ?? String(widget.fieldValue ?? "");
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

  private redrawLayers(): void {
    const pdf = this.document;
    const pages = this.snapshot?.pages ?? [];
    if (!pdf) return;
    for (const [id, holder] of this.holders) {
      const index = pages.findIndex((page) => page.id === id);
      if (!holder.viewport || index < 0) continue;
      pdf.getPage(index + 1).then(async (page) => {
        this.drawLayer(id, holder, (await page.getAnnotations()) as Annotation[]);
      }, console.error);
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
    this.showChange(change);
    this.outbox.add(change);
    this.client.pull();
    this.redrawLayers();
  }

  private covered(change: Change): boolean {
    const same = (mine: Change): boolean => {
      if (mine.kind === "group") return mine.changes.some(same);
      if (mine.kind === "note") return change.kind === "note" && change.id === mine.id;
      if (mine.kind === "field") return change.kind === "field" && change.name === mine.name;
      return false;
    };
    return this.outbox.unanswered().some(same);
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
        if (change.value === null) delete snapshot.fields[change.name];
        else snapshot.fields[change.name] = change.value;
        break;
      case "worked":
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
    if (own) this.outbox.answered();
    const change = changed.body as Change;
    if (!own && change.kind !== "group" && this.covered(change)) return;
    if (!own || this.reloads(change)) this.showChange(change);
    if (this.reloads(change)) this.openFile().catch(console.error);
    else if (!own) this.redrawLayers();
  }

  peers(peers: readonly Peer[]): void {
    this.people = peers;
    this.status.peers(peers);
    this.redrawLayers();
  }

  saved(_rev: number, waits: boolean): void {
    this.status.saved(waits);
  }

  closed(reason: ClosedReason): void {
    this.canEdit = false;
    this.showBar();
    this.status.closed(reason);
  }

  selection(): string {
    return window.getSelection()?.toString() ?? "";
  }

  async pictures(): Promise<number> {
    await this.opened;
    // The pages learn whether they are near from the first intersection notices, which come
    // with the next frames.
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
