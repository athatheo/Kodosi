mod model;
mod ops;
mod read;
mod redact;
mod write;

use document::{Answer, Assets, Format, Guide, Ordered, Refused, Snapshot, Unreadable, Unwritable};
use serde_json::{Value, json};

pub use model::{Change, Model, Note, Page, PageWork, Pdf, Query};
pub use ops::Op;

impl Format for Pdf {
    type Model = Model;
    type Change = Change;
    type Query = Query;

    fn read(file: &[u8], assets: &mut Assets) -> Result<Model, Unreadable> {
        read::read(file, assets)
    }

    fn snapshot(model: &Model) -> Snapshot {
        Snapshot(model.snapshot())
    }

    fn sendable(_model: &Model, change: &Change) -> Result<(), String> {
        match change {
            Change::Worked { .. } | Change::Base { .. } => {
                Err("Only the host can replace the PDF.".to_owned())
            }
            Change::Group { changes } => changes.iter().try_for_each(|c| Self::sendable(_model, c)),
            _ => Ok(()),
        }
    }

    fn apply(
        model: &mut Model,
        change: Change,
        since: &[Ordered<Change>],
        assets: &mut Assets,
    ) -> Result<Change, Refused> {
        ops::apply(model, change, since, assets)
    }

    fn compare(from: &Model, to: &Model) -> Vec<Change> {
        ops::compare(from, to)
    }

    fn can_merge(
        base: &Model,
        live: &Model,
        outside: &Model,
        _changes: &[Change],
        since: &[Ordered<Change>],
    ) -> bool {
        ops::can_merge(base, live, outside, since)
    }

    fn base_asset(model: &Model) -> Option<document::Hash> {
        document::hash_from_hex(&model.asset)
    }

    fn distance(changes: &[Change]) -> usize {
        match changes {
            [Change::Group { changes }] => changes.len(),
            _ => changes.len(),
        }
    }

    fn write(model: &Model, _file: &[u8], _assets: &Assets) -> Result<Vec<u8>, Unwritable> {
        Ok(write::current(model)?.into_owned())
    }

    fn query_place(model: &Model, query: &Query) -> Option<Value> {
        let Query::Read { page: Some(page) } = query else {
            return None;
        };
        let index = usize::try_from(page.checked_sub(1)?).ok()?;
        Some(json!({"page": model.pages.get(index)?.id}))
    }

    fn query(model: &Model, query: Query) -> Answer {
        Answer(ops::answer(model, &query))
    }

    fn guide() -> Guide {
        ops::guide()
    }

    fn seals(change: &Change) -> bool {
        match change {
            Change::Worked {
                work: PageWork::Redact { .. },
                ..
            } => true,
            Change::Group { changes } => changes.iter().any(Self::seals),
            _ => false,
        }
    }

    fn retarget(place: &Value, change: &Change) -> Option<Value> {
        let page = place.get("page")?.as_str()?;
        match change {
            Change::Worked { pages, .. } | Change::Base { pages, .. }
                if !pages.iter().any(|known| known.id == page) =>
            {
                Some(Value::Null)
            }
            Change::Note { id, note: None } if place.get("note")?.as_str()? == id => {
                Some(json!({ "page": page }))
            }
            Change::Group { changes } => Self::retarget_group(place, changes),
            _ => None,
        }
    }

    fn describe_place(model: &Model, place: &Value) -> Value {
        let id = place.get("page").and_then(Value::as_str);
        let Some(index) = model
            .pages
            .iter()
            .position(|page| Some(page.id.as_str()) == id)
        else {
            return Value::Null;
        };
        let mut described = json!({ "page": index + 1 });
        if let Some(note) = place.get("note").and_then(Value::as_str) {
            described["note"] = json!(note);
        }
        described
    }
}

#[cfg(test)]
mod tests;
