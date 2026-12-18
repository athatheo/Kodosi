use std::{collections::HashSet, sync::Arc};

use document::{
    Assets, Format, Guide, Ordered, Refused, guide_field as field, guide_op as op, hash_from_hex,
    hex,
};
use lopdf::{Document, Object};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    model::{Change, Model, Note, PageWork, Pdf, Query},
    read::pages_of,
    redact, write,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Op {
    AddNote {
        page: u32,
        text: String,
        x: f64,
        y: f64,
        #[serde(default)]
        width: Option<f64>,
        #[serde(default)]
        height: Option<f64>,
        #[serde(default)]
        kind: Option<String>,
    },
    RemoveNote {
        note: String,
    },
    SetField {
        name: String,
        #[serde(default)]
        value: Option<String>,
    },
    MovePage {
        page: u32,
        to: u32,
    },
    RotatePage {
        page: u32,
        degrees: i64,
    },
    RemovePage {
        page: u32,
    },
    Redact {
        page: u32,
        rects: Vec<[f64; 4]>,
    },
}

pub(crate) fn guide() -> Guide {
    let page = || field("page", "page number", true, "From 1");
    Guide {
        format: "pdf".to_owned(),
        ops: vec![
            op(
                "addNote",
                "Adds a note to a page",
                vec![
                    page(),
                    field("text", "text", true, "Its text"),
                    field("x", "points", true, "From the left of the page"),
                    field("y", "points", true, "From the bottom of the page"),
                    field("width", "points", false, "Its width"),
                    field("height", "points", false, "Its height"),
                    field("kind", "note kind", false, "Text, FreeText or Highlight"),
                ],
            ),
            op(
                "removeNote",
                "Removes a note",
                vec![field("note", "note id", true, "The note")],
            ),
            op(
                "setField",
                "Sets a form value",
                vec![
                    field("name", "field name", true, "The full name of the field"),
                    field(
                        "value",
                        "text",
                        false,
                        "Its value. Without it, the field is empty",
                    ),
                ],
            ),
            op(
                "movePage",
                "Moves a page",
                vec![page(), field("to", "page number", true, "Its new place")],
            ),
            op(
                "rotatePage",
                "Turns a page",
                vec![page(), field("degrees", "number", true, "90, 180 or 270")],
            ),
            op("removePage", "Removes a page", vec![page()]),
            op(
                "redact",
                "Removes what a page shows in these places, for good",
                vec![
                    page(),
                    field(
                        "rects",
                        "rectangles",
                        true,
                        "Each one as left, bottom, right, top, in points",
                    ),
                ],
            ),
        ],
    }
}

fn pdf_failed(error: lopdf::Error) -> Refused {
    Refused::Invalid(error.to_string())
}

fn page_object(model: &Model, id: &str) -> Result<lopdf::ObjectId, Refused> {
    model
        .pages
        .iter()
        .find(|page| page.id == id)
        .and_then(write::id_of)
        .ok_or_else(|| Refused::Invalid(format!("There is no page {id}.")))
}

fn do_work(model: &Model, work: &PageWork) -> Result<Vec<u8>, Refused> {
    match work {
        PageWork::Order { pages } => {
            if pages.len() != model.pages.len()
                || pages.iter().collect::<HashSet<_>>().len() != pages.len()
            {
                return Err(Refused::Invalid(
                    "A new order must include each page once.".to_owned(),
                ));
            }
            let wanted: Vec<lopdf::ObjectId> = pages
                .iter()
                .map(|page| page_object(model, page))
                .collect::<Result<_, _>>()?;
            write::pages_update(&model.file, |_, order| {
                *order = wanted.into_iter().map(Object::Reference).collect();
                Ok(())
            })
            .map_err(pdf_failed)
        }
        PageWork::Rotate { page, degrees } => {
            if degrees % 90 != 0 {
                return Err(Refused::Invalid(
                    "A page turns by 90, 180 or 270 degrees.".to_owned(),
                ));
            }
            let id = page_object(model, page)?;
            let current = model
                .pages
                .iter()
                .find(|known| known.id == *page)
                .map_or(0, |known| known.rotation);
            let rotation = (current.rem_euclid(360) + degrees.rem_euclid(360)).rem_euclid(360);
            write::pages_update(&model.file, |document, _| {
                document
                    .get_dictionary_mut(id)?
                    .set("Rotate", Object::Integer(rotation));
                Ok(())
            })
            .map_err(pdf_failed)
        }
        PageWork::Remove { page } => {
            if model.pages.len() == 1 {
                return Err(Refused::Invalid("A PDF keeps its last page.".to_owned()));
            }
            let id = page_object(model, page)?;
            let current = write::current(model).map_err(|error| Refused::Invalid(error.0))?;
            write::pages_update(&current, |_, order| {
                order.retain(|known| known.as_reference().ok() != Some(id));
                Ok(())
            })
            .map_err(pdf_failed)
        }
        PageWork::Redact { page, rects } => {
            let id = page_object(model, page)?;
            let current = write::current(model).map_err(|error| Refused::Invalid(error.0))?;
            redact::redact(&current, id, rects).map_err(Refused::Invalid)
        }
    }
}

