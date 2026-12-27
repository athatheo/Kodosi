use std::{ops::RangeInclusive, sync::Arc};

use package::Pieces;
use roxmltree::Document;
use text::Node;

use crate::{
    model::{Frame, Model, Shape, ShapeFields, Slide, schema},
    read::names_of,
};

const PLACES: RangeInclusive<i64> = -27_273_042_329_600..=27_273_042_316_900;
const SIZES: RangeInclusive<i64> = 0..=27_273_042_316_900;
const TURNS: RangeInclusive<i64> = -2_147_483_648..=2_147_483_647;

pub(crate) fn writable_fill(color: &str) -> Result<(), String> {
    let hex = color.len() == 6 && color.bytes().all(|byte| byte.is_ascii_hexdigit());
    let scheme = color.strip_prefix("scheme:").is_some_and(|name| {
        !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
    });
    if hex || scheme {
        return Ok(());
    }
    Err(format!(
        "Invalid fill {color}. Use six hex digits such as FF0000 or a theme color such as scheme:accent1."
    ))
}

pub(crate) fn sendable_fields(fields: &ShapeFields) -> Result<(), String> {
    if fields.line.is_some() || fields.order.is_some() {
        return Err("The file takes no change of a line or of the stacking order.".to_owned());
    }
    match &fields.fill {
        Some(None) => Err("The file takes no fill away.".to_owned()),
        Some(Some(color)) => writable_fill(color),
        None => Ok(()),
    }
}

pub(crate) fn writable_change(before: &Model, after: &Model) -> Result<(), String> {
    for slide in &after.slides {
        let old = before.slide(&slide.id);
        if old.is_some_and(|old| Arc::ptr_eq(old, slide)) {
            continue;
        }
        for shape in &slide.shapes {
            let kept = old.and_then(|old| old.shapes.iter().find(|known| known.id == shape.id));
            if kept != Some(shape) {
                writable_frame(kept, shape)?;
                writable_shape(slide, shape, &after.pieces)?;
            }
        }
    }
    Ok(())
}

fn writable_shape(slide: &Slide, shape: &Shape, pieces: &Pieces) -> Result<(), String> {
    if shape.kind == "graphic" && shape.fill.is_some() {
        return Err(format!(
            "Shape {} is a table, chart or other graphic without an editable fill.",
            shape.id
        ));
    }
    if let Some(source) = &shape.source {
        let piece = pieces.xml(source)?;
        if !slide.sources.contains_key(source) {
            return Err(format!(
                "The piece {source} of the file is a shape of another slide than {}.",
                slide.id
            ));
        }
        if own_id(piece).as_ref() != Some(&shape.id) {
            return Err(format!(
                "The piece {source} of the file is another shape than {}.",
                shape.id
            ));
        }
    } else if !is_box(shape) {
        return Err(format!(
            "New shape {} must be a text box without pictures, placeholders, links or lines.",
            shape.id
        ));
    }
    shape
        .text
        .as_ref()
        .map_or(Ok(()), |tree| writable_text(tree, pieces))
}

pub(crate) fn is_box(shape: &Shape) -> bool {
    shape.kind == "shape"
        && shape
            .geometry
            .as_deref()
            .is_none_or(|geometry| geometry == "rect")
        && shape.placeholder.is_none()
        && shape.asset.is_none()
        && shape.link.is_none()
        && shape.line.is_none()
}

fn writable_frame(old: Option<&Shape>, shape: &Shape) -> Result<(), String> {
    let fits = |value: fn(&Frame) -> i64, range: RangeInclusive<i64>| {
        let now = value(&shape.frame);
        old.is_some_and(|old| value(&old.frame) == now) || range.contains(&now)
    };
    if fits(|frame| frame.x, PLACES)
        && fits(|frame| frame.y, PLACES)
        && fits(|frame| frame.width, SIZES)
        && fits(|frame| frame.height, SIZES)
        && fits(|frame| frame.rotation, TURNS)
    {
        return Ok(());
    }
    Err(format!(
        "The shape {} takes a place, a size or a turn that the file cannot hold, such as a size below zero.",
        shape.id
    ))
}

fn own_id(piece: &str) -> Option<String> {
    let parsed = Document::parse(piece).ok()?;
    let id = names_of(parsed.root_element())?.attribute("id")?;
    Some(id.to_owned())
}

fn writable_text(node: &Node, pieces: &Pieces) -> Result<(), String> {
    let attrs = node.attrs();
    let name = schema().node_name(node.kind());
    match name {
        "paragraph" => {
            pieces.check_if_named(name, attrs.get("props"))?;
            pieces.check_if_named(name, attrs.get("end"))?;
        }
        "inlineOpaque" => pieces.check(name, attrs.get("raw"))?,
        _ => {}
    }
    for mark in node.marks() {
        if schema().mark_name(mark.kind()) == "run" {
            pieces.check_if_named("run", mark.attrs().get("props"))?;
        }
    }
    for child in node.content().children() {
        writable_text(child, pieces)?;
    }
    Ok(())
}
