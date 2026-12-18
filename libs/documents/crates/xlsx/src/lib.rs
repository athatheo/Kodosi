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

use std::collections::HashSet;

use document::{
    Answer, Assets, FileIds, Format, Guide, Ordered, Refused, Snapshot, Unreadable, Unwritable,
};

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

    fn file_ids(model: &Model) -> FileIds {
        FileIds {
            last_number: model.last_number,
            aliases: model
                .sheets
                .iter()
                .filter(|tab| tab.id != tab.number.to_string())
                .map(|tab| (tab.number, tab.id.clone()))
                .collect(),
        }
    }

    fn match_ids(file: &mut Model, ids: &FileIds) {
        let reserved: HashSet<_> = ids.aliases.values().collect();
        file.last_number = ids.last_number;
        for tab in &mut file.sheets {
            file.last_number = file.last_number.max(tab.number);
            if let Some(alias) = ids.aliases.get(&tab.number) {
                tab.id.clone_from(alias);
            } else {
                // Start fresh for each candidate. A numeric editor ID can
                // already belong to a different sheet in a sparse workbook.
                tab.id = tab.number.to_string();
                while reserved.contains(&tab.id) {
                    tab.id.push('_');
                }
            }
        }
    }

    fn snapshot(model: &Model) -> Snapshot {
        Snapshot(model.snapshot())
    }

    fn sendable(model: &Model, change: &Change) -> Result<(), String> {
        apply::submission(model, change)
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

    fn can_merge(
        base: &Model,
        live: &Model,
        outside: &Model,
        changes: &[Change],
        since: &[Ordered<Change>],
    ) -> bool {
        apply::can_merge(base, live, outside, changes, since)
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
        let sheet = match sheet {
            Some(name) => model.named(name)?,
            None => {
                let [only] = model.sheets.as_slice() else {
                    return None;
                };
                only
            }
        };
        let [row, column, end_row, end_column] = formula::grid_range(range)?;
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
