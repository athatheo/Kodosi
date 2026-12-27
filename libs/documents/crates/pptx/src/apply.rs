use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use document::{Ordered, Refused};
use package::Pieces;
use serde_json::{Value, json};
use text::{Node, Step};

use crate::{
    model::{
        Change, Model, ROOT_SHAPE, SHAPE_IDS, SLIDE_IDS, Shape, ShapeFields, Slide, Sourced,
        number_in, schema,
    },
    ops,
    writable::{is_box, writable_change},
};

fn invalid(error: impl std::fmt::Display) -> Refused {
    Refused::Invalid(error.to_string())
}

fn no_slide(id: &str) -> Refused {
    Refused::Invalid(format!("There is no slide {id}."))
}

fn no_shape(id: &str) -> Refused {
    Refused::Invalid(format!("There is no shape {id}."))
}

fn holds_text_of(change: &Change, slide: &str, shape: &str) -> bool {
    match change {
        Change::Text {
            slide: other_slide,
            shape: other_shape,
            ..
        } => other_slide == slide && other_shape == shape,
        Change::Group { changes } => changes
            .iter()
            .any(|change| holds_text_of(change, slide, shape)),
        _ => false,
    }
}

fn is_behind(change: &Change, since: &[Ordered<Change>]) -> bool {
    match change {
        Change::Text { slide, shape, .. } => since
            .iter()
            .any(|ordered| holds_text_of(&ordered.change, slide, shape)),
        Change::Group { changes } => changes.iter().any(|change| is_behind(change, since)),
        _ => false,
    }
}

pub(crate) fn apply(
    model: &mut Model,
    change: Change,
    since: &[Ordered<Change>],
) -> Result<Change, Refused> {
    let mut copy = model.clone();
    let change = if let Change::Ops { ops } = change {
        ops::check_conflicts(&ops, since)?;
        let mut changes = Vec::with_capacity(ops.len());
        let mut taken = 0;
        for op in ops {
            let next = op
                .changes(model, &copy, &mut taken)
                .map_err(Refused::Invalid)?;
            for change in next {
                changes.push(stage(&mut copy, change, since)?);
            }
        }
        Change::Group { changes }
    } else if is_behind(&change, since) {
        return Err(Refused::Behind(
            "The text moved. Move the steps and send them again.".to_owned(),
        ));
    } else {
        stage(&mut copy, change, since)?
    };
    writable_change(model, &copy).map_err(Refused::Invalid)?;
    *model = copy;
    Ok(change)
}

fn stage(model: &mut Model, change: Change, since: &[Ordered<Change>]) -> Result<Change, Refused> {
    let change = past_removals(model, change, since);
    let change = returning(model, change)?;
    apply_one(model, &change)?;
    Ok(change)
}

type Removed<'s> = (HashSet<&'s str>, HashSet<(&'s str, &'s str)>);

fn removed_by<'s>(change: &'s Change, removed: &mut Removed<'s>) {
    match change {
        Change::RemoveSlide { slide } => {
            removed.0.insert(slide);
        }
        Change::RemoveShape { slide, shape } => {
            removed.1.insert((slide, shape));
        }
        Change::Group { changes } => {
            for change in changes {
                removed_by(change, removed);
            }
        }
        _ => {}
    }
}

fn past_removals(model: &Model, change: Change, since: &[Ordered<Change>]) -> Change {
    let mut removed = (HashSet::new(), HashSet::new());
    for ordered in since {
        removed_by(&ordered.change, &mut removed);
    }
    if removed.0.is_empty() && removed.1.is_empty() {
        return change;
    }
    without_removed(model, change, &removed).unwrap_or(Change::Group {
        changes: Vec::new(),
    })
}

