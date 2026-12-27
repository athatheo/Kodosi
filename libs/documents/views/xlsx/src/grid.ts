import {
  AddWorksheetMergeMutation,
  DISABLE_AUTO_FOCUS_KEY,
  HeaderMoveRenderController,
  IDefinedNamesService,
  InsertColCommand,
  InsertColMutation,
  InsertDefinedNameCommand,
  InsertRowCommand,
  InsertRowMutation,
  InsertSheetMutation,
  type IRender,
  IRenderManagerService,
  RemoveColCommand,
  RemoveColMutation,
  RemoveRowCommand,
  RemoveRowMutation,
  RemoveSheetCommand,
  RemoveSheetMutation,
  RemoveWorksheetMergeMutation,
  SetColHiddenMutation,
  SetColVisibleMutation,
  SetFrozenMutation,
  SetRangeValuesMutation,
  SetRowHiddenMutation,
  SetRowVisibleMutation,
  SetScrollOperation,
  SetSelectionsOperation,
  SetStyleCommand,
  SetWorksheetActiveOperation,
  SetWorksheetColWidthMutation,
  SetWorksheetNameCommand,
  SetWorksheetNameMutation,
  SetWorksheetRowHeightMutation,
  SetWorksheetRowIsAutoHeightMutation,
  SheetInterceptorService,
  UniverSheetsCorePreset,
} from "@univerjs/preset-sheets-core";
import {
  BooleanNumber,
  CustomCommandExecutionError,
  createUniver,
  Direction,
  ICommandService,
  IContextService,
  type IRange,
  IUndoRedoService,
  LifecycleStages,
  mergeLocales,
  mergeWorksheetSnapshotWithDefault,
  RANGE_TYPE,
} from "@univerjs/presets";
import { type CellUpdate, cellPatch, keepsResult, wholeColumns } from "./cells";
import {
  type CellChange,
  type Change,
  type Frozen,
  hides,
  type Line,
  moveFrozen,
  moveLine,
  type Place,
  type Snapshot,
} from "./change";
import { SheetControl } from "./control";
import { LOCALE, WORDS } from "./locale";
import { fromUniver, type Look, toUniver } from "./look";
import { type DefinedName, nameMutations, namesOf } from "./names";
import { moveTables, nameColumns, type Table, tableMutations } from "./tables";
import {
  frozenOf,
  isFrozen,
  lineRange,
  MIN_COLUMNS,
  MIN_ROWS,
  mergeRange,
  NOTHING_FROZEN,
  PIXELS_PER_POINT,
  pixelWidth,
  univerFreeze,
  WORKBOOK,
  workbookData,
} from "./workbook";
import "@univerjs/preset-sheets-core/lib/index.css";

interface Mutation {
  id: string;
  params: object;
}

/** What someone does in the grid. */
export interface Hand {
  changed(id: string, params: Record<string, unknown>): void;
  chose(place: Place): void;
  pressed(sheet: string, row: number, column: number): void;
  hovers(sheet: string, row: number, column: number): void;
  typing(place: { sheet: string; row: number; column: number } | null): void;
  /** The cells on the screen stand somewhere else. */
  scrolled(): void;
  /** Anything that the bar shows may be another now. */
  acted(): void;
}

