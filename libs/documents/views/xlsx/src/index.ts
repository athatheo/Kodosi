import {
  type Area,
  areaOf,
  batchOf,
  type Client,
  colorOf,
  type Editor,
  followLink,
  Outbox,
  opensLink,
  type Person,
  type Pictures,
  type Sent,
  Status,
  settled,
} from "@documents/client";
import type { Changed, Peer } from "@documents/contract";
import {
  AddWorksheetMergeMutation,
  DISABLE_AUTO_FOCUS_KEY,
  HeaderMoveRenderController,
  InsertColCommand,
  InsertColMutation,
  InsertRowCommand,
  InsertRowMutation,
  InsertSheetMutation,
  type IRender,
  IRenderManagerService,
  MoveRangeMutation,
  RemoveColCommand,
  RemoveColMutation,
  RemoveNumfmtMutation,
  RemoveRowCommand,
  RemoveRowMutation,
  RemoveSheetCommand,
  RemoveSheetMutation,
  RemoveWorksheetMergeMutation,
  SetColHiddenMutation,
  SetColVisibleMutation,
  SetFrozenMutation,
  SetNumfmtMutation,
  SetRangeValuesMutation,
  SetRowHiddenMutation,
  SetRowVisibleMutation,
  SetScrollOperation,
  SetSelectionsOperation,
  SetWorksheetActiveOperation,
  SetWorksheetColWidthMutation,
  SetWorksheetNameCommand,
  SetWorksheetNameMutation,
  SetWorksheetRowHeightMutation,
  SetWorksheetRowIsAutoHeightMutation,
  SheetInterceptorService,
  sheetContentViewportKeys,
  UniverSheetsCorePreset,
} from "@univerjs/preset-sheets-core";
import sheetsCoreEnUS from "@univerjs/preset-sheets-core/locales/en-US";
import {
  BooleanNumber,
  CellValueType,
  createUniver,
  DateSystem,
  Direction,
  type ICellData,
  ICommandService,
  IContextService,
  type IFreeze,
  type IRange,
  type IStyleData,
  IUndoRedoService,
  type IWorkbookData,
  LifecycleStages,
  LocaleType,
  mergeLocales,
  mergeWorksheetSnapshotWithDefault,
  RANGE_TYPE,
} from "@univerjs/presets";
import { createElement, Pencil } from "lucide";
import { type CellUpdate, cellOf, cellPatch, wholeColumns } from "./cells";
import "@univerjs/preset-sheets-core/lib/index.css";
import { language } from "@documents/words";
import { XlsxBar } from "./bar";
import {
  type CellChange,
  type Change,
  type Frozen,
  freezes,
  hides,
  type LinkTarget,
  linkAt,
  linksOf,
  type Merge,
  moveChange,
  moveFrozen,
  moveLine,
  moveLink,
  movePlace,
  movesLines,
  type Place,
  rangeOf,
  SheetFitting,
  type SheetLink,
  type Snapshot,
  syncLooks,
  touches,
  withoutSheet,
} from "./change";
import { SheetControl } from "./control";
import { fromUniver, type Look, toUniver } from "./look";
import { visibleMark } from "./marks";
import "./xlsx.css";

interface CellReader {
  look(row: number, column: number): CellChange;
  formula(row: number, column: number): string | null;
}

interface Mutation {
  id: string;
  params: object;
}

type LineInfo = Record<string, { h?: number; w?: number } | undefined> | undefined;

interface Selections {
  subUnitId: string;
  selections: { range: IRange }[];
}

interface EditedCell {
  sheet: string;
  row: number;
  column: number;
}

interface Ordered {
  rev: number;
  change: Change;
}

interface Marked {
  mark: HTMLElement | undefined;
  peer: Peer;
  place: Place;
  rev: number;
}

const UNIVER_LOCALES: Readonly<Record<string, [LocaleType, () => Promise<{ default: object }>]>> = {
  de: [LocaleType.DE_DE, () => import("@univerjs/preset-sheets-core/locales/de-DE")],
  es: [LocaleType.ES_ES, () => import("@univerjs/preset-sheets-core/locales/es-ES")],
  fr: [LocaleType.FR_FR, () => import("@univerjs/preset-sheets-core/locales/fr-FR")],
  it: [LocaleType.IT_IT, () => import("@univerjs/preset-sheets-core/locales/it-IT")],
  ja: [LocaleType.JA_JP, () => import("@univerjs/preset-sheets-core/locales/ja-JP")],
  ko: [LocaleType.KO_KR, () => import("@univerjs/preset-sheets-core/locales/ko-KR")],
  "zh-Hans": [LocaleType.ZH_CN, () => import("@univerjs/preset-sheets-core/locales/zh-CN")],
};
const UNIVER_CHOICE = UNIVER_LOCALES[language()];
const translation = await UNIVER_CHOICE?.[1]().catch(console.error);
const UNIVER_LOCALE = translation && UNIVER_CHOICE ? UNIVER_CHOICE[0] : LocaleType.EN_US;
const UNIVER_WORDS = translation ? translation.default : sheetsCoreEnUS;

const WORKBOOK = "workbook";
const REMOTE = { fromCollab: true };
const SPARE_ROWS = 100;
const SPARE_COLUMNS = 10;
const MIN_ROWS = 200;
const MIN_COLUMNS = 26;
const PIXELS_PER_CHARACTER = 7;
const WIDTH_PADDING = 5;
const PIXELS_PER_POINT = 4 / 3;
const PAUSE_MS = 150;
const MOST_PAUSES = 60;

const MENU = { "sheet.contextMenu.permission": { hidden: true } };
const NOTHING_FROZEN: Frozen = { top: 0, left: 0, rows: 0, columns: 0 };