fn without_removed(model: &Model, change: Change, removed: &Removed<'_>) -> Option<Change> {
    if let Change::Group { changes } = change {
        return Some(Change::Group {
            changes: changes
                .into_iter()
                .filter_map(|change| without_removed(model, change, removed))
                .collect(),
        });
    }
    let (slides, shapes) = removed;
    let gone = match &change {
        Change::Shape { slide, shape, .. }
        | Change::Text { slide, shape, .. }
        | Change::RemoveShape { slide, shape } => {
            let there = model
                .slide(slide)
                .is_some_and(|known| known.shapes.iter().any(|known| known.id == *shape));
            !there
                && (slides.contains(slide.as_str())
                    || shapes.contains(&(slide.as_str(), shape.as_str())))
        }
        Change::AddShape { slide, .. }
        | Change::MoveSlide { slide, .. }
        | Change::RemoveSlide { slide } => {
            model.slide(slide).is_none() && slides.contains(slide.as_str())
        }
        Change::AddSlide { .. } | Change::Ops { .. } | Change::Group { .. } => false,
    };
    (!gone).then_some(change)
}

/// A shape that comes back from an undo can name pieces that went with an outside write. When it is one
/// that can be drawn anew, it comes without them.
fn returning(model: &Model, change: Change) -> Result<Change, Refused> {
    Ok(match change {
        Change::AddShape {
            slide,
            mut shape,
            keep,
        } if keep.is_empty() => {
            let held = shape.source.as_ref().is_none_or(|source| {
                let slide = model.slide(&slide);
                slide.is_some_and(|slide| slide.sources.contains_key(source))
            });
            if !held && is_box(&shape) {
                shape.source = None;
                if let Some(tree) = &shape.text {
                    let mut json = tree.to_json(schema());
                    without_gone_pieces(&mut json, &model.pieces);
                    shape.text = Some(Node::from_json(schema(), &json).map_err(invalid)?);
                }
            }
            Change::AddShape { slide, shape, keep }
        }
        Change::Group { changes } => Change::Group {
            changes: changes
                .into_iter()
                .map(|change| returning(model, change))
                .collect::<Result<_, _>>()?,
        },
        change => change,
    })
}

/// What a gone piece showed stays as text.
fn without_gone_pieces(node: &mut Value, pieces: &Pieces) {
    let gone = |key: &Value| key.as_str().is_some_and(|key| !pieces.holds(key));
    if node["type"] == "inlineOpaque" && node.pointer("/attrs/raw").is_some_and(gone) {
        let text = node["attrs"]["text"].take();
        let marks = node.get("marks").cloned();
        *node = json!({ "type": "text", "text": text, "marks": marks });
    }
    let marks = node.get_mut("marks").and_then(Value::as_array_mut);
    for mark in marks.into_iter().flatten() {
        forget(mark, gone);
    }
    forget(node, gone);
    if let Some(content) = node.get_mut("content").and_then(Value::as_array_mut) {
        for child in content.iter_mut() {
            without_gone_pieces(child, pieces);
        }
        content.retain(|child| child["type"] != "text" || child["text"] != "");
    }
}

fn forget(owner: &mut Value, gone: impl Fn(&Value) -> bool) {
    for name in ["/attrs/props", "/attrs/end"] {
        if let Some(key) = owner.pointer_mut(name).filter(|key| gone(key)) {
            *key = Value::Null;
        }
    }
}

fn shape_mut<'m>(model: &'m mut Model, slide: &str, shape: &str) -> Result<&'m mut Shape, Refused> {
    model
        .slide_mut(slide)
        .ok_or_else(|| no_slide(slide))?
        .shapes
        .iter_mut()
        .find(|known| known.id == shape)
        .ok_or_else(|| no_shape(shape))
}

fn set_fields(shape: &mut Shape, fields: &ShapeFields) {
    let ShapeFields {
        x,
        y,
        width,
        height,
        rotation,
        fill,
        line,
        order,
    } = fields;
    shape.frame.x = x.unwrap_or(shape.frame.x);
    shape.frame.y = y.unwrap_or(shape.frame.y);
    shape.frame.width = width.unwrap_or(shape.frame.width);
    shape.frame.height = height.unwrap_or(shape.frame.height);
    shape.frame.rotation = rotation.unwrap_or(shape.frame.rotation);
    shape.order = order.unwrap_or(shape.order);
    if let Some(fill) = fill {
        shape.fill.clone_from(fill);
    }
    if let Some(line) = line {
        shape.line.clone_from(line);
    }
}