const REMOTE = { fromCollab: true };
const MENU = { "sheet.contextMenu.permission": { hidden: true } };
const LINES = {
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

/** The spreadsheet on the screen: one opened workbook in the sheet library. */
export class Grid {
  readonly control: SheetControl;
  /** Knows where the cells are drawn, once they are. */
  render: IRender | undefined;
  private readonly canvas: HTMLElement;
  private readonly made: ReturnType<typeof createUniver>;
  private readonly worker = new Worker(new URL("./formula-worker.ts", import.meta.url), {
    type: "module",
  });
  private readonly commands: ICommandService;
  private readonly context: IContextService;
  private readonly interceptor: SheetInterceptorService;
  private readonly history: IUndoRedoService;
  private readonly looks: (Look | undefined)[];
  private readonly steady: Promise<void>;
  private readonly names: IDefinedNamesService;
  private readonly numbers: { id: string; number: number }[];
  private tables: readonly Table[] = [];
  private showing = false;

  constructor(
    canvas: HTMLElement,
    snapshot: Snapshot,
    { canEdit, dark }: { canEdit: boolean; dark: boolean },
    hand: Hand,
  ) {
    this.canvas = canvas;
    this.looks = [...snapshot.looks];
    this.numbers = snapshot.sheets.map(({ id, number }) => ({ id, number }));
    this.made = createUniver({
      darkMode: dark,
      locale: LOCALE,
      locales: { [LOCALE]: mergeLocales(WORDS) },
      presets: [
        UniverSheetsCorePreset({
          container: canvas,
          disableAutoFocus: true,
          workerURL: this.worker,
          toolbar: false,
          footer: false,
          menu: MENU,
          sheets: { enableFillHandle: canEdit },
        }),
      ],
    });
    const { univer, univerAPI: api } = this.made;
    const workbook = api.createWorkbook(workbookData(snapshot));
    const injector = univer.__getInjector();
    this.commands = injector.get(ICommandService);
    this.context = injector.get(IContextService);
    this.interceptor = injector.get(SheetInterceptorService);
    this.history = injector.get(IUndoRedoService);
    this.names = injector.get(IDefinedNamesService);
    this.control = new SheetControl(api, this.commands, this.history, snapshot.defaultFont);
    this.listNames(namesOf(snapshot.names, snapshot.sheets));
    // The names of a workbook come from its file. A new one would not be saved.
    this.commands.beforeCommandExecuted(({ id }) => {
      if (id === InsertDefinedNameCommand.id) throw new CustomCommandExecutionError(id);
    });
    this.commands.onMutationExecutedForCollab(({ id, params }, options) => {
      if (this.showing || options?.onlyLocal || options?.fromCollab) return;
      hand.changed(id, (params ?? {}) as Record<string, unknown>);
    });
    this.commands.onCommandExecuted(({ id, params }) => {
      if (id === SetSelectionsOperation.id) {
        const { subUnitId: sheet, selections } = params as Selections;
        const range = selections[0]?.range;
        if (range) hand.chose({ sheet, ...placeOf(range) });
      }
      if (id === SetScrollOperation.id || id === SetWorksheetActiveOperation.id) hand.scrolled();
      if (id !== SetScrollOperation.id) hand.acted();
    });
    const { Event } = api;
    this.steady = new Promise((steady) => {
      api.addEvent(Event.LifeCycleChanged, ({ stage }) => {
        if (stage === LifecycleStages.Rendered) {
          this.drawn(injector.get(IRenderManagerService));
          hand.scrolled();
        }
        if (stage === LifecycleStages.Steady) steady();
      });
    });
    api.addEvent(Event.SheetZoomChanged, () => hand.scrolled());
    api.addEvent(Event.CellClicked, ({ worksheet, row, column }) =>
      hand.pressed(worksheet.getSheetId(), row, column),
    );
    api.addEvent(Event.CellHover, ({ worksheet, row, column }) =>
      hand.hovers(worksheet.getSheetId(), row, column),
    );
    api.addEvent(Event.SheetEditStarted, ({ worksheet, row, column }) =>
      hand.typing({ sheet: worksheet.getSheetId(), row, column }),
    );
    api.addEvent(Event.SheetEditEnded, () => hand.typing(null));
    if (!canEdit) workbook.setEditable(false);
    this.learnTables(snapshot.tables);
  }

  /** Lets the library know the tables, so that it works out the formulas over them. */
  learnTables(tables: readonly Table[]): void {
    const old = this.tables;
    const book = this.workbook?.getWorkbook();
    if (tables === old || !book || tables.length + old.length === 0) return;
    this.tables = tables;
    this.run(tableMutations(book, old, tables));
  }

  /** Lets the library know what the names mean now. With lines and sheets it lets them go along itself. */
  learnNames(names: readonly DefinedName[]): void {
    const known = this.names.getDefinedNameMap(WORKBOOK) ?? {};
    const now = namesOf(names, this.numbers);
    this.listNames(now);
    this.run(nameMutations(known, now));
  }

  /** The key that lists the names is there while there are some. */
  private listNames(names: object): void {
    this.canvas.toggleAttribute("data-names", Object.keys(names).length > 0);
  }

  /** The tables go along with lines that come or go. */
  followTables(change: Change): void {
    const book = this.workbook?.getWorkbook();
    if (book) this.learnTables(nameColumns(moveTables(this.tables, change), book));
  }

  private drawn(renders: IRenderManagerService): void {
    this.render = renders.getRenderUnitById(WORKBOOK) ?? undefined;
    // Nobody moves lines by their headers: the host has no such change.
    const moves = this.render?.with(HeaderMoveRenderController);
    moves?.interceptor.intercept(
      moves.interceptor.getInterceptPoints().HEADER_MOVE_PERMISSION_CHECK,
      { priority: 1, handler: () => false },
    );
  }

  get workbook() {
    return this.made.univerAPI.getActiveWorkbook();
  }

  sheet(id: string) {
    return this.workbook?.getSheetBySheetId(id) ?? undefined;
  }

  close(): void {
    this.made.univer.dispose();
    this.worker.terminate();
  }

  /** Resolves once the workbook is drawn and worked out. */
  async ready(): Promise<void> {
    if (this.made.univerAPI.getCurrentLifecycleStage() < LifecycleStages.Steady) await this.steady;
  }

  darken(dark: boolean): void {
    this.made.univerAPI.toggleDarkMode(dark);
  }

  /** Whether the grid takes the keyboard back when something else on the page has it. */
  takesFocus(takes: boolean): void {
    this.context.setContextValue(DISABLE_AUTO_FOCUS_KEY, !takes);
  }

  readOnly(): void {
    this.workbook?.setEditable(false);
  }

  /** What is being typed in a cell counts, as when another cell is chosen. */
  async stopTyping(): Promise<void> {
    await this.workbook?.endEditingAsync();
  }

  choose({ sheet, row, column }: Place): void {
    const target = sheet && this.sheet(sheet);
    if (!target) return;
    this.workbook?.setActiveSheet(target);
    if (row === undefined || column === undefined) return;
    if (row < target.getMaxRows() && column < target.getMaxColumns()) {
      target.getRange(row, column).activate();
    }
  }

  /** The look of a cell, by its number in the file where it has one. */
  look(sheet: string, row: number, column: number): CellChange {
    const range = this.sheet(sheet)?.getRange(row, column);
    const style = range?.getCellData()?.s;
    if (typeof style === "string" && /^\d+$/.test(style) && this.looks[Number(style)]) {
      return { row, column, style: Number(style) };
    }
    const look = fromUniver(range?.getCellStyleData("cell") ?? {});
    return Object.keys(look).length > 0 ? { row, column, look } : { row, column, style: null };
  }

  formula(sheet: string, row: number, column: number): string | null {
    const formula = this.sheet(sheet)?.getRange(row, column).getFormula();
    return formula?.replace(/^=/, "") || null;
  }

  /** Takes in the looks that a change numbers. Says no if the numbers of the file are other ones now. */
  learnLooks(change: Change): boolean {
    const learn = (number: number | null | undefined, look: Look | null | undefined) => {
      if (number == null) return true;
      const known = this.looks[number];
      if (known) return !look || JSON.stringify(known) === JSON.stringify(look);
      if (!look) return false;
      this.looks[number] = look;
      this.workbook?.getWorkbook().getStyles().addCustomStyle(String(number), toUniver(look));
      return true;
    };
    if (change.kind === "cells") return change.cells.every(({ style, look }) => learn(style, look));
    if (change.kind === "format" || change.kind === "columnStyle") {
      return learn(change.style, change.look);
    }
    return true;
  }

  get numberedLooks(): readonly (Look | undefined)[] {
    return this.looks;
  }

  private run(mutations: readonly Mutation[]): void {
    this.showing = true;
    try {
      for (const { id, params } of mutations) this.commands.syncExecuteCommand(id, params, REMOTE);
    } finally {
      this.showing = false;
    }
  }

  /**
   * Shows a change, except where one from here still waits for the host. The changes that come
   * with it say which names of sheets are free afterwards.
   */
  show(change: Change, waiting: readonly Change[] = [], together: readonly Change[] = []): void {
    if ("sheet" in change && !this.sheet(change.sheet)) return;
    switch (change.kind) {
      case "cells": {
        const matrix = this.sheet(change.sheet)?.getSheet().getCellMatrix().getMatrix() ?? {};
        for (const keeps of [false, true]) {
          const cells = change.cells.filter((cell) => keepsResult(cell, matrix) === keeps);
          // Told that this is only a look, the library works nothing out.
          const trigger = keeps ? SetStyleCommand.id : undefined;
          if (cells.length > 0) this.showCells({ ...change, cells }, waiting, trigger);
        }
        break;
      }
      case "clear":
      case "columnStyle":
      case "format":
        this.showCells(change, waiting);
        break;
      case "rows":
      case "columns":
        this.showLines(change.kind, change.sheet, change.at, change.count);
        break;
      case "addSheet":
        this.freeName(change.name, change.id, together);
        this.addSheet(change);
        break;
      case "renameSheet":
        this.freeName(change.name, change.sheet, together);
        this.renameSheet(change.sheet, change.name);
        break;
      case "removeSheet":
        this.removeSheet(change.sheet);
        break;
      case "size":
        this.showSizes(change);
        break;
      case "merges":
        this.showMerges(change);
        break;
      case "hidden":
        this.showHidden(change, waiting);
        break;
      case "freeze":
        if (!waiting.some((own) => own.kind === "freeze" && own.sheet === change.sheet)) {
          this.freeze(change.sheet, change);
        }
        break;
    }
  }

  private showCells(change: CellUpdate, waiting: readonly Change[], trigger?: string): void {
    const { sheet } = change;
    const target = this.sheet(sheet)?.getSheet();
    const styles = this.workbook?.getWorkbook().getStyles();
    if (!target || !styles) return;
    let style: string | null = null;
    if ("look" in change && change.look) {
      style = change.style?.toString() ?? styles.setValue(toUniver(change.look)) ?? null;
    }
    if (change.kind === "columnStyle") target.setColumnStyle(change.column, style);
    else if (change.kind === "format" && wholeColumns(change)) {
      const [, left, , right] = change.range;
      for (let column = left; column <= right; column++) target.setColumnStyle(column, style);
    }
    const cellValue = cellPatch(change, waiting, target.getCellMatrix().getMatrix(), style);
    const place = { unitId: WORKBOOK, subUnitId: sheet };
    const params = { ...place, cellValue, isOverrideStyle: true, trigger };
    this.run([{ id: SetRangeValuesMutation.id, params }]);
  }

  /** Runs a mutation as its command would, with what other parts of the library do about it. */
  private runWith(command: string, params: object, mutation: Mutation, skip?: string): void {
    const around = this.interceptor.onCommandExecute({ id: command, params });
    const others = (mutations: readonly Mutation[] = []) =>
      mutations.filter(({ id }) => id !== skip);
    this.run([...others(around.preRedos), mutation, ...others(around.redos)]);
  }

  private showLines(kind: Line, sheet: string, at: number, count: number): void {
    const worksheet = this.sheet(sheet);
    if (!worksheet) return;
    const last = at + Math.abs(count) - 1;
    const range =
      kind === "rows"
        ? {
            startRow: at,
            endRow: last,
            startColumn: 0,
            endColumn: Math.max(worksheet.getMaxColumns() - 1, 0),
            rangeType: RANGE_TYPE.ROW,
          }
        : {
            startRow: 0,
            endRow: Math.max(worksheet.getMaxRows() - 1, 0),
            startColumn: at,
            endColumn: last,
            rangeType: RANGE_TYPE.COLUMN,
          };
    const names = LINES[kind];
    const target = { unitId: WORKBOOK, subUnitId: sheet, range };
    // The library moves the frozen lines of whichever sheet is on the screen.
    const frozen = this.frozenIn(sheet);
    const shown = this.workbook?.getActiveSheet().getSheetId() ?? sheet;
    const shownFrozen = this.frozenIn(shown);
    this.runWith(
      count > 0 ? names.insertCommand : names.removeCommand,
      { ...target, direction: names.direction },
      { id: count > 0 ? names.insert : names.remove, params: target },
      SetFrozenMutation.id,
    );
    if (isFrozen(frozen)) this.freeze(sheet, moveFrozen(frozen, kind, at, count));
    if (shown !== sheet && isFrozen(shownFrozen)) this.freeze(shown, shownFrozen);
    this.history.clearUndoRedo(WORKBOOK);
    this.followLines(kind, sheet, at, count);
  }

  /** Keeps the same cells selected while lines before them come or go. */
  private followLines(kind: Line, sheet: string, at: number, count: number): void {
    const worksheet = this.workbook?.getActiveSheet();
    const range = worksheet?.getActiveRange();
    if (!worksheet || !range || worksheet.getSheetId() !== sheet) return;
    const [oldRow, oldColumn] = [range.getRow(), range.getColumn()];
    const moved = (line: number) => moveLine(line, at, count) ?? at;
    const row = kind === "rows" ? moved(oldRow) : oldRow;
    const column = kind === "columns" ? moved(oldColumn) : oldColumn;
    if (row === oldRow && column === oldColumn) return;
    worksheet.getRange(row, column, range.getHeight(), range.getWidth()).activate();
  }

  private frozenIn(sheet: string): Frozen {
    const freeze = this.sheet(sheet)?.getFreeze();
    return freeze ? frozenOf(freeze) : NOTHING_FROZEN;
  }

  private freeze(sheet: string, frozen: Frozen): void {
    const place = { unitId: WORKBOOK, subUnitId: sheet, resetScroll: false };
    this.run([{ id: SetFrozenMutation.id, params: { ...place, ...univerFreeze(frozen) } }]);
  }

  /**
   * One save by another program can swap two names. The library redirects formulas on each
   * rename. Keep each name unique throughout the swap.
   */
  private freeName(name: string, taker: string, together: readonly Change[]): void {
    const holder = this.workbook?.getSheetByName(name)?.getSheetId();
    const leaves = together.some(
      ({ kind, ...change }) =>
        (kind === "renameSheet" || kind === "removeSheet") &&
        "sheet" in change &&
        change.sheet === holder,
    );
    if (!holder || holder === taker || !leaves) return;
    let number = 0;
    while (this.workbook?.getSheetByName(`_swap${number}`)) number++;
    this.renameSheet(holder, `_swap${number}`);
  }

  private renameSheet(sheet: string, name: string): void {
    const oldName = this.sheet(sheet)?.getSheetName();
    const params = { unitId: WORKBOOK, subUnitId: sheet, name, oldName };
    this.runWith(SetWorksheetNameCommand.id, params, { id: SetWorksheetNameMutation.id, params });
  }

  private removeSheet(sheet: string): void {
    const subUnitName = this.sheet(sheet)?.getSheetName();
    const params = { unitId: WORKBOOK, subUnitId: sheet };
    this.runWith(RemoveSheetCommand.id, params, {
      id: RemoveSheetMutation.id,
      params: { ...params, subUnitName },
    });
  }

  private addSheet({ id, name, index }: Extract<Change, { kind: "addSheet" }>): void {
    const count = this.workbook?.getNumSheets() ?? 0;
    const sheet = mergeWorksheetSnapshotWithDefault({
      id,
      name,
      defaultStyle: "normal",
      rowCount: MIN_ROWS,
      columnCount: MIN_COLUMNS,
      cellData: {},
    });
    const params = { unitId: WORKBOOK, index: Math.min(index ?? count, count), sheet };
    this.run([{ id: InsertSheetMutation.id, params }]);
  }

  private showMerges({ sheet, add = [], remove = [] }: Extract<Change, { kind: "merges" }>): void {
    const mutation = (id: string, merges: typeof add) =>
      merges.length > 0
        ? [{ id, params: { unitId: WORKBOOK, subUnitId: sheet, ranges: merges.map(mergeRange) } }]
        : [];
    this.run([
      ...mutation(AddWorksheetMergeMutation.id, add),
      ...mutation(RemoveWorksheetMergeMutation.id, remove),
    ]);
  }

  private showHidden(
    change: Extract<Change, { kind: "hidden" }>,
    waiting: readonly Change[],
  ): void {
    const { sheet } = change;
    for (const kind of ["rows", "columns"] as const) {
      const lines = Object.entries(change[kind] ?? {}).filter(
        ([line]) => !waiting.some((own) => hides(own, sheet, kind, Number(line))),
      );
      for (const hide of [true, false]) {
        const ranges = lines.flatMap(([line, hidden]) =>
          hidden === hide ? [lineRange(kind, Number(line))] : [],
        );
        if (ranges.length === 0) continue;
        const id = hide ? LINES[kind].hide : LINES[kind].show;
        this.run([{ id, params: { unitId: WORKBOOK, subUnitId: sheet, ranges } }]);
      }
    }
  }

  private showSizes(change: Extract<Change, { kind: "size" }>): void {
    const sheet = this.sheet(change.sheet);
    if (!sheet) return;
    const unit = { unitId: WORKBOOK, subUnitId: change.sheet };
    const usual = sheet.getSheet().getConfig().defaultColumnWidth;
    for (const [column, width] of Object.entries(change.widths ?? {})) {
      const ranges = [lineRange("columns", Number(column))];
      const colWidth = width === null ? usual : pixelWidth(width);
      this.run([{ id: SetWorksheetColWidthMutation.id, params: { ...unit, ranges, colWidth } }]);
    }
    const endColumn = Math.max(sheet.getMaxColumns() - 1, 0);
    for (const [row, height] of Object.entries(change.heights ?? {})) {
      const rows = { ...unit, ranges: [{ ...lineRange("rows", Number(row)), endColumn }] };
      const autoHeightInfo = height === null ? BooleanNumber.TRUE : BooleanNumber.FALSE;
      const fits = {
        id: SetWorksheetRowIsAutoHeightMutation.id,
        params: { ...rows, autoHeightInfo },
      };
      if (height === null) {
        this.run([fits]);
        this.run(this.interceptor.generateMutationsOfAutoHeight(rows).redos);
      } else {
        const rowHeight = height * PIXELS_PER_POINT;
        this.run([{ id: SetWorksheetRowHeightMutation.id, params: { ...rows, rowHeight } }, fits]);
      }
    }
  }
}

interface Selections {
  subUnitId: string;
  selections: { range: IRange }[];
}

function placeOf({ startRow, startColumn, endRow, endColumn }: IRange) {
  return { row: startRow, column: startColumn, endRow, endColumn };
}