const STRUCTURE = {
  rows: {
    insert: InsertRowMutation.id,
    remove: RemoveRowMutation.id,
    insertCommand: InsertRowCommand.id,
    removeCommand: RemoveRowCommand.id,
    direction: Direction.UP,
    hide: SetRowHiddenMutation.id,
    show: SetRowVisibleMutation.id,
  },
  columns: {
    insert: InsertColMutation.id,
    remove: RemoveColMutation.id,
    insertCommand: InsertColCommand.id,
    removeCommand: RemoveColCommand.id,
    direction: Direction.LEFT,
    hide: SetColHiddenMutation.id,
    show: SetColVisibleMutation.id,
  },
} as const;

function pixelWidth(characters: number): number {
  return Math.round(characters * PIXELS_PER_CHARACTER + WIDTH_PADDING);
}

function characterWidth(pixels: number): number {
  return (pixels - WIDTH_PADDING) / PIXELS_PER_CHARACTER;
}

function frozenOf({ startRow, startColumn, ySplit, xSplit }: IFreeze): Frozen {
  return {
    top: ySplit > 0 ? Math.max(startRow - ySplit, 0) : 0,
    left: xSplit > 0 ? Math.max(startColumn - xSplit, 0) : 0,
    rows: ySplit,
    columns: xSplit,
  };
}

function univerFreeze({ top, left, rows, columns }: Frozen): IFreeze {
  return {
    startRow: rows > 0 ? top + rows : -1,
    startColumn: columns > 0 ? left + columns : -1,
    ySplit: rows,
    xSplit: columns,
  };
}

function isFrozen({ rows, columns }: Frozen): boolean {
  return rows > 0 || columns > 0;
}

function lineData(
  sizes: Record<string, number>,
  size: (value: number) => object,
  hidden: readonly number[],
  styles: Record<string, number> = {},
): Record<string, object> {
  const data: Record<string, object> = Object.fromEntries(
    Object.entries(sizes).map(([line, value]) => [line, size(value)]),
  );
  for (const line of hidden) data[line] = { ...data[line], hd: BooleanNumber.TRUE };
  for (const [line, style] of Object.entries(styles))
    data[line] = { ...data[line], s: String(style) };
  return data;
}

function keepLinesInPlace(renders: IRenderManagerService): void {
  const moves = renders.getRenderUnitById(WORKBOOK)?.with(HeaderMoveRenderController);
  moves?.interceptor.intercept(
    moves.interceptor.getInterceptPoints().HEADER_MOVE_PERMISSION_CHECK,
    {
      priority: 1,
      handler: () => false,
    },
  );
}

function lineRange(kind: "rows" | "columns", line: number): IRange {
  return kind === "rows"
    ? { startRow: line, endRow: line, startColumn: 0, endColumn: 0 }
    : { startRow: 0, endRow: 0, startColumn: line, endColumn: line };
}

function workbookData(snapshot: Snapshot): IWorkbookData {
  const styles: Record<string, IStyleData> = {
    normal: { ff: snapshot.defaultFont.name, fs: snapshot.defaultFont.size },
  };
  for (const [index, look] of snapshot.looks.entries()) styles[String(index)] = toUniver(look);
  const sheets: IWorkbookData["sheets"] = {};
  for (const sheet of snapshot.sheets) {
    const cellData: Record<string, Record<string, ICellData>> = {};
    for (const [row, cells] of Object.entries(sheet.cells)) {
      cellData[row] = Object.fromEntries(
        Object.entries(cells).map(([column, cell]) => [column, cellOf(cell)]),
      );
    }
    sheets[sheet.id] = {
      id: sheet.id,
      name: sheet.name,
      defaultStyle: "normal",
      rowCount: Math.max(sheet.rows + SPARE_ROWS, MIN_ROWS),
      columnCount: Math.max(sheet.columns + SPARE_COLUMNS, MIN_COLUMNS),
      cellData,
      mergeData: sheet.merges.map(mergeRange),
      columnData: lineData(
        sheet.widths,
        (width) => ({ w: pixelWidth(width) }),
        sheet.hiddenColumns,
        sheet.columnStyles,
      ),
      rowData: lineData(
        sheet.heights,
        (height) => ({ h: height * PIXELS_PER_POINT, ia: BooleanNumber.FALSE }),
        sheet.hiddenRows,
      ),
      freeze: univerFreeze(sheet.frozen),
    };
  }
  return {
    id: WORKBOOK,
    name: WORKBOOK,
    appVersion: "1",
    locale: LocaleType.EN_US,
    dateSystem: snapshot.date1904 ? DateSystem.Date1904 : DateSystem.Date1900,
    sheetOrder: snapshot.sheets.map((sheet) => sheet.id),
    styles,
    sheets,
  };
}

function mergeRange([startRow, startColumn, endRow, endColumn]: Merge): IRange {
  return { startRow, startColumn, endRow, endColumn };
}

function mergeOf(range: IRange): Merge {
  return [range.startRow, range.startColumn, range.endRow, range.endColumn];
}

function valueOf(cell: ICellData | null | undefined): CellChange["value"] {
  const value = cell?.v;
  if (value === undefined || value === null || value === "") return null;
  return cell?.t === CellValueType.BOOLEAN ? Boolean(value) : value;
}

function wholeCell(
  row: number,
  column: number,
  cell: ICellData | null | undefined,
  reader: CellReader,
): CellChange {
  return {
    ...reader.look(row, column),
    value: valueOf(cell) ?? null,
    formula: reader.formula(row, column),
  };
}

function cellChange(
  row: number,
  column: number,
  cell: ICellData | null,
  reader: CellReader,
): CellChange {
  const change: CellChange = cell && "s" in cell ? reader.look(row, column) : { row, column };
  if (cell === null || "v" in cell) change.value = valueOf(cell) ?? null;
  if (cell === null || "f" in cell || "si" in cell) change.formula = reader.formula(row, column);
  if (cell === null) change.style = null;
  return change;
}

