use std::{collections::HashMap, sync::Arc};

use document::{Assets, Format, Ordered, Refused, hash_from_hex, hex};
use lopdf::Document;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    model::{Change, Model, Note, PageWork, Part, Pdf},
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
            let mut ids = model
                .pages
                .iter()
                .map(|page| (page.id.as_str(), write::id_of(page)))
                .collect::<HashMap<_, _>>();
            let wanted = pages
                .iter()
                .map(|name| ids.remove(name.as_str()).flatten())
                .collect::<Option<Vec<_>>>();
            let Some(wanted) = wanted.filter(|order| order.len() == model.pages.len()) else {
                return Err(Refused::Invalid(
                    "A new order must include each page once.".to_owned(),
                ));
            };
            write::reorder(&model.file, &wanted).map_err(pdf_failed)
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
            write::rotate(&model.file, id, rotation).map_err(pdf_failed)
        }
        PageWork::Remove { page } => {
            if model.pages.len() == 1 {
                return Err(Refused::Invalid("A PDF keeps its last page.".to_owned()));
            }
            let id = page_object(model, page)?;
            let current = write::current(model).map_err(|error| Refused::Invalid(error.0))?;
            let order = model
                .pages
                .iter()
                .map(write::id_of)
                .filter(|known| *known != Some(id))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| Refused::Invalid("A page has no ID.".to_owned()))?;
            write::reorder(&current, &order).map_err(pdf_failed)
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
        // A later incremental save must not restore a redacted annotation. Use the
        // rewritten file for both the editor and its saved baseline.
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
        attached: model.attached,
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
                attached: model.attached,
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

fn op_change(model: &Model, op: Op, next_note: &mut usize) -> Result<Change, Refused> {
    Ok(match op {
        Op::AddNote {
            page,
            text,
            x,
            y,
            width,
            height,
            kind,
        } => Change::Note {
            id: {
                *next_note = next_note
                    .checked_add(1)
                    .ok_or_else(|| Refused::Invalid("No more note IDs.".into()))?;
                format!("note-{next_note}")
            },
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
            let mut pages: Vec<String> = model.pages.iter().map(|page| page.id.clone()).collect();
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
    })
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
    let mut copy = model.clone();
    // A later refusal in a batch must also discard any intermediate page images.
    let mut staged = assets.clone();
    let done = if let Change::Ops { ops } = change {
        for ordered in since {
            if ops.iter().any(|op| op_conflicts_with(op, &ordered.change)) {
                return Err(Refused::Behind(format!(
                    "{} changed this after you read it. Read again.",
                    ordered.author
                )));
            }
        }
        // A page number always addresses the result of the preceding operation.
        let mut next_note = model
            .notes
            .keys()
            .filter_map(|id| id.strip_prefix("note-")?.parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        let mut changes = Vec::with_capacity(ops.len());
        for op in ops {
            let change = op_change(&copy, op, &mut next_note)?;
            changes.push(apply_one(&mut copy, change, &mut staged)?);
        }
        Change::Group { changes }
    } else {
        check_work_conflicts(&change, since)?;
        apply_one(&mut copy, change, &mut staged)?
    };
    if Pdf::seals(&done)
        && let Some(hash) = hash_from_hex(&copy.asset)
    {
        staged.retain_only(&hash);
    }
    *assets = staged;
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
            attached: to.attached,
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

pub(crate) fn read_out(model: &Model, Part { page }: &Part) -> Value {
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
