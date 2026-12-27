import { type Fitting, Zoom } from "@documents/bar";
import {
  type Area,
  areaOf,
  type Client,
  element,
  followLink,
  type Person,
  type Pictures,
  type Sent,
  settled,
  showPicture,
} from "@documents/client";
import { followsLinks, type Opened, SharedText } from "@documents/text";
import { DOMSerializer, Node as ProseNode } from "prosemirror-model";
import { type Command, Plugin } from "prosemirror-state";
import type { EditorView, NodeView } from "prosemirror-view";
import { DocxBar } from "./bar";
import * as commands from "./commands";
import { PAGE_GAP, Pages } from "./pages";
import { fitsPastes, writablePicture } from "./paste";
import { picture, schema } from "./schema";
import { type DocxView, pageSize, styleSheet } from "./styles";
import "./docx.css";

interface Snapshot {
  doc: unknown;
  view: DocxView;
}

const PAGE_INSET = 16;

/** Every block has a name of its own, also one that was split, pasted or typed. */
function blockIds(): Plugin {
  return new Plugin({
    appendTransaction(transactions, _old, { doc, tr }) {
      if (!transactions.some((transaction) => transaction.docChanged)) return null;
      const seen = new Set<string>();
      doc.forEach(({ attrs }, position) => {
        if (attrs.id === null || seen.has(attrs.id)) {
          tr.setNodeAttribute(position, "id", crypto.randomUUID());
        } else {
          seen.add(attrs.id);
        }
      });
      return tr.docChanged ? tr : null;
    },
  });
}

/** Apply the edit and suppress the browser's default key action. */
function key(edit: commands.Edit | null): Command {
  return (state, dispatch) => {
    const transaction = edit?.(state);
    if (transaction) dispatch?.(transaction);
    return true;
  };
}

function keysFor(design: DocxView): Record<string, Command> {
  const { bullets, numbers } = commands.listsOf(design);
  return {
    "Mod-b": key(commands.toggleMark("bold")),
    "Mod-i": key(commands.toggleMark("italic")),
    "Mod-u": key(commands.toggleMark("underline")),
    "Shift-Mod-x": key(commands.toggleMark("strike")),
    "Shift-Mod-l": key(commands.setAlign("left")),
    "Shift-Mod-e": key(commands.setAlign("center")),
    "Shift-Mod-r": key(commands.setAlign("right")),
    "Shift-Mod-j": key(commands.setAlign("both")),
    "Shift-Mod-8": key(bullets ? commands.toggleList(bullets) : null),
    "Shift-Mod-7": key(numbers ? commands.toggleList(numbers) : null),
    Tab: key(commands.tab),
    "Shift-Tab": key(commands.shiftLevel(-1)),
  };
}

class DocxEditor extends SharedText<Snapshot> implements Pictures {
  protected readonly bar: DocxBar;
  protected readonly holder = element("div", "docx-sheet");
  private readonly root: HTMLElement;
  private readonly page = element("div", "document-page docx-page", this.holder);
  private readonly zoom: Zoom;
  private readonly look = document.createElement("style");
  private readonly sizing = new ResizeObserver(() => this.sizeSheet());
  private scale = 1;
  private design: DocxView = { styles: null, numbering: null, page: null };
  private pages: Pages | undefined;
  private pageAreas: Area[] = [];
  /** Pictures that are still on their way. */
  private readonly coming = new Set<Promise<void>>();

  constructor(root: HTMLElement, client: Client) {
    super(root, client);
    this.root = root;
    this.zoom = new Zoom({
      area: this.page,
      inset: PAGE_INSET,
      fits: () => this.fits(),
      scale: (scale) => this.scaleTo(scale),
    });
    this.bar = new DocxBar(this.zoom, this.status);
    root.append(this.bar.element, this.page, this.look);
    new MutationObserver(() => this.zoom.refit()).observe(root, { attributeFilter: ["data-fit"] });
  }