function cellsOf(
  rows: Record<string, Record<string, ICellData | null>>,
  reader: CellReader,
): CellChange[] {
  return Object.entries(rows).flatMap(([row, columns]) =>
    Object.entries(columns).map(([column, cell]) =>
      cellChange(Number(row), Number(column), cell, reader),
    ),
  );
}

function perLine<V>(
  ranges: readonly IRange[],
  kind: "rows" | "columns",
  value: (line: number) => V | undefined,
): Record<string, V> {
  const [start, end] =
    kind === "rows" ? (["startRow", "endRow"] as const) : (["startColumn", "endColumn"] as const);
  const out: Record<string, V> = {};
  for (const range of ranges) {
    for (let line = range[start]; line <= range[end]; line++) {
      const found = value(line);
      if (found !== undefined) out[line] = found;
    }
  }
  return out;
}

function sized(
  size: number | Record<string, number | null | undefined>,
  convert: (pixels: number) => number,
): (line: number) => number | undefined {
  return (line) => {
    const pixels = typeof size === "number" ? size : size[line];
    return typeof pixels === "number" ? convert(pixels) : undefined;
  };
}

class XlsxEditor implements Editor, Pictures {
  private readonly root: HTMLElement;
  private readonly client: Client;
  private readonly canvas: HTMLElement;
  private readonly marks: HTMLElement;
  readonly status: Status;
  private readonly bar: XlsxBar;
  private readonly outbox = new Outbox<Change>();
  private univer: ReturnType<typeof createUniver> | undefined;
  private worker: Worker | undefined;
  private commands: ICommandService | undefined;
  private context: IContextService | undefined;
  private interceptor: SheetInterceptorService | undefined;
  private undo: IUndoRedoService | undefined;
  private control: SheetControl | undefined;
  private marked = new Map<string, Marked>();
  private render: IRender | undefined;
  private pendingMarks = 0;
  private remote = false;
  private fileLooks: (Look | undefined)[] = [];
  private rev = 0;
  private here: Place | null = null;
  private placeWaits = false;
  private editing: EditedCell | null = null;
  private workbookChanged = false;
  private held: (Ordered | "answer")[] = [];
  private links: SheetLink[] = [];
  private canEdit = false;
  private pressed: Pick<MouseEvent, "metaKey" | "ctrlKey"> = { metaKey: false, ctrlKey: false };

  constructor(root: HTMLElement, client: Client) {
    this.root = root;
    this.client = client;
    this.status = new Status(root);
    this.bar = new XlsxBar(this.status.element);
    root.append(this.bar.element);
    const holder = root.appendChild(document.createElement("div"));
    holder.className = "xlsx-holder";
    this.canvas = holder.appendChild(document.createElement("div"));
    this.canvas.className = "xlsx-canvas";
    this.canvas.addEventListener(
      "pointerdown",
      ({ metaKey, ctrlKey }) => {
        this.pressed = { metaKey, ctrlKey };
        this.context?.setContextValue(DISABLE_AUTO_FOCUS_KEY, false);
      },
      { capture: true },
    );
    root.addEventListener("focusin", (event) => {
      if (event.target instanceof Node && !this.canvas.contains(event.target)) {
        this.context?.setContextValue(DISABLE_AUTO_FOCUS_KEY, true);
      }
    });
    this.marks = holder.appendChild(document.createElement("div"));
    this.marks.className = "xlsx-marks";
    new ResizeObserver(() => this.requestMarks()).observe(holder);
    new MutationObserver(() => this.univer?.univerAPI.toggleDarkMode(this.dark())).observe(root, {
      attributeFilter: ["data-scheme", "data-dark-pages"],
    });
  }

  private dark(): boolean {
    if (!this.root.hasAttribute("data-dark-pages")) return false;
    const scheme = this.root.dataset.scheme;
    return scheme ? scheme === "dark" : window.matchMedia("(prefers-color-scheme: dark)").matches;
  }

