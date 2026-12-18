use std::{collections::HashSet, time::Duration};

use document::{Guide, Ordered, Refused, guide_field as field, guide_op as op};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use crate::{
    calculate::calculated,
    formula::{MOST_ROWS, cell_name, grid_range, parse_cell},
    model::{Cell, CellChange, Change, Look, Model, Query, Sheet, Value},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Op {
    SetCell {
        sheet: String,
        cell: String,
        #[serde(default)]
        value: Option<Value>,
        #[serde(default)]
        formula: Option<String>,
    },
    SetRange {
        sheet: String,
        start: String,
        rows: Vec<Vec<Option<Value>>>,
    },
    ClearRange {
        sheet: String,
        range: String,
    },
    FormatRange {
        sheet: String,
        range: String,
        look: Look,
    },
    InsertRows {
        sheet: String,
        at: u32,
        count: u32,
    },
    DeleteRows {
        sheet: String,
        at: u32,
        count: u32,
    },
    InsertColumns {
        sheet: String,
        at: u32,
        count: u32,
    },
    DeleteColumns {
        sheet: String,
        at: u32,
        count: u32,
    },
    AddSheet {
        name: String,
    },
    RenameSheet {
        sheet: String,
        name: String,
    },
    RemoveSheet {
        sheet: String,
    },
}

pub(crate) fn guide() -> Guide {
    let sheet = || field("sheet", "sheet name", true, "The sheet");
    let lines = |does: &str| {
        vec![
            sheet(),
            field("at", "number", true, "The first line, from 0"),
            field("count", "number", true, does),
        ]
    };
    Guide {
        format: "xlsx".to_owned(),
        ops: vec![
            op(
                "setCell",
                "Sets a cell's value or formula",
                vec![
                    sheet(),
                    field("cell", "cell name", true, "Such as B2"),
                    field("value", "number, text or boolean", false, "Its value"),
                    field(
                        "formula",
                        "formula",
                        false,
                        "Its formula, such as =SUM(A1:A9)",
                    ),
                ],
            ),
            op(
                "setRange",
                "Sets the values of a block of cells",
                vec![
                    sheet(),
                    field("start", "cell name", true, "The top left cell"),
                    field("rows", "rows of values", true, "One list for each row"),
                ],
            ),
            op(
                "clearRange",
                "Empties cells",
                vec![sheet(), field("range", "range", true, "Such as A1:C9")],
            ),
            op(
                "formatRange",
                "Formats whole columns (B1:B1048576) or up to 1048576 individual cells per edit",
                vec![
                    sheet(),
                    field("range", "range", true, "Such as A1:C9"),
                    field(
                        "look",
                        "look",
                        true,
                        "Any of bold, italic, underline, strike, color, size, font, fill, numberFormat, align, vertical, wrap",
                    ),
                ],
            ),
            op("insertRows", "Adds rows", lines("How many")),
            op("deleteRows", "Removes rows", lines("How many")),
            op("insertColumns", "Adds columns", lines("How many")),
            op("deleteColumns", "Removes columns", lines("How many")),
            op(
                "addSheet",
                "Adds a sheet",
                vec![field("name", "text", true, "Its name")],
            ),
            op(
                "renameSheet",
                "Gives a sheet a new name",
                vec![sheet(), field("name", "text", true, "Its new name")],
            ),
            op("removeSheet", "Removes a sheet", vec![sheet()]),
        ],
    }
}

fn changed_tabs<'a>(change: &'a Change, tabs: &mut HashSet<&'a str>) {
    match change {
        Change::AddSheet { id, .. }
        | Change::RenameSheet { sheet: id, .. }
        | Change::RemoveSheet { sheet: id } => {
            tabs.insert(id);
        }
        Change::Group { changes } => {
            for change in changes {
                changed_tabs(change, tabs);
            }
        }
        _ => {}
    }
}

fn bad_name(name: &str) -> Refused {
    Refused::Invalid(format!("{name} is not a cell or a range"))
}

type Address<'a> = (&'a str, u32, u32);

#[derive(Default)]
pub(super) struct Targets<'a> {
    cells: HashSet<Address<'a>>,
    ranges: Vec<(&'a str, [u32; 4])>,
}

fn contains([top, left, bottom, right]: [u32; 4], row: u32, column: u32) -> bool {
    (top..=bottom).contains(&row) && (left..=right).contains(&column)
}

impl<'s> Targets<'s> {
    pub(super) fn add(&mut self, change: &'s Change) {
        match change {
            Change::Cells { sheet, cells } => self.cells.extend(
                cells
                    .iter()
                    .map(|cell| (sheet.as_str(), cell.row, cell.column)),
            ),
            Change::Clear { sheet, range } | Change::Format { sheet, range, .. } => {
                self.ranges.push((sheet, *range))
            }
            Change::ColumnStyle { sheet, column, .. } => self
                .ranges
                .push((sheet, [0, *column, MOST_ROWS - 1, *column])),
            Change::Merges { sheet, add, remove } => self.ranges.extend(
                add.iter()
                    .chain(remove)
                    .map(|range| (sheet.as_str(), *range)),
            ),
            _ => {}
        }
    }

