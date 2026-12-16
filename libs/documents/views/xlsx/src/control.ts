import {
  AddWorksheetMergeAllCommand,
  AddWorksheetMergeHorizontalCommand,
  AddWorksheetMergeVerticalCommand,
  ClearSelectionFormatCommand,
  RemoveWorksheetMergeCommand,
  SetNumfmtCommand,
  SetOnceFormatPainterCommand,
  SetStyleCommand,
} from "@univerjs/preset-sheets-core";
import {
  BooleanNumber,
  type createUniver,
  type ICommandService,
  type IStyleData,
  type IUndoRedoService,
  WrapStrategy,
} from "@univerjs/presets";
import type { Snapshot } from "./change";
import { ALIGN_TO_UNIVER, alignment, VERTICAL_TO_UNIVER } from "./look";

type Api = ReturnType<typeof createUniver>["univerAPI"];
type Sheet = ReturnType<NonNullable<ReturnType<Api["getActiveWorkbook"]>>["getActiveSheet"]>;

export type Align = keyof typeof ALIGN_TO_UNIVER;
export type Vertical = keyof typeof VERTICAL_TO_UNIVER;
export type MarkName = "bold" | "italic" | "underline" | "strike";
type Merge = "all" | "rows" | "columns";

export interface CellLook {
  bold: boolean;
  italic: boolean;
  underline: boolean;
  strike: boolean;
  size: number;
  font: string;
  color: string | null;
  fill: string | null;
  align: Align | null;
  vertical: Vertical | null;
  wrap: boolean;
  numberFormat: string;
  merged: boolean;
}

export interface SheetName {
  id: string;
  name: string;
  active: boolean;
}

const MERGES: Record<Merge, string> = {
  all: AddWorksheetMergeAllCommand.id,
  rows: AddWorksheetMergeHorizontalCommand.id,
  columns: AddWorksheetMergeVerticalCommand.id,
};
const MARK_STYLES: Record<MarkName, keyof IStyleData> = {
  bold: "bl",
  italic: "it",
  underline: "ul",
  strike: "st",
};

export class SheetControl {
  private readonly api: Api;
  private readonly commands: ICommandService;
  private readonly history: IUndoRedoService;
  readonly defaultFont: Snapshot["defaultFont"];

  constructor(
    api: Api,
    commands: ICommandService,
    history: IUndoRedoService,
    defaultFont: Snapshot["defaultFont"],
  ) {
    this.api = api;
    this.commands = commands;
    this.history = history;
    this.defaultFont = defaultFont;
  }

  private sheet(): Sheet | undefined {
    return this.api.getActiveWorkbook()?.getActiveSheet();
  }

  private ranges() {
    return this.sheet()?.getSelection()?.getActiveRangeList() ?? [];
  }

  look(): CellLook | null {
    const range = this.api.getActiveWorkbook()?.getActiveRange();
    if (!range) return null;
    const style = range.getCellStyleData() ?? {};
    return {
      bold: style.bl === BooleanNumber.TRUE,
      italic: style.it === BooleanNumber.TRUE,
      underline: style.ul?.s === BooleanNumber.TRUE,
      strike: style.st?.s === BooleanNumber.TRUE,
      size: style.fs ?? this.defaultFont.size,
      font: style.ff ?? this.defaultFont.name,
      color: style.cl?.rgb ?? null,
      fill: style.bg?.rgb ?? null,
      align: alignment(ALIGN_TO_UNIVER, style.ht),
      vertical: alignment(VERTICAL_TO_UNIVER, style.vt),
      wrap: style.tb === WrapStrategy.WRAP,
      numberFormat: style.n?.pattern ?? "",
      merged: range.isMerged(),
    };
  }

  canUndo(): boolean {
    const unit = this.api.getActiveWorkbook()?.getId();
    return unit !== undefined && this.history.getUndoRedoStatus(unit).undos > 0;
  }

  canRedo(): boolean {
    const unit = this.api.getActiveWorkbook()?.getId();
    return unit !== undefined && this.history.getUndoRedoStatus(unit).redos > 0;
  }

  undo(): void {
    void this.api.undo();
  }

  redo(): void {
    void this.api.redo();
  }

  private setStyle(type: keyof IStyleData, value: unknown): void {
    this.commands.syncExecuteCommand(SetStyleCommand.id, { style: { type, value } });
  }

  toggle(mark: MarkName): void {
    const on = !this.look()?.[mark];
    const value = mark === "bold" || mark === "italic" ? Number(on) : { s: Number(on) };
    this.setStyle(MARK_STYLES[mark], value);
  }