  load(raw: unknown, person: Person, sent: Sent): void {
    const snapshot = raw as Snapshot;
    if (this.held.includes("answer")) this.outbox.answered();
    const dropped = this.outbox.loaded(sent);
    if (dropped) this.outbox.clear();
    const fitting = new SheetFitting(
      snapshot.sheets.map(({ id }) => id),
      this.fileLooks,
      snapshot.looks,
    );
    this.outbox.move((change) => fitting.fit(change));
    if (dropped || fitting.lost) this.status.kept("");
    this.univer?.univer.dispose();
    this.worker?.terminate();
    this.worker = new Worker(new URL("./formula-worker.ts", import.meta.url), { type: "module" });
    const made = createUniver({
      darkMode: this.dark(),
      locale: UNIVER_LOCALE,
      locales: { [UNIVER_LOCALE]: mergeLocales(UNIVER_WORDS) },
      presets: [
        UniverSheetsCorePreset({
          container: this.canvas,
          disableAutoFocus: true,
          workerURL: this.worker,
          toolbar: false,
          footer: false,
          menu: MENU,
          sheets: { enableFillHandle: person.canEdit },
        }),
      ],
    });
    this.univer = made;
    this.editing = null;
    this.workbookChanged = false;
    this.held = [];
    this.marks.replaceChildren();
    this.marked.clear();
    this.here = null;
    this.placeWaits = false;
    this.rev = 0;
    this.render = undefined;
    this.fileLooks = [...snapshot.looks];
    this.links = snapshot.sheets.flatMap(linksOf);
    this.canEdit = person.canEdit;
    made.univerAPI.createWorkbook(workbookData(snapshot));
    const injector = made.univer.__getInjector();
    this.commands = injector.get(ICommandService);
    this.context = injector.get(IContextService);
    this.interceptor = injector.get(SheetInterceptorService);
    this.undo = injector.get(IUndoRedoService);
    this.control = new SheetControl(made.univerAPI, this.commands, this.undo, snapshot.defaultFont);
    this.commands.onMutationExecutedForCollab((info, options) => {
      if (this.remote || options?.onlyLocal || options?.fromCollab) return;
      const change = this.changeOf(info.id, (info.params ?? {}) as Record<string, unknown>);
      if (change) {
        this.outbox.add(change);
        this.moveMarks(change, Number.POSITIVE_INFINITY);
        this.moveLinks(change);
        this.client.pull();
      }
    });
    this.commands.onCommandExecuted((info) => {
      if (info.id === SetSelectionsOperation.id) this.placed(info.params as Selections);
      else if (info.id === SetScrollOperation.id || info.id === SetWorksheetActiveOperation.id)
        this.requestMarks();
      if (info.id !== SetScrollOperation.id) this.bar.update();
    });
    made.univerAPI.addEvent(made.univerAPI.Event.LifeCycleChanged, ({ stage }) => {
      if (stage !== LifecycleStages.Rendered) return;
      const renders = injector.get(IRenderManagerService);
      keepLinesInPlace(renders);
      this.render = renders.getRenderUnitById(WORKBOOK) ?? undefined;
      this.requestMarks();
    });
    made.univerAPI.addEvent(made.univerAPI.Event.SheetZoomChanged, () => {
      this.requestMarks();
    });
    made.univerAPI.addEvent(made.univerAPI.Event.CellClicked, ({ worksheet, row, column }) => {
      const link = linkAt(this.links, worksheet.getSheetId(), row, column);
      if (link && opensLink(this.pressed, this.canEdit)) this.followCell(link.to);
    });
    made.univerAPI.addEvent(made.univerAPI.Event.CellHover, ({ worksheet, row, column }) => {
      const link = linkAt(this.links, worksheet.getSheetId(), row, column);
      this.canvas.title = link ? ("href" in link.to ? link.to.href : link.to.location) : "";
    });
    made.univerAPI.addEvent(made.univerAPI.Event.SheetEditStarted, ({ worksheet, row, column }) => {
      this.editing = { sheet: worksheet.getSheetId(), row, column };
      this.sendPlace();
    });
    made.univerAPI.addEvent(made.univerAPI.Event.SheetEditEnded, () => {
      this.editing = null;
      for (const ordered of this.held.splice(0)) {
        if (ordered === "answer") this.answered();
        else this.showOrdered(ordered);
      }
      this.sendPlace();
      this.client.pull();
    });
    for (const change of this.outbox.unanswered()) {
      this.show(change, true);
      this.moveLinks(change);
    }
    if (!person.canEdit) {
      made.univerAPI.getActiveWorkbook()?.setEditable(false);
    }
    this.bar.show(this.control, person.canEdit);
  }

  private lookOf(sheet: string, row: number, column: number): CellChange {
    const range = this.univer?.univerAPI
      .getActiveWorkbook()
      ?.getSheetBySheetId(sheet)
      ?.getRange(row, column);
    const style = range?.getCellData()?.s;
    if (
      typeof style === "string" &&
      /^\d+$/.test(style) &&
      this.fileLooks[Number(style)] !== undefined
    ) {
      return { row, column, style: Number(style) };
    }
    const look = fromUniver(range?.getCellStyleData("cell") ?? {});
    return Object.keys(look).length > 0 ? { row, column, look } : { row, column, style: null };
  }

  private reader(sheet: string): CellReader {
    const worksheet = () => this.univer?.univerAPI.getActiveWorkbook()?.getSheetBySheetId(sheet);
    return {
      look: (row, column) => this.lookOf(sheet, row, column),
      formula: (row, column) =>
        worksheet()?.getRange(row, column).getFormula().replace(/^=/, "") || null,
    };
  }

  private restyled(sheet: string, ranges: readonly IRange[]): Change | null {
    const cells: CellChange[] = [];
    for (const range of ranges) {
      for (let row = range.startRow; row <= range.endRow; row++) {
        for (let column = range.startColumn; column <= range.endColumn; column++) {
          cells.push(this.lookOf(sheet, row, column));
        }
      }
    }
    return cells.length > 0 ? { kind: "cells", sheet, cells } : null;
  }

  private placed({ subUnitId, selections }: Selections): void {
    const range = selections[0]?.range;
    if (range) {
      this.here = {
        sheet: subUnitId,
        row: range.startRow,
        column: range.startColumn,
        endRow: range.endRow,
        endColumn: range.endColumn,
      };
      this.sendPlace();
    }
  }

  private sendPlace(): void {
    if (!this.here) return;
    this.placeWaits = this.held.length > 0 || this.outbox.unanswered().some(movesLines);
    if (!this.placeWaits)
      this.client.place(this.editing ? { ...this.here, editing: true } : this.here);
  }