fn add_shape(
    model: &mut Model,
    slide: &str,
    mut shape: Shape,
    keep: &Pieces,
) -> Result<(), Refused> {
    model.pieces.take_in(keep);
    let number = number_in(&shape.id, &SHAPE_IDS).ok_or_else(|| {
        Refused::Invalid(format!(
            "Invalid shape ID {}. Use a number from 0 to 4294967295.",
            shape.id
        ))
    })?;
    let target = model.slide_mut(slide).ok_or_else(|| no_slide(slide))?;
    if target.shapes.iter().any(|known| known.id == shape.id) {
        return Err(Refused::Invalid(format!(
            "The shape {} is there already.",
            shape.id
        )));
    }
    if shape.text.is_some() && shape.look.is_null() {
        shape.look.clone_from(&target.text_look);
    }
    if let Some(source) = &shape.source
        && keep.holds(source)
    {
        target.sources.insert(source.clone(), Sourced::of(&shape));
    }
    target.last_shape = target.last_shape.max(number);
    target.shapes.push(shape);
    Ok(())
}

fn apply_one(model: &mut Model, change: &Change) -> Result<(), Refused> {
    match change {
        Change::Shape {
            slide,
            shape,
            fields,
        } => set_fields(shape_mut(model, slide, shape)?, fields),
        Change::Text {
            slide,
            shape,
            steps,
            keep,
        } => {
            let target = shape_mut(model, slide, shape)?;
            let tree = target
                .text
                .as_ref()
                .ok_or_else(|| Refused::Invalid(format!("The shape {shape} holds no text.")))?;
            target.text = Some(Step::run(schema(), tree, steps).map_err(invalid)?);
            model.pieces.take_in(keep);
        }
        Change::MoveSlide { slide, position } => {
            model
                .slide_mut(slide)
                .ok_or_else(|| no_slide(slide))?
                .position = *position;
            model.sort_slides();
        }
        Change::AddSlide { slide, position } => {
            if number_in(slide, &SLIDE_IDS).is_none() {
                return Err(Refused::Invalid(format!(
                    "Invalid slide ID {slide}. Use a number from 256 to 2147483647."
                )));
            }
            if model.slide(slide).is_some() {
                return Err(Refused::Invalid(format!(
                    "The slide {slide} is there already."
                )));
            }
            let text_look = model
                .slides
                .first()
                .map_or(Value::Null, |first| first.text_look.clone());
            model.slides.push(Arc::new(Slide {
                id: slide.clone(),
                part: None,
                position: *position,
                shapes: Vec::new(),
                behind: Vec::new(),
                background: None,
                text_look,
                last_shape: ROOT_SHAPE,
                sources: HashMap::new(),
            }));
            model.sort_slides();
        }
        Change::RemoveSlide { slide } => {
            if model.slides.len() == 1 {
                return Err(Refused::Invalid(
                    "A presentation keeps its last slide.".to_owned(),
                ));
            }
            model.slides.retain(|known| known.id != *slide);
        }
        Change::AddShape { slide, shape, keep } => add_shape(model, slide, shape.clone(), keep)?,
        Change::RemoveShape { slide, shape } => {
            model
                .slide_mut(slide)
                .ok_or_else(|| no_slide(slide))?
                .shapes
                .retain(|known| known.id != *shape);
        }
        Change::Group { changes } => {
            for change in changes {
                apply_one(model, change)?;
            }
        }
        Change::Ops { .. } => return Err(Refused::Invalid("Ops cannot hold ops.".to_owned())),
    }
    Ok(())
}
