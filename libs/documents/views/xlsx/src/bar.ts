import {
  Bar,
  type Choice,
  closePopover,
  colourRow,
  fieldPanel,
  fontRow,
  footOf,
  gap,
  keyOf,
  keys,
  type MenuEntry,
  menuKey,
  openPanel,
  type PanelRow,
  panelKey,
  panelOf,
  pickerOf,
  readOnly,
  rule,
  type Swatch,
  segmentsOf,
  sizeStepper,
  swatchesOf,
  wellOf,
} from "@documents/bar";
import { say } from "@documents/words";
import {
  ALargeSmall,
  AlignVerticalJustifyCenter,
  AlignVerticalJustifyEnd,
  AlignVerticalJustifyStart,
  Ban,
  Bold,
  type IconNode,
  Italic,
  Paintbrush,
  PencilLine,
  Plus,
  Redo2,
  RemoveFormatting,
  Sigma,
  Strikethrough,
  TableCellsMerge,
  TableCellsSplit,
  TextAlignCenter,
  TextAlignEnd,
  TextAlignStart,
  TextWrap,
  Trash,
  Underline,
  Undo2,
} from "lucide";
import type { Align, CellLook, MarkName, SheetControl, SheetName, Vertical } from "./control";

const SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72];
const FORMATS: readonly { label: string; pattern: string; hint: string }[] = [
  { label: say("General"), pattern: "", hint: "1234.5" },
  { label: say("Number"), pattern: "#,##0.00", hint: "1,234.50" },
  { label: say("Whole number"), pattern: "#,##0", hint: "1,235" },
  { label: say("Percent"), pattern: "0.00%", hint: "12.34%" },
  { label: say("Dollars"), pattern: "$#,##0.00", hint: "$1,234.50" },
  { label: say("Euros"), pattern: '#,##0.00 "€"', hint: "1,234.50 €" },
  { label: say("Date"), pattern: "yyyy-mm-dd", hint: "2026-11-02" },
  { label: say("Time"), pattern: "hh:mm", hint: "13:45" },
  { label: say("Scientific"), pattern: "0.00E+00", hint: "1.23E+03" },
  { label: say("Text"), pattern: "@", hint: "abc" },
];
const FUNCTIONS: readonly { label: string; name: string }[] = [
  { label: say("Sum"), name: "SUM" },
  { label: say("Average"), name: "AVERAGE" },
  { label: say("Count"), name: "COUNT" },
  { label: say("Largest"), name: "MAX" },
  { label: say("Smallest"), name: "MIN" },
];
const FILLS: readonly Swatch[] = [
  { value: null, label: say("No fill"), icon: Ban },
  { value: "#FFFF00", label: say("Yellow") },
  { value: "#FFF2CC", label: say("Light yellow") },
  { value: "#E2EFDA", label: say("Light green") },
  { value: "#DDEBF7", label: say("Light blue") },
  { value: "#FCE4D6", label: say("Light orange") },
  { value: "#D9D2E9", label: say("Light purple") },
  { value: "#EDEDED", label: say("Light gray") },
];
const ALIGNS: readonly Choice<Align>[] = [
  { value: "left", label: say("Align left"), icon: TextAlignStart },
  { value: "center", label: say("Center"), icon: TextAlignCenter },
  { value: "right", label: say("Align right"), icon: TextAlignEnd },
];
const VERTICALS: readonly Choice<Vertical>[] = [
  { value: "top", label: say("Top"), icon: AlignVerticalJustifyStart },
  { value: "center", label: say("Middle"), icon: AlignVerticalJustifyCenter },
  { value: "bottom", label: say("Bottom"), icon: AlignVerticalJustifyEnd },
];
const MARKS: readonly { name: MarkName; label: string; icon: IconNode; key?: string }[] = [
  { name: "bold", label: say("Bold"), icon: Bold, key: keys("B") },
  { name: "italic", label: say("Italic"), icon: Italic, key: keys("I") },
  { name: "underline", label: say("Underline"), icon: Underline, key: keys("U") },
  { name: "strike", label: say("Strikethrough"), icon: Strikethrough },
];

function formatName(pattern: string): string {
  return FORMATS.find((format) => format.pattern === pattern)?.label ?? say("Custom");
}

export class XlsxBar {
  private readonly bar = new Bar(say("Format"));
  private refresh: (() => void) | undefined;
  private pending = 0;
  private readonly status: HTMLElement;