  private changeOf(id: string, params: Record<string, unknown>): Change | null {
    const sheet = params.subUnitId as string;
    const range = params.range as IRange;
    const reader = this.reader(sheet);
    switch (id) {
      case SetRangeValuesMutation.id: {
        const rows = (params.cellValue ?? {}) as Record<string, Record<string, ICellData | null>>;
        const cells = cellsOf(rows, reader);
        return cells.length > 0 ? { kind: "cells", sheet, cells } : null;
      }
      case SetNumfmtMutation.id: {
        const values = (params.values ?? {}) as Record<string, { ranges: IRange[] }>;
        return this.restyled(
          sheet,
          Object.values(values).flatMap((value) => value.ranges),
        );
      }
      case RemoveNumfmtMutation.id:
        return this.restyled(sheet, params.ranges as IRange[]);
      case InsertRowMutation.id:
        return this.inserted(
          "rows",
          sheet,
          range.startRow,
          range.endRow - range.startRow + 1,
          params.rowInfo as LineInfo,
        );
      case RemoveRowMutation.id:
        return this.lines("rows", sheet, range.startRow, range.startRow - range.endRow - 1);
      case InsertColMutation.id:
        return this.inserted(
          "columns",
          sheet,
          range.startColumn,
          range.endColumn - range.startColumn + 1,
          params.colInfo as LineInfo,
        );
      case RemoveColMutation.id:
        return this.lines(
          "columns",
          sheet,
          range.startColumn,
          range.startColumn - range.endColumn - 1,
        );
      case SetWorksheetNameMutation.id:
        return { kind: "renameSheet", sheet, name: params.name as string };
      case InsertSheetMutation.id: {
        const made = params.sheet as {
          id: string;
          name: string;
          cellData?: Record<string, Record<string, ICellData | null>>;
        };
        const added: Change = {
          kind: "addSheet",
          id: made.id,
          name: made.name,
          index: params.index as number,
        };
        const cells = cellsOf(made.cellData ?? {}, this.reader(made.id));
        return cells.length > 0
          ? { kind: "group", changes: [added, { kind: "cells", sheet: made.id, cells }] }
          : added;
      }
      case RemoveSheetMutation.id:
        return { kind: "removeSheet", sheet };
      case SetWorksheetColWidthMutation.id:
        return {
          kind: "size",
          sheet,
          widths: perLine(
            params.ranges as IRange[],
            "columns",
            sized(params.colWidth as number, characterWidth),
          ),
        };
      case SetWorksheetRowHeightMutation.id:
        return {
          kind: "size",
          sheet,
          heights: perLine(
            params.ranges as IRange[],
            "rows",
            sized(params.rowHeight as number, (pixels) => pixels / PIXELS_PER_POINT),
          ),
        };
      case AddWorksheetMergeMutation.id:
        return { kind: "merges", sheet, add: (params.ranges as IRange[]).map(mergeOf) };
      case RemoveWorksheetMergeMutation.id:
        return { kind: "merges", sheet, remove: (params.ranges as IRange[]).map(mergeOf) };
      case SetRowHiddenMutation.id:
      case SetRowVisibleMutation.id:
        return {
          kind: "hidden",
          sheet,
          rows: perLine(params.ranges as IRange[], "rows", () => id === SetRowHiddenMutation.id),
        };
      case SetColHiddenMutation.id:
      case SetColVisibleMutation.id:
        return {
          kind: "hidden",
          sheet,
          columns: perLine(
            params.ranges as IRange[],
            "columns",
            () => id === SetColHiddenMutation.id,
          ),
        };
      case SetFrozenMutation.id:
        return { kind: "freeze", sheet, ...frozenOf(params as unknown as IFreeze) };
      case SetWorksheetRowIsAutoHeightMutation.id: {
        const fits = params.autoHeightInfo as number | Record<string, number | undefined>;
        const worksheet = this.univer?.univerAPI.getActiveWorkbook()?.getSheetBySheetId(sheet);
        return {
          kind: "size",
          sheet,
          heights: perLine(params.ranges as IRange[], "rows", (row) =>
            (typeof fits === "number" ? fits : fits[row]) === BooleanNumber.FALSE
              ? (worksheet?.getRowHeight(row) ?? 0) / PIXELS_PER_POINT
              : null,
          ),
        };
      }
      case MoveRangeMutation.id: {
        const sides = [params.from, params.to] as {
          subUnitId: string;
          value: Record<string, Record<string, ICellData | null>>;
        }[];
        const changes = sides.flatMap<Change>(({ subUnitId, value }) => {
          const reader = this.reader(subUnitId);
          const cells = Object.entries(value ?? {}).flatMap(([row, columns]) =>
            Object.entries(columns).map(([column, cell]) =>
              wholeCell(Number(row), Number(column), cell, reader),
            ),
          );
          return cells.length > 0 ? [{ kind: "cells", sheet: subUnitId, cells }] : [];
        });
        return changes.length > 0 ? { kind: "group", changes } : null;
      }
      default:
        return null;
    }
  }

  private inserted(
    kind: "rows" | "columns",
    sheet: string,
    at: number,
    count: number,
    info: LineInfo,
  ): Change {
    const lines = this.lines(kind, sheet, at, count);
    const sizes: Record<string, number> = {};
    for (const [offset, line] of Object.entries(info ?? {})) {
      const pixels = kind === "rows" ? line?.h : line?.w;
      if (typeof pixels !== "number") continue;
      sizes[at + Number(offset)] =
        kind === "rows" ? pixels / PIXELS_PER_POINT : characterWidth(pixels);
    }
    if (Object.keys(sizes).length === 0) return lines;
    if (kind === "columns") {
      return { kind: "group", changes: [lines, { kind: "size", sheet, widths: sizes }] };
    }
    const heights: Change = { kind: "size", sheet, heights: sizes };
    this.showSizes(heights);
    return { kind: "group", changes: [lines, heights] };
  }

  private lines(kind: "rows" | "columns", sheet: string, at: number, count: number): Change {
    return { kind, sheet, at, count };
  }

  batch(): unknown | null {
    return this.workbookChanged || this.held.length > 0 ? null : batchOf(this.outbox.next());
  }

  private run(mutations: Mutation[]): void {
    this.remote = true;
    try {
      for (const { id, params } of mutations) this.commands?.syncExecuteCommand(id, params, REMOTE);
    } finally {
      this.remote = false;
    }
  }

  private showCells(change: CellUpdate, own: boolean): void {
    const { sheet } = change;
    const workbook = this.univer?.univerAPI.getActiveWorkbook();
    const target = workbook?.getSheetBySheetId(sheet)?.getSheet();
    if (!workbook || !target) return;
    const style =
      "look" in change && change.look
        ? typeof change.style === "number"
          ? String(change.style)
          : (workbook.getWorkbook().getStyles().setValue(toUniver(change.look)) ?? null)
        : null;
    if (change.kind === "columnStyle") target.setColumnStyle(change.column, style);
    else if (change.kind === "format" && wholeColumns(change)) {
      const [, left, , right] = change.range;
      for (let column = left; column <= right; column++) target.setColumnStyle(column, style);
    }
    const cellValue = cellPatch(
      change,
      own ? [] : this.outbox.unanswered(),
      target.getCellMatrix().getMatrix(),
      style,
    );
    this.run([
      {
        id: SetRangeValuesMutation.id,
        params: { unitId: WORKBOOK, subUnitId: sheet, cellValue, isOverrideStyle: true },
      },
    ]);
  }

