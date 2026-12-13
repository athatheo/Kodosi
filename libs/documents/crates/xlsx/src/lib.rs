mod apply;
mod blank;
mod calculate;
mod formats;
mod formula;
mod model;
mod ops;
mod place;
mod read;
mod write;

use document::{Answer, Assets, Format, Guide, Ordered, Refused, Snapshot, Unreadable, Unwritable};

pub use blank::new_file;
pub use model::{Cell, CellChange, Change, Model, Query, Value, Xlsx};
pub use ops::Op;

impl Format for Xlsx {
    type Model = Model;
    type Change = Change;
    type Query = Query;

    fn read(file: &[u8], _assets: &mut Assets) -> Result<Model, Unreadable> {
        read::read(file)
    }

    fn snapshot(model: &Model) -> Snapshot {
        Snapshot(model.snapshot())
    }

    fn sendable(change: &Change) -> Result<(), String> {
        match change {
            Change::DateSystem { .. } => Err("The date system comes from the workbook.".to_owned()),
            Change::Group { changes } => changes.iter().try_for_each(Self::sendable),
            _ => Ok(()),
        }
    }

    fn apply(
        model: &mut Model,
        change: Change,
        since: &[Ordered<Change>],
        _assets: &mut Assets,
    ) -> Result<Change, Refused> {
        apply::apply(model, change, since)
    }

    fn compare(from: &Model, to: &Model) -> Vec<Change> {
        apply::compare(from, to)
    }

    fn write(model: &Model, file: &[u8], _assets: &Assets) -> Result<Vec<u8>, Unwritable> {
        write::write(model, file, calculate::CALCULATION_TIME)
    }

    fn query_place(model: &Model, query: &Query) -> Option<serde_json::Value> {
        let Query::Read {
            sheet,
            range: Some(range),
        } = query
        else {
            return None;
        };
        let mut matches = model.sheets.iter().filter(|known| {
            sheet
                .as_ref()
                .is_none_or(|id| &known.id == id || &known.name == id)
        });
        let sheet = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let [row, column, end_row, end_column] = formula::parse_range(range)?;
        if row > end_row
            || column > end_column
            || end_row >= apply::MOST_ROWS
            || end_column >= apply::MOST_COLUMNS
        {
            return None;
        }
        Some(serde_json::json!({
            "sheet": sheet.id, "row": row, "column": column, "endRow": end_row, "endColumn": end_column,
        }))
    }

    fn query(model: &Model, query: Query) -> Answer {
        Answer(ops::answer(model, &query, calculate::CALCULATION_TIME))
    }

    fn guide() -> Guide {
        ops::guide()
    }

    fn map_places<'a>(places: impl Iterator<Item = &'a mut serde_json::Value>, change: &Change) {
        for place in places {
            place::map(place, change);
        }
    }

    fn retarget(place: &serde_json::Value, change: &Change) -> Option<serde_json::Value> {
        let sheet = place.get("sheet")?.as_str()?;
        match change {
            Change::RemoveSheet { sheet: id } if id == sheet => Some(serde_json::Value::Null),
            Change::Group { changes } => Self::retarget_group(place, changes),
            _ => None,
        }
    }

    fn describe_place(model: &Model, place: &serde_json::Value) -> serde_json::Value {
        place::describe(model, place)
    }
}

#[cfg(test)]
mod tests;