  constructor(status: HTMLElement) {
    this.status = status;
  }

  get element(): HTMLElement {
    return this.bar.element;
  }

  show(control: SheetControl, canEdit: boolean): void {
    const sheets = this.sheetPicker(control, canEdit);
    if (!canEdit) {
      this.refresh = sheets.refresh;
      this.bar.show(readOnly(), gap(), sheets.element, this.status);
      return;
    }
    const undo = keyOf({
      label: say("Undo"),
      icon: Undo2,
      shortcut: keys("Z"),
      press: () => control.undo(),
    });
    const redo = keyOf({
      label: say("Redo"),
      icon: Redo2,
      shortcut: keys("Z", { shift: true }),
      fits: "narrow",
      press: () => control.redo(),
    });
    const format = this.formatPicker(control, "mid");
    const size = this.sizeStepper(control, "wide");
    const marks = wellOf(
      say("Font style"),
      MARKS.map((mark) => ({
        label: mark.label,
        icon: mark.icon,
        ...(mark.key ? { shortcut: mark.key } : {}),
        press: () => control.toggle(mark.name),
      })),
    );
    const align = segmentsOf(say("Alignment"), ALIGNS, (value) => control.setAlign(value), "wide");
    const text = panelKey({
      label: say("Text"),
      icon: ALargeSmall,
      build: () => this.textPanel(control),
    });
    const copy = keyOf({
      label: say("Copy formatting"),
      icon: Paintbrush,
      fits: "wide",
      press: () => control.copyLook(),
    });
    const merge = menuKey({
      label: say("Merge"),
      icon: TableCellsMerge,
      fits: "mid",
      entries: () => {
        const merged = control.look()?.merged ?? false;
        return [
          {
            label: say("Merge and center"),
            icon: TableCellsMerge,
            run: () => {
              control.merge("all");
              control.setAlign("center");
            },
          },
          { label: say("Merge across"), run: () => control.merge("rows") },
          { label: say("Merge down"), run: () => control.merge("columns") },
          { label: say("Merge cells"), run: () => control.merge("all") },
          "separator",
          {
            label: say("Unmerge"),
            icon: TableCellsSplit,
            disabled: !merged,
            run: () => control.unmerge(),
          },
        ];
      },
    });
    const functions = menuKey({
      label: say("Functions"),
      icon: Sigma,
      fits: "narrow",
      entries: () => {
        const ready = control.canInsertFunction();
        return FUNCTIONS.map((entry) => ({
          label: entry.label,
          hint: entry.name,
          disabled: !ready,
          run: () => control.insertFunction(entry.name),
        }));
      },
    });
    this.refresh = () => {
      const look = control.look();
      undo.show({ enabled: control.canUndo() });
      redo.show({ enabled: control.canRedo() });
      format.refresh(look);
      size.refresh(look);
      marks.show(MARKS.map((mark) => ({ active: look?.[mark.name] ?? false })));
      align.show(look?.align ?? null);
      sheets.refresh();
    };
    this.bar.show(
      undo.element,
      redo.element,
      rule(),
      format.element,
      size.element,
      marks.element,
      align.element,
      text.element,
      copy.element,
      rule("mid"),
      merge.element,
      functions.element,
      gap(),
      sheets.element,
      this.status,
    );
    this.refresh();
  }

  update(): void {
    if (this.pending || !this.refresh) return;
    this.pending = requestAnimationFrame(() => {
      this.pending = 0;
      this.refresh?.();
    });
  }

  private formatPicker(control: SheetControl, fits?: "mid") {
    const picker = pickerOf({
      label: say("Number format"),
      width: 118,
      ...(fits ? { fits } : {}),
      entries: () => {
        const current = control.look()?.numberFormat ?? "";
        return FORMATS.map((format) => ({
          label: format.label,
          hint: format.hint,
          checked: format.pattern === current,
          run: () => {
            control.setNumberFormat(format.pattern);
            refresh(control.look());
          },
        }));
      },
    });
    const refresh = (look: CellLook | null) => picker.show(formatName(look?.numberFormat ?? ""));
    refresh(control.look());
    return { element: picker.element, refresh };
  }

  private sizeStepper(control: SheetControl, fits?: "wide") {
    const size = (look: CellLook | null) => look?.size ?? control.defaultFont.size;
    const stepper = sizeStepper(
      SIZES,
      () => size(control.look()),
      (points) => control.setSize(points),
      fits,
    );
    return {
      element: stepper.element,
      refresh: (look: CellLook | null) => stepper.show(size(look)),
    };
  }