  private showLines(
    kind: "rows" | "columns",
    sheet: string,
    at: number,
    count: number,
    own: boolean,
  ): void {
    if (!own) this.outbox.move((change) => moveChange(change, sheet, kind, at, count));
    const worksheet = this.univer?.univerAPI.getActiveWorkbook()?.getSheetBySheetId(sheet);
    const last = at + Math.abs(count) - 1;
    const range =
      kind === "rows"
        ? {
            startRow: at,
            endRow: last,
            startColumn: 0,
            endColumn: Math.max((worksheet?.getMaxColumns() ?? 1) - 1, 0),
            rangeType: RANGE_TYPE.ROW,
          }
        : {
            startRow: 0,
            endRow: Math.max((worksheet?.getMaxRows() ?? 1) - 1, 0),
            startColumn: at,
            endColumn: last,
            rangeType: RANGE_TYPE.COLUMN,
          };
    const names = STRUCTURE[kind];
    const params = {
      unitId: WORKBOOK,
      subUnitId: sheet,
      range,
      direction: names.direction,
    };
    const inserts = count > 0;
    const panes = this.frozenOf(sheet);
    const shown =
      this.univer?.univerAPI.getActiveWorkbook()?.getActiveSheet().getSheetId() ?? sheet;
    const shownPanes = this.frozenOf(shown);
    const intercepted = this.interceptor?.onCommandExecute({
      id: inserts ? names.insertCommand : names.removeCommand,
      params,
    });
    const withoutPanes = (mutations: Mutation[] = []) =>
      mutations.filter(({ id }) => id !== SetFrozenMutation.id);
    this.run([
      ...withoutPanes(intercepted?.preRedos),
      {
        id: inserts ? names.insert : names.remove,
        params: { unitId: WORKBOOK, subUnitId: sheet, range },
      },
      ...withoutPanes(intercepted?.redos),
    ]);
    if (isFrozen(panes)) this.freeze(sheet, moveFrozen(panes, kind, at, count));
    if (shown !== sheet && isFrozen(shownPanes)) this.freeze(shown, shownPanes);
    this.undo?.clearUndoRedo(WORKBOOK);
    this.follow(kind, sheet, at, count);
  }

  private frozenOf(sheet: string): Frozen {
    const freeze = this.univer?.univerAPI
      .getActiveWorkbook()
      ?.getSheetBySheetId(sheet)
      ?.getFreeze();
    return freeze ? frozenOf(freeze) : NOTHING_FROZEN;
  }

  private freeze(sheet: string, frozen: Frozen): void {
    this.run([
      {
        id: SetFrozenMutation.id,
        params: { unitId: WORKBOOK, subUnitId: sheet, ...univerFreeze(frozen), resetScroll: false },
      },
    ]);
  }

  private showHidden(change: Extract<Change, { kind: "hidden" }>, own: boolean): void {
    const unanswered = own ? [] : this.outbox.unanswered();
    const mutations: Mutation[] = [];
    for (const kind of ["rows", "columns"] as const) {
      const lines = Object.entries(change[kind] ?? {}).filter(
        ([line]) => !unanswered.some((waiting) => hides(waiting, change.sheet, kind, Number(line))),
      );
      for (const hide of [true, false]) {
        const ranges = lines
          .filter(([, hidden]) => hidden === hide)
          .map(([line]) => lineRange(kind, Number(line)));
        if (ranges.length === 0) continue;
        mutations.push({
          id: hide ? STRUCTURE[kind].hide : STRUCTURE[kind].show,
          params: { unitId: WORKBOOK, subUnitId: change.sheet, ranges },
        });
      }
    }
    this.run(mutations);
  }

  private follow(kind: "rows" | "columns", sheet: string, at: number, count: number): void {
    const worksheet = this.univer?.univerAPI.getActiveWorkbook()?.getActiveSheet();
    const range = worksheet?.getActiveRange();
    if (!worksheet || !range || worksheet.getSheetId() !== sheet) return;
    const moved = (line: number, lines: "rows" | "columns") =>
      lines === kind ? (moveLine(line, at, count) ?? at) : line;
    const row = moved(range.getRow(), "rows");
    const column = moved(range.getColumn(), "columns");
    if (row !== range.getRow() || column !== range.getColumn()) {
      worksheet.getRange(row, column, range.getHeight(), range.getWidth()).activate();
    }
  }

  private showGroup(changes: Change[], own: boolean): void {
    // A single external save can swap two names. Univer redirects formulas
    // after each rename, so a name must never point to two sheets at once.
    const workbook = this.univer?.univerAPI.getActiveWorkbook();
    for (const change of changes) {
      if (workbook && (change.kind === "renameSheet" || change.kind === "addSheet")) {
        const occupied = workbook.getSheetByName(change.name)?.getSheetId();
        if (
          occupied &&
          (change.kind === "addSheet" || occupied !== change.sheet) &&
          changes.some(
            (c) => (c.kind === "renameSheet" || c.kind === "removeSheet") && c.sheet === occupied,
          )
        ) {
          let n = 0;
          while (workbook.getSheetByName("_swap" + n)) n++;
          this.show({ kind: "renameSheet", sheet: occupied, name: "_swap" + n }, own);
        }
      }
      this.show(change, own);
    }
  }