fn take_file(model: &mut Model, bytes: Vec<u8>, assets: &mut Assets) -> Result<(), Refused> {
    let document = Document::load_mem(&bytes).map_err(pdf_failed)?;
    model.pages = pages_of(&document).map_err(|error| Refused::Invalid(error.0))?;
    model.field_ids = Arc::new(crate::read::form_fields(&document).ids);
    model.asset = hex(&assets.put(&bytes));
    model.file = Arc::new(bytes);
    Ok(())
}

fn work_on(
    model: &mut Model,
    work: PageWork,
    assets: &mut Assets,
    replay: bool,
) -> Result<Change, Refused> {
    let bytes = do_work(model, &work)?;
    let mut overlays = Vec::new();
    if matches!(work, PageWork::Redact { .. } | PageWork::Remove { .. }) {
        // A later incremental save must never restore a redacted annotation.
        // Use the rewritten file for both the editor and its saved baseline.
        let fresh = crate::read::read(bytes, assets).map_err(|error| Refused::Invalid(error.0))?;
        if !replay {
            overlay_changes(model, &fresh, &mut overlays);
        }
        *model = fresh;
    } else {
        take_file(model, bytes, assets)?;
    }
    let worked = Change::Worked {
        work,
        asset: model.asset.clone(),
        pages: model.pages.clone(),
    };
    if overlays.is_empty() {
        return Ok(worked);
    }
    overlays.insert(0, worked);
    Ok(Change::Group { changes: overlays })
}

fn apply_one(model: &mut Model, change: Change, assets: &mut Assets) -> Result<Change, Refused> {
    Ok(match change {
        Change::Note { id, note } => {
            match &note {
                Some(note) => {
                    page_object(model, &note.page)?;
                    model.notes.insert(id.clone(), note.clone());
                }
                None => {
                    model.notes.remove(&id);
                }
            }
            Change::Note { id, note }
        }
        Change::Field { name, value } => {
            if value.is_some() && !model.field_ids.contains_key(&name) {
                return Err(Refused::Invalid(format!("There is no field {name}.")));
            }
            match &value {
                Some(value) => {
                    model.fields.insert(name.clone(), value.clone());
                }
                None => {
                    model.fields.remove(&name);
                }
            }
            Change::Field { name, value }
        }
        Change::Work { work } => work_on(model, work, assets, false)?,
        Change::Worked { work, .. } => work_on(model, work, assets, true)?,
        Change::Base { asset, .. } => {
            let hash = hash_from_hex(&asset)
                .ok_or_else(|| Refused::Invalid("The asset has no valid hash.".to_owned()))?;
            let bytes = assets
                .get(&hash)
                .ok_or_else(|| Refused::Invalid(format!("There is no asset {asset}.")))?
                .to_vec();
            let mut fresh =
                crate::read::read(bytes, assets).map_err(|error| Refused::Invalid(error.0))?;
            fresh.notes = std::mem::take(&mut model.notes);
            fresh.fields = std::mem::take(&mut model.fields);
            *model = fresh;
            Change::Base {
                asset,
                pages: model.pages.clone(),
            }
        }
        Change::Group { changes } => Change::Group {
            changes: changes
                .into_iter()
                .map(|change| apply_one(model, change, assets))
                .collect::<Result<_, _>>()?,
        },
        Change::Ops { .. } => return Err(Refused::Invalid("Ops cannot hold ops.".to_owned())),
    })
}

fn page_at(model: &Model, number: u32) -> Result<String, Refused> {
    number
        .checked_sub(1)
        .and_then(|index| model.pages.get(index as usize))
        .map(|page| page.id.clone())
        .ok_or_else(|| Refused::Invalid(format!("There is no page {number}.")))
}