  private sheetPicker(control: SheetControl, canEdit: boolean) {
    const picker = pickerOf({
      label: say("Sheet"),
      width: 132,
      entries: () => {
        const sheets = control.sheets();
        const entries: MenuEntry[] = sheets.map((sheet) => ({
          label: sheet.name,
          checked: sheet.active,
          run: () => control.showSheet(sheet.id),
        }));
        const active = sheets.find((sheet) => sheet.active);
        if (!canEdit || !active) return entries;
        return [
          ...entries,
          "separator",
          { label: say("Add sheet"), icon: Plus, run: () => control.addSheet() },
          {
            label: say("Rename sheet…"),
            icon: PencilLine,
            run: () => openPanel(picker.element, this.renamePanel(control, active)),
          },
          {
            label: say("Delete sheet…"),
            icon: Trash,
            disabled: sheets.length < 2,
            run: () => openPanel(picker.element, this.deletePanel(control, active)),
          },
        ];
      },
    });
    const refresh = () =>
      picker.show(control.sheets().find((sheet) => sheet.active)?.name ?? say("Sheet"));
    refresh();
    return { element: picker.element, refresh };
  }

  private renamePanel(control: SheetControl, target: SheetName): HTMLElement {
    return fieldPanel(say("Name"), target.name, (name) => {
      const upper = name.toUpperCase();
      if (
        !name ||
        name.length > 31 ||
        name.startsWith("'") ||
        name.endsWith("'") ||
        upper === "HISTORY" ||
        /[\p{Cc}:\\/?*[\]]/u.test(name)
      ) {
        return say("Choose a valid sheet name of up to 31 characters.");
      }
      if (control.sheets().some((s) => s.id !== target.id && s.name.toUpperCase() === upper)) {
        return say("Another sheet already has that name.");
      }
      control.renameSheet(target, name);
      closePopover();
      this.update();
      return undefined;
    });
  }

  private deletePanel(control: SheetControl, target: SheetName): HTMLElement {
    const line = document.createElement("span");
    line.textContent = say("This deletes {name} and its cells. Undo brings them back.", {
      name: target.name,
    });
    return panelOf(
      [[say("Delete"), line]],
      footOf([
        { label: say("Delete sheet"), icon: Trash, press: () => control.removeSheet(target) },
      ]),
    );
  }

  private textPanel(control: SheetControl): HTMLElement {
    const look = control.look();
    const rows: PanelRow[] = [];
    rows.push(
      fontRow(
        () => control.look()?.font ?? control.defaultFont.name,
        (font) => control.setFont(font),
      ),
    );
    const wide = this.bar.shows("wide");
    if (!wide) rows.push([say("Size"), this.sizeStepper(control).element]);
    rows.push(colourRow(look?.color ?? null, (color) => control.setColor(color)));
    rows.push([
      say("Fill"),
      swatchesOf(say("Fill"), FILLS, look?.fill ?? null, (fill) => control.setFill(fill)),
    ]);
    if (!wide) {
      const align = segmentsOf(say("Alignment"), ALIGNS, (value) => {
        control.setAlign(value);
        align.show(value);
      });
      align.show(look?.align ?? null);
      rows.push([say("Across"), align.element]);
    }
    const vertical = segmentsOf(say("Vertical"), VERTICALS, (value) => {
      control.setVertical(value);
      vertical.show(value);
    });
    vertical.show(look?.vertical ?? "bottom");
    rows.push([say("Down"), vertical.element]);
    const wrap = wellOf(say("Wrap"), [
      {
        label: say("Wrap text"),
        icon: TextWrap,
        press: () => {
          const on = !(control.look()?.wrap ?? false);
          control.setWrap(on);
          wrap.show([{ active: on }]);
        },
      },
    ]);
    wrap.show([{ active: look?.wrap ?? false }]);
    rows.push([say("Wrap"), wrap.element]);
    if (!this.bar.shows("mid")) rows.push([say("Format"), this.formatPicker(control).element]);
    return panelOf(
      rows,
      footOf([
        { label: say("Copy formatting"), icon: Paintbrush, press: () => control.copyLook() },
        {
          label: say("Clear formatting"),
          icon: RemoveFormatting,
          press: () => control.clearLook(),
        },
      ]),
    );
  }
}