  private show(change: Change, own = false): void {
    if (change.kind === "removeSheet" && !own) {
      this.outbox.move((waiting) => withoutSheet(waiting, change.sheet));
    }
    if ("sheet" in change && !this.holds(change.sheet)) return;
    const unit = { unitId: WORKBOOK };
    switch (change.kind) {
      case "cells":
      case "clear":
      case "columnStyle":
      case "format":
        this.showCells(change, own);
        break;
      case "rows":
      case "columns":
        this.showLines(change.kind, change.sheet, change.at, change.count, own);
        break;
      case "renameSheet":
      case "removeSheet": {
        const oldName = this.univer?.univerAPI
          .getActiveWorkbook()
          ?.getSheetBySheetId(change.sheet)
          ?.getSheetName();
        const target = { ...unit, subUnitId: change.sheet };
        const rename = change.kind === "renameSheet";
        const params = rename ? { ...target, name: change.name, oldName } : target;
        const intercepted = this.interceptor?.onCommandExecute({
          id: rename ? SetWorksheetNameCommand.id : RemoveSheetCommand.id,
          params,
        });
        this.run([
          ...(intercepted?.preRedos ?? []),
          rename
            ? { id: SetWorksheetNameMutation.id, params }
            : { id: RemoveSheetMutation.id, params: { ...target, subUnitName: oldName } },
          ...(intercepted?.redos ?? []),
        ]);
        break;
      }
      case "addSheet": {
        const count = this.univer?.univerAPI.getActiveWorkbook()?.getNumSheets() ?? 0;
        this.run([
          {
            id: InsertSheetMutation.id,
            params: {
              ...unit,
              index: Math.min(change.index ?? count, count),
              sheet: mergeWorksheetSnapshotWithDefault({
                id: change.id,
                name: change.name,
                defaultStyle: "normal",
                rowCount: MIN_ROWS,
                columnCount: MIN_COLUMNS,
                cellData: {},
              }),
            },
          },
        ]);
        break;
      }
      case "size":
        this.showSizes(change);
        break;
      case "merges":
        this.run([
          ...(change.add?.length
            ? [
                {
                  id: AddWorksheetMergeMutation.id,
                  params: {
                    ...unit,
                    subUnitId: change.sheet,
                    ranges: change.add.map(mergeRange),
                  },
                },
              ]
            : []),
          ...(change.remove?.length
            ? [
                {
                  id: RemoveWorksheetMergeMutation.id,
                  params: {
                    ...unit,
                    subUnitId: change.sheet,
                    ranges: change.remove.map(mergeRange),
                  },
                },
              ]
            : []),
        ]);
        break;
      case "hidden":
        this.showHidden(change, own);
        break;
      case "freeze":
        if (own || !this.outbox.unanswered().some((waiting) => freezes(waiting, change.sheet))) {
          this.freeze(change.sheet, change);
        }
        break;
      case "group":
        this.showGroup(change.changes, own);
        break;
    }
  }

  private holds(sheet: string): boolean {
    return Boolean(this.univer?.univerAPI.getActiveWorkbook()?.getSheetBySheetId(sheet));
  }

  private showSizes(change: Extract<Change, { kind: "size" }>): void {
    const sheet = this.univer?.univerAPI.getActiveWorkbook()?.getSheetBySheetId(change.sheet);
    if (!sheet) return;
    const unit = { unitId: WORKBOOK, subUnitId: change.sheet };
    for (const [column, width] of Object.entries(change.widths ?? {})) {
      const line = Number(column);
      this.run([
        {
          id: SetWorksheetColWidthMutation.id,
          params: {
            ...unit,
            ranges: [lineRange("columns", line)],
            colWidth:
              width === null ? sheet.getSheet().getConfig().defaultColumnWidth : pixelWidth(width),
          },
        },
      ]);
    }
    const columns = sheet.getMaxColumns();
    for (const [row, height] of Object.entries(change.heights ?? {})) {
      const ranges = [{ ...lineRange("rows", Number(row)), endColumn: Math.max(columns - 1, 0) }];
      if (height === null) {
        this.run([
          {
            id: SetWorksheetRowIsAutoHeightMutation.id,
            params: { ...unit, ranges, autoHeightInfo: BooleanNumber.TRUE },
          },
        ]);
        this.run(this.interceptor?.generateMutationsOfAutoHeight({ ...unit, ranges }).redos ?? []);
      } else {
        this.run([
          {
            id: SetWorksheetRowHeightMutation.id,
            params: { ...unit, ranges, rowHeight: height * PIXELS_PER_POINT },
          },
          {
            id: SetWorksheetRowIsAutoHeightMutation.id,
            params: { ...unit, ranges, autoHeightInfo: BooleanNumber.FALSE },
          },
        ]);
      }
    }
  }

  get needsSnapshot(): boolean {
    return this.workbookChanged && !this.editing;
  }

  apply(changed: Changed, own: boolean): void {
    const change = changed.body as Change | { kind: "dateSystem" } | { kind: "styles" };
    if (!this.workbookChanged && change.kind !== "dateSystem" && change.kind !== "styles") {
      const styles = this.univer?.univerAPI.getActiveWorkbook()?.getWorkbook().getStyles();
      if (
        !syncLooks(change, this.fileLooks, (id, look) =>
          styles?.addCustomStyle(String(id), toUniver(look)),
        )
      ) {
        this.workbookChanged = true;
      }
    }
    if (own) {
      if (this.held.length > 0) this.held.push("answer");
      else this.answered();
    } else if (change.kind === "dateSystem" || change.kind === "styles") {
      this.workbookChanged = true;
    } else if (!this.workbookChanged) {
      this.receive({ rev: changed.rev, change });
    }
    this.rev = changed.rev;
  }

  private answered(): void {
    this.outbox.answered();
    if (this.placeWaits) this.sendPlace();
  }