    fn in_range<'a>(&self, sheet: &'a str, range: [u32; 4]) -> Option<Address<'a>> {
        let [top, left, bottom, right] = range;
        self.ranges
            .iter()
            .find_map(|&(id, [t, l, b, r])| {
                (id == sheet && t <= bottom && top <= b && l <= right && left <= r).then_some((
                    sheet,
                    t.max(top),
                    l.max(left),
                ))
            })
            .or_else(|| {
                self.cells
                    .iter()
                    .filter_map(|&(id, row, column)| {
                        (id == sheet && contains(range, row, column))
                            .then_some((sheet, row, column))
                    })
                    .min()
            })
    }

    pub(super) fn overlap<'a>(&self, change: &'a Change) -> Option<Address<'a>> {
        match change {
            Change::Cells { sheet, cells } => cells
                .iter()
                .map(|cell| (sheet.as_str(), cell.row, cell.column))
                .find(|&(id, row, column)| {
                    self.cells.contains(&(id, row, column))
                        || self
                            .ranges
                            .iter()
                            .any(|&(sheet, range)| id == sheet && contains(range, row, column))
                }),
            Change::Clear { sheet, range } | Change::Format { sheet, range, .. } => {
                self.in_range(sheet, *range)
            }
            Change::ColumnStyle { sheet, column, .. } => {
                self.in_range(sheet, [0, *column, MOST_ROWS - 1, *column])
            }
            Change::Merges { sheet, add, remove } => add
                .iter()
                .chain(remove)
                .find_map(|range| self.in_range(sheet, *range)),
            Change::Group { changes } => changes.iter().find_map(|change| self.overlap(change)),
            _ => None,
        }
    }
}

pub(crate) fn check_conflicts(
    changes: &[Change],
    model: &Model,
    since: &[Ordered<Change>],
) -> Result<(), Refused> {
    if since.is_empty() {
        return Ok(());
    }
    let mut requested = Targets::default();
    for change in changes {
        requested.add(change);
    }
    for ordered in since {
        if let Some((id, row, column)) = requested.overlap(&ordered.change) {
            let name = model.sheet(id).map_or(id, |sheet| &sheet.name);
            return Err(Refused::Behind(format!(
                "{} changed {name}!{} after you read it. Read again.",
                ordered.author,
                cell_name(row, column)
            )));
        }
    }
    Ok(())
}

fn signed(count: u32) -> Result<i32, Refused> {
    i32::try_from(count)
        .map_err(|_| Refused::Invalid("There are too many rows or columns.".to_owned()))
}