  setSize(points: number): void {
    this.setStyle("fs", points);
  }

  setFont(font: string): void {
    this.setStyle("ff", font);
  }

  setColor(color: string | null): void {
    this.setStyle("cl", { rgb: color });
  }

  setFill(color: string | null): void {
    this.setStyle("bg", { rgb: color });
  }

  setAlign(align: Align): void {
    this.setStyle("ht", ALIGN_TO_UNIVER[align]);
  }

  setVertical(vertical: Vertical): void {
    this.setStyle("vt", VERTICAL_TO_UNIVER[vertical]);
  }

  setWrap(wrap: boolean): void {
    this.setStyle("tb", wrap ? WrapStrategy.WRAP : WrapStrategy.UNSPECIFIED);
  }

  setNumberFormat(pattern: string): void {
    const values = this.ranges().flatMap((range) => {
      const cells = [];
      for (let row = range.getRow(); row <= range.getLastRow(); row++) {
        for (let col = range.getColumn(); col <= range.getLastColumn(); col++) {
          cells.push({ row, col, ...(pattern ? { pattern } : {}) });
        }
      }
      return cells;
    });
    if (values.length > 0) this.commands.syncExecuteCommand(SetNumfmtCommand.id, { values });
  }

  merge(kind: Merge): void {
    void this.commands.executeCommand(MERGES[kind]);
  }

  unmerge(): void {
    void this.commands.executeCommand(RemoveWorksheetMergeCommand.id);
  }

  clearLook(): void {
    void this.commands.executeCommand(ClearSelectionFormatCommand.id);
  }

  copyLook(): void {
    void this.commands.executeCommand(SetOnceFormatPainterCommand.id);
  }

  private functionPlaces(): { row: number; column: number; source: string }[] {
    const sheet = this.sheet();
    const range = this.api.getActiveWorkbook()?.getActiveRange();
    if (!sheet || !range) return [];
    const [top, left] = [range.getRow(), range.getColumn()];
    const [bottom, right] = [range.getLastRow(), range.getLastColumn()];
    const a1 = (fromRow: number, fromColumn: number, toRow: number, toColumn: number) =>
      sheet
        .getRange(fromRow, fromColumn, toRow - fromRow + 1, toColumn - fromColumn + 1)
        .getA1Notation();
    if (bottom > top) {
      const places = [];
      for (let column = left; column <= right; column++) {
        places.push({ row: bottom + 1, column, source: a1(top, column, bottom, column) });
      }
      return places;
    }
    if (right > left) return [{ row: top, column: right + 1, source: a1(top, left, top, right) }];
    const isNumber = (row: number, column: number) =>
      row >= 0 && column >= 0 && typeof sheet.getRange(row, column).getRawValue() === "number";
    let first = top;
    while (isNumber(first - 1, left)) first--;
    if (first < top) return [{ row: top, column: left, source: a1(first, left, top - 1, left) }];
    let start = left;
    while (isNumber(top, start - 1)) start--;
    if (start < left) return [{ row: top, column: left, source: a1(top, start, top, left - 1) }];
    return [];
  }

  canInsertFunction(): boolean {
    return this.functionPlaces().length > 0;
  }

  insertFunction(name: string): void {
    const sheet = this.sheet();
    for (const place of this.functionPlaces()) {
      sheet?.getRange(place.row, place.column).setFormula(`=${name}(${place.source})`);
    }
  }

  sheets(): SheetName[] {
    const workbook = this.api.getActiveWorkbook();
    const active = workbook?.getActiveSheet().getSheetId();
    return (workbook?.getSheets() ?? []).map((sheet) => ({
      id: sheet.getSheetId(),
      name: sheet.getSheetName(),
      active: sheet.getSheetId() === active,
    }));
  }

  showSheet(id: string): void {
    this.api.getActiveWorkbook()?.setActiveSheet(id);
  }

  addSheet(): void {
    this.api.getActiveWorkbook()?.insertSheet(undefined, { sheet: { defaultStyle: "normal" } });
  }

  renameSheet(target: SheetName, name: string): void {
    const sheet = this.api.getActiveWorkbook()?.getSheetBySheetId(target.id);
    if (sheet?.getSheetName() === target.name) sheet.setName(name);
  }

  removeSheet(target: SheetName): void {
    const workbook = this.api.getActiveWorkbook();
    const sheet = workbook?.getSheetBySheetId(target.id);
    if (workbook && sheet?.getSheetName() === target.name && workbook.getNumSheets() > 1) {
      workbook.deleteSheet(sheet);
    }
  }
}