  private receive(ordered: Ordered): void {
    const editing = this.editing;
    const { change } = ordered;
    if (
      this.held.length > 0 ||
      (editing && touches(change, editing.sheet, editing.row, editing.column))
    ) {
      this.held.push(ordered);
    } else {
      this.showOrdered(ordered);
    }
  }

  private showOrdered({ rev, change }: Ordered): void {
    this.show(change);
    this.moveMarks(change, rev);
    this.moveLinks(change);
  }

  private moveLinks(change: Change): void {
    if (movesLines(change) || change.kind === "removeSheet") {
      this.links = this.links.flatMap((link) => moveLink(link, change) ?? []);
    }
  }

  private followCell(to: LinkTarget): void {
    if ("href" in to) {
      followLink(to.href);
      return;
    }
    const split = to.location.lastIndexOf("!");
    const name =
      split < 0
        ? ""
        : to.location
            .slice(0, split)
            .replace(/^'(.*)'$/, "$1")
            .replaceAll("''", "'");
    const range = rangeOf(split < 0 ? to.location : to.location.slice(split + 1));
    const workbook = this.univer?.univerAPI.getActiveWorkbook();
    const sheet = name ? workbook?.getSheetByName(name) : workbook?.getActiveSheet();
    if (!sheet || !range) return;
    sheet.activate();
    sheet.getRange(range.row, range.column).activate();
  }

  private moveMarks(change: Change, rev: number): void {
    if (movesLines(change)) {
      for (const marked of this.marked.values()) {
        if (marked.rev < rev) marked.place = movePlace(marked.place, change);
      }
    }
    this.requestMarks();
  }

  peers(peers: readonly Peer[]): void {
    const next = new Map<string, Marked>();
    for (const peer of peers) {
      const at = peer.place as Place | null;
      if (at?.row === undefined) continue;
      const known = this.marked.get(peer.id);
      if (known?.peer === peer) {
        next.set(peer.id, known);
        continue;
      }
      const place = this.outbox.unanswered().reduce(movePlace, at);
      const reuse =
        known?.peer.name === peer.name &&
        known.peer.person === peer.person &&
        !!known.place.editing === !!place.editing;
      next.set(peer.id, { peer, place, rev: this.rev, mark: reuse ? known.mark : undefined });
    }
    for (const [id, known] of this.marked) {
      if (known.mark && !next.get(id)?.mark) known.mark.remove();
    }
    this.marked = next;
    this.requestMarks();
  }

  private requestMarks(): void {
    if (!this.marked.size || this.pendingMarks) return;
    this.pendingMarks = requestAnimationFrame(() => {
      this.pendingMarks = 0;
      this.drawMarks();
    });
  }

  private drawMarks(): void {
    const render = this.render;
    if (!render || !this.marked.size) return;
    const sheet = this.univer?.univerAPI.getActiveWorkbook()?.getActiveSheet();
    if (!sheet) return;
    const panes = sheetContentViewportKeys.flatMap((key) => {
      const pane = render.scene.getViewport(key);
      return pane?.isActive ? [pane] : [];
    });
    const grid = render.engine.getCanvasElement().getBoundingClientRect();
    const frame = this.marks.getBoundingClientRect();
    const zoom = sheet.getZoom();
    for (const marked of this.marked.values()) {
      const { peer, place } = marked;
      let box = null;
      if (place.sheet === sheet.getSheetId() && place.row !== undefined) {
        const first = sheet.getRange(place.row, place.column ?? 0).getCellRect();
        const last =
          place.endRow === undefined && place.endColumn === undefined
            ? first
            : sheet
                .getRange(place.endRow ?? place.row, place.endColumn ?? place.column ?? 0)
                .getCellRect();
        box = visibleMark(
          { left: first.left, top: first.top, right: last.right, bottom: last.bottom },
          panes,
          zoom,
        );
      }
      if (!box) {
        marked.mark?.remove();
        marked.mark = undefined;
        continue;
      }
      if (!marked.mark) {
        const mark = this.marks.appendChild(document.createElement("div"));
        mark.className = "xlsx-mark";
        mark.style.borderColor = colorOf(peer.person);
        const name = mark.appendChild(document.createElement("span"));
        if (place.editing) name.append(createElement(Pencil, { class: "xlsx-editing" }));
        name.append(peer.name);
        name.style.background = mark.style.borderColor;
        marked.mark = mark;
      }
      const { style } = marked.mark;
      style.left = `${box.left + grid.left - frame.left}px`;
      style.top = `${box.top + grid.top - frame.top}px`;
      style.width = `${box.right - box.left}px`;
      style.height = `${box.bottom - box.top}px`;
    }
  }

  closed(): void {
    this.canEdit = false;
    this.univer?.univerAPI.getActiveWorkbook()?.setEditable(false);
    if (this.control) this.bar.show(this.control, false);
  }

  async pictures(): Promise<number> {
    for (let pause = 0; pause < MOST_PAUSES; pause++) {
      const stage = this.univer?.univerAPI.getCurrentLifecycleStage();
      if (stage === undefined || stage >= LifecycleStages.Steady) break;
      await settled(PAUSE_MS);
    }
    return this.univer?.univerAPI.getActiveWorkbook()?.getNumSheets() ?? 0;
  }

  async picture(index: number): Promise<Area> {
    const workbook = this.univer?.univerAPI.getActiveWorkbook();
    const sheet = workbook?.getSheets()[index];
    if (!workbook || !sheet) throw new Error(`There is no sheet ${index + 1}.`);
    workbook.setActiveSheet(sheet);
    await settled(PAUSE_MS);
    return areaOf(this.canvas);
  }

  selection(): string {
    const range = this.univer?.univerAPI.getActiveWorkbook()?.getActiveSheet()?.getSelection();
    return range?.getActiveRange()?.getDisplayValues().flat().join("\t") ?? "";
  }
}

export function createEditor(element: HTMLElement, client: Client): XlsxEditor {
  return new XlsxEditor(element, client);
}