fn next_sheet_id(model: &Model, taken: u32) -> String {
    let highest = model
        .sheets
        .iter()
        .filter_map(|sheet| sheet.id.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    (u64::from(highest) + u64::from(taken) + 1).to_string()
}

pub(crate) fn to_changes(
    model: &Model,
    ops: &[Op],
    since: &[Ordered<Change>],
) -> Result<Vec<Change>, Refused> {
    let mut tabs = HashSet::new();
    for ordered in since {
        changed_tabs(&ordered.change, &mut tabs);
    }
    let target = |name: &str| {
        let found = model.named(name);
        // The log has no old tab names. After a tab edit, an ID fallback may
        // resolve a former visible name like "1" to a different sheet.
        if !tabs.is_empty()
            && found.is_none_or(|sheet| {
                tabs.contains(sheet.id.as_str()) || sheet.name.to_uppercase() != name.to_uppercase()
            })
        {
            return Err(Refused::Behind(format!(
                "The sheet {name} may have changed. Read the workbook again before editing."
            )));
        }
        found
            .map(|sheet| sheet.id.clone())
            .ok_or_else(|| Refused::Invalid(format!("There is no sheet {name}.")))
    };
    let mut changes = Vec::with_capacity(ops.len());
    let mut added = 0;
    for op in ops {
        changes.push(match op {
            Op::SetCell {
                sheet,
                cell,
                value,
                formula,
            } => {
                let (row, column) = parse_cell(cell).ok_or_else(|| bad_name(cell))?;
                let formula = formula
                    .as_ref()
                    .map(|formula| formula.trim_start_matches('=').to_owned());
                Change::Cells {
                    sheet: target(sheet)?,
                    cells: vec![CellChange {
                        row,
                        column,
                        value: Some(value.clone()),
                        formula: Some(formula),
                        ..CellChange::default()
                    }],
                }
            }
            Op::SetRange { sheet, start, rows } => {
                let (top, left) = parse_cell(start).ok_or_else(|| bad_name(start))?;
                let mut cells = Vec::new();
                for (row, values) in (top..).zip(rows) {
                    for (column, value) in (left..).zip(values) {
                        cells.push(CellChange {
                            row,
                            column,
                            value: Some(value.clone()),
                            formula: Some(None),
                            ..CellChange::default()
                        });
                    }
                }
                Change::Cells {
                    sheet: target(sheet)?,
                    cells,
                }
            }
            Op::ClearRange { sheet, range } => Change::Clear {
                sheet: target(sheet)?,
                range: grid_range(range).ok_or_else(|| bad_name(range))?,
            },
            Op::FormatRange { sheet, range, look } => Change::Format {
                sheet: target(sheet)?,
                range: grid_range(range).ok_or_else(|| bad_name(range))?,
                look: look.clone(),
                style: None,
            },
            Op::InsertRows { sheet, at, count } => Change::Rows {
                sheet: target(sheet)?,
                at: *at,
                count: signed(*count)?,
            },
            Op::DeleteRows { sheet, at, count } => Change::Rows {
                sheet: target(sheet)?,
                at: *at,
                count: -signed(*count)?,
            },
            Op::InsertColumns { sheet, at, count } => Change::Columns {
                sheet: target(sheet)?,
                at: *at,
                count: signed(*count)?,
            },
            Op::DeleteColumns { sheet, at, count } => Change::Columns {
                sheet: target(sheet)?,
                at: *at,
                count: -signed(*count)?,
            },
            Op::AddSheet { name } => {
                added += 1;
                Change::AddSheet {
                    id: next_sheet_id(model, added - 1),
                    name: name.clone(),
                    index: None,
                    source: None,
                }
            }
            Op::RenameSheet { sheet, name } => Change::RenameSheet {
                sheet: target(sheet)?,
                name: name.clone(),
            },
            Op::RemoveSheet { sheet } => Change::RemoveSheet {
                sheet: target(sheet)?,
            },
        });
    }
    Ok(changes)
}

fn selected(
    sheet: &Sheet,
    [top, left, bottom, right]: [u32; 4],
) -> impl Iterator<Item = (&(u32, u32), &Cell)> {
    sheet
        .cells
        .range((top, left)..=(bottom, right))
        .filter(move |((_, column), _)| (left..=right).contains(column))
}

fn sheet_json(sheet: &Sheet, bounds: [u32; 4], worked_out: bool) -> Json {
    let rows: Vec<Json> = selected(sheet, bounds)
        .map(|((row, column), cell)| {
            json!({
                "cell": cell_name(*row, *column),
                "value": if worked_out || cell.formula.is_none() { cell.value.as_ref() } else { None },
                "formula": cell.formula,
            })
        })
        .collect();
    json!({ "name": sheet.name, "cells": rows })
}

pub(crate) fn answer(model: &Model, query: &Query, time: Duration) -> Json {
    match query {
        Query::Read { sheet, range } => {
            let bounds = match range {
                None => [0, 0, u32::MAX, u32::MAX],
                Some(name) => {
                    let Some(bounds) = grid_range(name) else {
                        return json!({ "sheets": [], "problem": bad_name(name).to_string() });
                    };
                    bounds
                }
            };
            let target = sheet.as_deref().and_then(|name| model.named(name));
            let included = |known: &&Sheet| {
                sheet.is_none() || target.is_some_and(|selected| selected.id == known.id)
            };
            let needs_results = model
                .sheets
                .iter()
                .filter(included)
                .any(|sheet| selected(sheet, bounds).any(|(_, cell)| cell.formula.is_some()));
            let calculation = if needs_results {
                calculated(model, time)
            } else {
                None
            };
            let worked_out = !needs_results || calculation.is_some();
            let current = calculation.as_ref().map_or(model, |result| &*result.model);
            let sheets: Vec<Json> = current
                .sheets
                .iter()
                .filter(included)
                .map(|sheet| sheet_json(sheet, bounds, worked_out))
                .collect();
            let mut answer = json!({ "sheets": sheets, "date1904": model.dates_from_1904 });
            if !worked_out {
                answer["problem"] = json!(
                    "The formulas could not be worked out in time, so their values are left out."
                );
            }
            answer
        }
        Query::Check => {
            let Some(calculation) = calculated(model, time) else {
                return json!({
                    "problem": "The formulas could not be worked out in time, so their errors are not known.",
                });
            };
            let errors: Vec<Json> = calculation
                .model
                .sheets
                .iter()
                .flat_map(|sheet| {
                    sheet
                        .cells
                        .iter()
                        .filter_map(|((row, column), cell)| match &cell.value {
                            Some(Value::Error { error }) => Some(json!({
                                "sheet": sheet.name,
                                "cell": cell_name(*row, *column),
                                "error": error,
                                "formula": cell.formula,
                            })),
                            _ => None,
                        })
                })
                .collect();
            json!({ "errors": errors })
        }
    }
}
