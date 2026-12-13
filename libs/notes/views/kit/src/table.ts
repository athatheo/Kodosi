import { say } from "@notes/words";
import { button, composingKey, icon, label, make } from "./dom";

export interface TableModel {
  headers: string[];
  rows: string[][];
}

const SEPARATOR = /^\s*\|(?:\s*:?-{2,}:?\s*\|)+\s*$/;

function splitCells(raw: string): string[] {
  let trimmed = raw.trim();
  if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
  if (trimmed.endsWith("|") && !isEscaped(trimmed, trimmed.length - 1)) {
    trimmed = trimmed.slice(0, -1);
  }
  const cells: string[] = [];
  let cur = "";
  for (let i = 0; i < trimmed.length; i += 1) {
    const ch = trimmed[i] ?? "";
    if (ch === "\\" && i + 1 < trimmed.length) {
      const next = trimmed[i + 1] ?? "";
      if (next === "|" || next === "\\") {
        cur += next;
        i += 1;
        continue;
      }
    }
    if (ch === "|") {
      cells.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  cells.push(cur.trim());
  return cells;
}

function isEscaped(str: string, index: number): boolean {
  let backslashes = 0;
  for (let i = index - 1; i >= 0 && str[i] === "\\"; i -= 1) backslashes += 1;
  return backslashes % 2 === 1;
}

export function parseTable(rawLines: readonly string[]): TableModel {
  const headers = splitCells(rawLines[0] ?? "| | |");
  const cols = Math.max(2, headers.length);
  while (headers.length < cols) headers.push("");
  const start = rawLines[1] && SEPARATOR.test(rawLines[1]) ? 2 : 1;
  const rows: string[][] = [];
  for (let i = start; i < rawLines.length; i += 1) {
    const cells = splitCells(rawLines[i] ?? "");
    while (cells.length < cols) cells.push("");
    rows.push(cells.slice(0, cols));
  }
  if (!rows.length) rows.push(Array.from({ length: cols }, () => ""));
  return { headers: headers.slice(0, cols), rows };
}

function escapeCell(value: string): string {
  return value.replaceAll("\n", " ").replaceAll("\\", "\\\\").replaceAll("|", "\\|").trim();
}

export function printTable(model: TableModel): string[] {
  const cols = Math.max(1, model.headers.length);
  const pad = (cells: readonly string[]) =>
    Array.from({ length: cols }, (_, i) => escapeCell(cells[i] ?? ""));
  const headerLine = `| ${pad(model.headers).join(" | ")} |`;
  const sepLine = `| ${Array.from({ length: cols }, () => "---").join(" | ")} |`;
  const rowLines = model.rows.map((row) => `| ${pad(row).join(" | ")} |`);
  return [headerLine, sepLine, ...rowLines];
}

export function defaultTableLines(): string[] {
  return printTable({
    headers: ["", "", ""],
    rows: [
      ["", "", ""],
      ["", "", ""],
    ],
  });
}

export interface TableHooks {
  onChange(lines: string[]): void;
  onRemove(): void;
  onExit(direction: -1 | 1): void;
}

export function renderTableBlock(
  rawLines: readonly string[],
  editable: boolean,
  hooks: TableHooks,
): HTMLElement {
  const model = parseTable(rawLines);
  const wrap = make("div", "table-wrap");
  wrap.dataset.kind = "table-block";

  const scroll = make("div", "table-scroll");
  const table = document.createElement("table");
  table.className = "md-table";

  const emit = () => hooks.onChange(printTable(model));

  const focusCell = (r: number, c: number) => {
    requestAnimationFrame(() => {
      const target = table.querySelector<HTMLElement>(`[data-r="${r}"][data-c="${c}"]`);
      target?.focus();
    });
  };

  const makeCell = (
    tag: "th" | "td",
    r: number,
    c: number,
    value: string,
  ): HTMLTableCellElement => {
    const cell = document.createElement(tag);
    cell.dataset.r = String(r);
    cell.dataset.c = String(c);
    cell.textContent = value;
    if (editable) {
      cell.contentEditable = "plaintext-only";
      cell.addEventListener("input", () => {
        const text = (cell.textContent ?? "").replaceAll("\n", " ");
        if (r === -1) model.headers[c] = text;
        else {
          const row = model.rows[r];
          if (row) row[c] = text;
        }
        emit();
      });
      cell.addEventListener("keydown", (event) => {
        if (composingKey(event)) return;
        const cols = model.headers.length;
        const totalRows = model.rows.length;
        if (event.key === "Tab") {
          event.preventDefault();
          const flat = (r + 1) * cols + c + (event.shiftKey ? -1 : 1);
          const maxFlat = (totalRows + 1) * cols;
          if (flat < 0) {
            hooks.onExit(-1);
          } else if (flat >= maxFlat) {
            model.rows.push(Array.from({ length: cols }, () => ""));
            emit();
            rebuild();
            focusCell(totalRows, 0);
          } else {
            const nextR = Math.floor(flat / cols) - 1;
            const nextC = flat % cols;
            focusCell(nextR, nextC);
          }
        } else if (event.key === "Enter" && !event.shiftKey) {
          event.preventDefault();
          if (r + 1 < totalRows) {
            focusCell(r + 1, c);
          } else {
            model.rows.push(Array.from({ length: cols }, () => ""));
            emit();
            rebuild();
            focusCell(totalRows, c);
          }
        } else if (event.key === "ArrowUp" && r === -1) {
          event.preventDefault();
          hooks.onExit(-1);
        } else if (event.key === "ArrowDown" && r === totalRows - 1) {
          event.preventDefault();
          hooks.onExit(1);
        }
      });
    }
    return cell;
  };

  const rebuild = () => {
    const thead = document.createElement("thead");
    const headRow = document.createElement("tr");
    model.headers.forEach((h, c) => headRow.append(makeCell("th", -1, c, h)));
    thead.append(headRow);

    const tbody = document.createElement("tbody");
    model.rows.forEach((row, r) => {
      const tr = document.createElement("tr");
      row.forEach((val, c) => tr.append(makeCell("td", r, c, val)));
      tbody.append(tr);
    });
    table.replaceChildren(thead, tbody);
  };

  rebuild();
  scroll.append(table);
  wrap.append(scroll);

  if (editable) {
    const actions = make("div", "table-actions");
    const addRow = button("table-btn");
    addRow.append(icon("plus"), make("span", "", say("Row")));
    label(addRow, say("Add row"));
    addRow.addEventListener("click", () => {
      model.rows.push(Array.from({ length: model.headers.length }, () => ""));
      emit();
      rebuild();
      focusCell(model.rows.length - 1, 0);
    });

    const addCol = button("table-btn");
    addCol.append(icon("plus"), make("span", "", say("Column")));
    label(addCol, say("Add column"));
    addCol.addEventListener("click", () => {
      model.headers.push("");
      for (const row of model.rows) row.push("");
      emit();
      rebuild();
      focusCell(-1, model.headers.length - 1);
    });

    const delRow = button("table-btn subtle");
    delRow.textContent = "− " + say("Row");
    label(delRow, say("Remove last row"));
    delRow.addEventListener("click", () => {
      if (model.rows.length > 1) {
        model.rows.pop();
        emit();
        rebuild();
      }
    });

    const delCol = button("table-btn subtle");
    delCol.textContent = "− " + say("Column");
    label(delCol, say("Remove last column"));
    delCol.addEventListener("click", () => {
      if (model.headers.length > 1) {
        model.headers.pop();
        for (const row of model.rows) row.pop();
        emit();
        rebuild();
      }
    });

    const removeBtn = button("table-btn danger");
    removeBtn.append(icon("trash"));
    label(removeBtn, say("Remove table"));
    removeBtn.addEventListener("click", () => hooks.onRemove());

    actions.append(addRow, addCol, delRow, delCol, removeBtn);
    wrap.append(actions);
  }

  return wrap;
}