fn new_note_id(model: &Model, taken: usize) -> String {
    let highest = model
        .notes
        .keys()
        .filter_map(|id| id.strip_prefix("note-"))
        .filter_map(|number| number.parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    format!("note-{}", highest + taken + 1)
}

fn to_changes(model: &Model, ops: Vec<Op>) -> Result<Vec<Change>, Refused> {
    let mut changes = Vec::with_capacity(ops.len());
    for (taken, op) in ops.into_iter().enumerate() {
        changes.push(match op {
            Op::AddNote {
                page,
                text,
                x,
                y,
                width,
                height,
                kind,
            } => Change::Note {
                id: new_note_id(model, taken),
                note: Some(Note {
                    page: page_at(model, page)?,
                    kind: kind.unwrap_or_else(|| "Text".to_owned()),
                    rect: [x, y, x + width.unwrap_or(24.0), y + height.unwrap_or(24.0)],
                    text,
                    color: Some("FFD400".to_owned()),
                    author: String::new(),
                }),
            },
            Op::RemoveNote { note } => {
                if !model.notes.contains_key(&note) {
                    return Err(Refused::Invalid(format!("There is no note {note}.")));
                }
                Change::Note {
                    id: note,
                    note: None,
                }
            }
            Op::SetField { name, value } => {
                if !model.field_ids.contains_key(&name) {
                    return Err(Refused::Invalid(format!("There is no field {name}.")));
                }
                Change::Field { name, value }
            }
            Op::MovePage { page, to } => {
                let mut pages: Vec<String> =
                    model.pages.iter().map(|page| page.id.clone()).collect();
                let moved = page_at(model, page)?;
                pages.retain(|known| *known != moved);
                page_at(model, to)?;
                pages.insert((to - 1) as usize, moved);
                Change::Work {
                    work: PageWork::Order { pages },
                }
            }
            Op::RotatePage { page, degrees } => Change::Work {
                work: PageWork::Rotate {
                    page: page_at(model, page)?,
                    degrees,
                },
            },
            Op::RemovePage { page } => Change::Work {
                work: PageWork::Remove {
                    page: page_at(model, page)?,
                },
            },
            Op::Redact { page, rects } => Change::Work {
                work: PageWork::Redact {
                    page: page_at(model, page)?,
                    rects,
                },
            },
        });
    }
    Ok(changes)
}

fn op_conflicts_with(op: &Op, prior: &Change) -> bool {
    if let Change::Group { changes } = prior {
        return changes.iter().any(|change| op_conflicts_with(op, change));
    }
    match op {
        Op::RemoveNote { note } => matches!(prior, Change::Note { id, .. } if note == id),
        Op::SetField { name, .. } => matches!(prior, Change::Field { name: id, .. } if name == id),
        Op::AddNote { .. }
        | Op::MovePage { .. }
        | Op::RotatePage { .. }
        | Op::RemovePage { .. }
        | Op::Redact { .. } => matches!(prior, Change::Worked { .. } | Change::Base { .. }),
    }
}

fn work_conflicts_with(work: &PageWork, prior: &Change) -> bool {
    match prior {
        Change::Base { .. } => true,
        Change::Worked { work: earlier, .. } => match work {
            PageWork::Order { .. } => matches!(
                earlier,
                PageWork::Order { .. } | PageWork::Remove { .. } | PageWork::Redact { .. }
            ),
            PageWork::Rotate { page, .. }
            | PageWork::Remove { page }
            | PageWork::Redact { page, .. } => match earlier {
                PageWork::Rotate { page: p, .. }
                | PageWork::Remove { page: p }
                | PageWork::Redact { page: p, .. } => p == page,
                PageWork::Order { .. } => false,
            },
        },
        Change::Group { changes } => changes.iter().any(|inner| work_conflicts_with(work, inner)),
        _ => false,
    }
}

fn check_work_conflicts(change: &Change, since: &[Ordered<Change>]) -> Result<(), Refused> {
    if since.is_empty() {
        return Ok(());
    }
    match change {
        Change::Work { work } => {
            for ordered in since {
                if work_conflicts_with(work, &ordered.change) {
                    return Err(Refused::Invalid(format!(
                        "{} changed this page first. Read it again before editing.",
                        ordered.author
                    )));
                }
            }
            Ok(())
        }
        Change::Group { changes } => changes
            .iter()
            .try_for_each(|inner| check_work_conflicts(inner, since)),
        _ => Ok(()),
    }
}

pub(crate) fn apply(
    model: &mut Model,
    change: Change,
    since: &[Ordered<Change>],
    assets: &mut Assets,
) -> Result<Change, Refused> {
    let change = if let Change::Ops { ops } = change {
        for ordered in since {
            if ops.iter().any(|op| op_conflicts_with(op, &ordered.change)) {
                return Err(Refused::Behind(format!(
                    "{} changed this after you read it. Read again.",
                    ordered.author
                )));
            }
        }
        Change::Group {
            changes: to_changes(model, ops)?,
        }
    } else {
        check_work_conflicts(&change, since)?;
        change
    };
    let mut copy = model.clone();
    let done = apply_one(&mut copy, change, assets)?;
    if Pdf::seals(&done)
        && let Some(hash) = hash_from_hex(&copy.asset)
    {
        assets.retain_only(&hash);
    }
    *model = copy;
    Ok(done)
}

pub(crate) fn can_merge(
    base: &Model,
    live: &Model,
    outside: &Model,
    since: &[Ordered<Change>],
) -> bool {
    fn safe_change(change: &Change, base: &Model, live: &Model, outside: &Model) -> bool {
        match change {
            Change::Group { changes } => {
                changes.iter().all(|c| safe_change(c, base, live, outside))
            }
            Change::Worked { .. } | Change::Base { .. } => outside.asset == live.asset,
            Change::Field { name, .. } => {
                let current = live.fields.get(name);
                outside.fields.get(name) == current
                    || (outside.fields.get(name) == base.fields.get(name)
                        && outside.field_ids.contains_key(name))
            }
            Change::Note { id, .. } => {
                let current = live.notes.get(id);
                outside.notes.get(id) == current
                    || (outside.notes.get(id) == base.notes.get(id)
                        && current.is_none_or(|note| {
                            outside.pages.iter().find(|page| page.id == note.page)
                                == base.pages.iter().find(|page| page.id == note.page)
                        }))
            }
            Change::Ops { .. } | Change::Work { .. } => false,
        }
    }
    since
        .iter()
        .filter(|ordered| !ordered.from_file())
        .all(|ordered| safe_change(&ordered.change, base, live, outside))
}

pub(crate) fn compare(from: &Model, to: &Model) -> Vec<Change> {
    let mut changes = Vec::new();
    if from.asset != to.asset {
        changes.push(Change::Base {
            asset: to.asset.clone(),
            pages: to.pages.clone(),
        });
    }
    overlay_changes(from, to, &mut changes);
    if changes.len() > 1 {
        vec![Change::Group { changes }]
    } else {
        changes
    }
}

fn overlay_changes(from: &Model, to: &Model, changes: &mut Vec<Change>) {
    for (id, note) in &to.notes {
        if from.notes.get(id) != Some(note) {
            changes.push(Change::Note {
                id: id.clone(),
                note: Some(note.clone()),
            });
        }
    }
    for id in from.notes.keys() {
        if !to.notes.contains_key(id) {
            changes.push(Change::Note {
                id: id.clone(),
                note: None,
            });
        }
    }
    for (name, value) in &to.fields {
        if from.fields.get(name) != Some(value) {
            changes.push(Change::Field {
                name: name.clone(),
                value: Some(value.clone()),
            });
        }
    }
    for name in from.fields.keys() {
        if !to.fields.contains_key(name) {
            changes.push(Change::Field {
                name: name.clone(),
                value: None,
            });
        }
    }
}

pub(crate) fn answer(model: &Model, query: &Query) -> Value {
    match query {
        Query::Read { page } => {
            let document = Document::load_mem(&model.file).ok();
            let numbers: Vec<u32> = page.map_or_else(
                || (1..=u32::try_from(model.pages.len()).unwrap_or(0)).collect(),
                |page| vec![page],
            );
            let pages: Vec<Value> = numbers
                .iter()
                .map(|number| {
                    let text = document
                        .as_ref()
                        .and_then(|document| document.extract_text(&[*number]).ok())
                        .unwrap_or_default();
                    let size = usize::try_from(*number)
                        .ok()
                        .and_then(|index| index.checked_sub(1))
                        .and_then(|index| model.pages.get(index));
                    size.map_or_else(
                        || json!({ "page": number, "text": text }),
                        |page| {
                            json!({
                                "page": number,
                                "width": page.width,
                                "height": page.height,
                                "rotation": page.rotation,
                                "text": text,
                            })
                        },
                    )
                })
                .collect();
            json!({ "pages": pages, "notes": model.notes, "fields": model.fields })
        }
        Query::Check => {
            let notes = model.notes.len();
            json!({ "pages": model.pages.len(), "openNotes": notes })
        }
    }
}
