use std::{collections::HashSet, time::Duration};

use document::{Guide, Ordered, Refused, guide_field as field, guide_op as op};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use crate::{
    calculate::calculated,
    formula::{cell_name, grid_range, parse_cell},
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
                "Sets the look of cells",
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

fn sheet_named<'m>(model: &'m Model, name: &str) -> Result<&'m Sheet, Refused> {
    model
        .sheets
        .iter()
        .find(|sheet| sheet.name == name || sheet.id == name)
        .ok_or_else(|| Refused::Invalid(format!("There is no sheet {name}.")))
}

fn bad_name(name: &str) -> Refused {
    Refused::Invalid(format!("{name} is not a cell or a range"))
}

type Address<'a> = (&'a str, u32, u32);

fn overlap<'a>(change: &'a Change, requested: &HashSet<Address<'_>>) -> Option<Address<'a>> {
    match change {
        Change::Cells { sheet, cells } => cells
            .iter()
            .map(|cell| (sheet.as_str(), cell.row, cell.column))
            .find(|at| requested.contains(at)),
        Change::Group { changes } => changes.iter().find_map(|change| overlap(change, requested)),
        _ => None,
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
    // Use the cells actually being written. Short rows in a paste don't
    // overwrite the rest of the rectangle.
    let mut requested = HashSet::new();
    for change in changes {
        if let Change::Cells { sheet, cells } = change {
            requested.extend(
                cells
                    .iter()
                    .map(|cell| (sheet.as_str(), cell.row, cell.column)),
            );
        }
    }
    for ordered in since {
        if let Some((id, row, column)) = overlap(&ordered.change, &requested) {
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
    (highest + taken + 1).to_string()
}

pub(crate) fn to_changes(model: &Model, ops: &[Op]) -> Result<Vec<Change>, Refused> {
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
                    sheet: sheet_named(model, sheet)?.id.clone(),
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
                    sheet: sheet_named(model, sheet)?.id.clone(),
                    cells,
                }
            }
            Op::ClearRange { sheet, range } => {
                let [top, left, bottom, right] =
                    grid_range(range).ok_or_else(|| bad_name(range))?;
                let cells = (top..=bottom)
                    .flat_map(|row| (left..=right).map(move |column| (row, column)))
                    .map(|(row, column)| CellChange {
                        row,
                        column,
                        value: Some(None),
                        formula: Some(None),
                        ..CellChange::default()
                    })
                    .collect();
                Change::Cells {
                    sheet: sheet_named(model, sheet)?.id.clone(),
                    cells,
                }
            }
            Op::FormatRange { sheet, range, look } => {
                let [top, left, bottom, right] =
                    grid_range(range).ok_or_else(|| bad_name(range))?;
                let cells = (top..=bottom)
                    .flat_map(|row| (left..=right).map(move |column| (row, column)))
                    .map(|(row, column)| CellChange {
                        row,
                        column,
                        look: Some(look.clone()),
                        ..CellChange::default()
                    })
                    .collect();
                Change::Cells {
                    sheet: sheet_named(model, sheet)?.id.clone(),
                    cells,
                }
            }
            Op::InsertRows { sheet, at, count } => Change::Rows {
                sheet: sheet_named(model, sheet)?.id.clone(),
                at: *at,
                count: signed(*count)?,
            },
            Op::DeleteRows { sheet, at, count } => Change::Rows {
                sheet: sheet_named(model, sheet)?.id.clone(),
                at: *at,
                count: -signed(*count)?,
            },
            Op::InsertColumns { sheet, at, count } => Change::Columns {
                sheet: sheet_named(model, sheet)?.id.clone(),
                at: *at,
                count: signed(*count)?,
            },
            Op::DeleteColumns { sheet, at, count } => Change::Columns {
                sheet: sheet_named(model, sheet)?.id.clone(),
                at: *at,
                count: -signed(*count)?,
            },
            Op::AddSheet { name } => {
                added += 1;
                Change::AddSheet {
                    id: next_sheet_id(model, added - 1),
                    name: name.clone(),
                }
            }
            Op::RenameSheet { sheet, name } => Change::RenameSheet {
                sheet: sheet_named(model, sheet)?.id.clone(),
                name: name.clone(),
            },
            Op::RemoveSheet { sheet } => Change::RemoveSheet {
                sheet: sheet_named(model, sheet)?.id.clone(),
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
            let included = |known: &&Sheet| {
                sheet
                    .as_deref()
                    .is_none_or(|name| known.name == name || known.id == name)
            };
            // Literal cells do not depend on the calculation graph. Only
            // build it when a requested cell needs a formula result.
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