  protected open({ doc, view }: Snapshot): Opened {
    const client = this.client;
    const text = ProseNode.fromJSON(schema, doc);
    const lookOf = (block: ProseNode) => view.styles?.styles[block.attrs.style ?? ""];
    this.design = view;
    this.look.textContent = styleSheet(view);
    const rules = {
      keepNext: (block: ProseNode) => lookOf(block)?.keepNext === true,
      startsPage: (block: ProseNode) => block.attrs.pageBreak || lookOf(block)?.pageBreak === true,
    };
    this.pages = new Pages(pageSize(view), rules, () => !this.fitted());
    return {
      doc: text,
      keys: keysFor(view),
      plugins: [
        blockIds(),
        fitsPastes((asset) => writablePicture(client.heldAsset(asset))),
        followsLinks(({ href }) => followLink(href)),
        this.pages.plugin,
      ],
      attributes: { class: "docx-text" },
      nodeViews: { image: (node) => this.imageOf(node) },
    };
  }

  protected showKeys(view: EditorView): void {
    this.bar.showFor(view, this.design);
  }

  override load(snapshot: unknown, person: Person, sent: Sent): void {
    super.load(snapshot, person, sent);
    this.sizing.disconnect();
    if (this.view) this.sizing.observe(this.view.dom);
    this.zoom.refit();
    const assets = new Set<string>();
    this.view?.state.doc.descendants(({ attrs }) => {
      if (typeof attrs.asset === "string") assets.add(attrs.asset);
    });
    this.client.retainAssets(assets);
  }

  private scaleTo(scale: number): void {
    this.scale = scale;
    const text = this.view?.dom;
    if (!text) return;
    const room = this.page.clientWidth - 2 * PAGE_INSET;
    text.style.width = this.fitted() ? `${room / scale}px` : "";
    text.style.transform = `scale(${scale})`;
    text.dataset.scale = String(scale);
    this.sizeSheet();
  }

  private sizeSheet(): void {
    const text = this.view?.dom;
    if (!text) return;
    this.holder.style.width = `${text.offsetWidth * this.scale}px`;
    this.holder.style.height = `${text.offsetHeight * this.scale}px`;
  }

  private fitted(): boolean {
    return this.root.hasAttribute("data-fit");
  }

  private fits(): Record<Fitting, number> {
    if (this.fitted()) return { width: 1, page: 1 };
    const sheet = pageSize(this.design);
    const width = (this.page.clientWidth - 2 * PAGE_INSET) / sheet.width;
    const height = (this.page.clientHeight - 2 * PAGE_INSET) / sheet.height;
    return { width, page: Math.min(width, height) };
  }

  /** Shows a picture of the file once its bytes are here. */
  private imageOf(node: ProseNode): NodeView {
    const { dom } = DOMSerializer.renderSpec(document, picture(node));
    const coming = this.client
      .asset(node.attrs.asset)
      .then((bytes) => showPicture(dom as HTMLImageElement, bytes))
      .catch((error) => {
        if (dom.isConnected) console.error(error);
      })
      .finally(() => this.coming.delete(coming));
    this.coming.add(coming);
    return { dom };
  }

  async pictures(): Promise<number> {
    await Promise.all(this.coming);
    await settled();
    if (this.view) this.pages?.finish(this.view);
    await settled();
    this.pageAreas = this.pagesNow();
    return this.pageAreas.length;
  }

  async picture(index: number): Promise<Area> {
    const area = this.pageAreas[index];
    if (!area) throw new Error(`There is no page ${index + 1}.`);
    return area;
  }

  private pagesNow(): Area[] {
    const text = this.view?.dom;
    if (!text) return [];
    const zoom = this.scale;
    const sheet = areaOf(text);
    const tops = [sheet.y];
    const bottoms: number[] = [];
    for (const space of text.querySelectorAll<HTMLElement>(".page-space")) {
      const end = areaOf(space).y + Number(space.dataset.end ?? 0) * zoom;
      bottoms.push(end);
      tops.push(end + PAGE_GAP * zoom);
    }
    bottoms.push(sheet.y + sheet.height);
    return tops.map((top, index) => ({
      x: sheet.x,
      y: top,
      width: sheet.width,
      height: (bottoms[index] ?? top) - top,
    }));
  }
}

export function createEditor(element: HTMLElement, client: Client): DocxEditor {
  return new DocxEditor(element, client);
}
